use super::*;
use anyhow::{Context as _, Result, anyhow, bail, ensure};
use bb_updates::feed;
use gsi_engine::{Engine, Release};
use gsi_resolve::{InstallRequest, Step, resolve_install, resolve_uninstall};
use std::path::PathBuf;

#[derive(Clone, Debug, Default, serde::Deserialize)]
pub struct Catalogue {
    pub releases: Vec<Package>,
    /// Repositories the default catalogue passed over, and why (no release yet, offline…). Never shown as an error.
    #[serde(skip)]
    pub skipped: Vec<String>,
}
#[derive(Clone, Debug, serde::Deserialize)]
pub struct Package {
    pub manifest: Manifest,
    pub url: String,
    pub sha256: Sha256,
}

impl Catalogue {
    pub fn read(source: &str) -> Result<Self> {
        let text = feed::read_feed(source, "Blackbird", feed::FEED_TIMEOUT).map_err(|e| anyhow!("{e:?}"))?;
        let catalogue: Self = serde_json::from_str(&text)?;
        for package in &catalogue.releases {
            let m = &package.manifest;
            ensure!(
                m.schema == SCHEMA && m.is_packed() && validate(m).is_empty(),
                "Invalid packed manifest for {}",
                m.release
            );
        }
        catalogue.offers()?;
        Ok(catalogue)
    }

    fn offers(&self) -> Result<gsi_resolve::Catalogue> {
        self.offers_with(&[])
    }

    /// The catalogue's offers, with `local` releases (a ZIP picked by hand) in place of any package they overlap.
    fn offers_with(&self, local: &[Release]) -> Result<gsi_resolve::Catalogue> {
        let packages = self.releases.iter().map(|p| &p.manifest);
        gsi_resolve::Catalogue::from_manifests(
            local
                .iter()
                .map(|r| &r.manifest)
                .chain(packages.filter(|m| !local.iter().any(|r| shares_component(&r.manifest, m)))),
        )
        .map_err(|id| anyhow!("Duplicate component {id}"))
    }
}

fn shares_component(a: &Manifest, b: &Manifest) -> bool {
    a.components.iter().any(|c| b.component(&c.id).is_some())
}

impl Package {
    fn download(&self) -> Result<Release> {
        let bytes = crate::discover::fetch(&self.url, self.sha256.as_str())?;
        let name = format!(
            "{}-{}-win-x64.zip",
            self.manifest.release,
            self.manifest.version.as_ref().context("Missing version")?
        );
        let release = Release::from_zip(bytes, &name, None).map_err(|e| anyhow!("{e:?}"))?;
        ensure!(release.manifest == self.manifest, "ZIP manifest differs from catalogue");
        Ok(release)
    }
}

/// Checks a path handed to Install from ZIP (or `--install-module`): it must exist, be a regular file, and be a `.zip`.
pub fn check_zip_path(path: &Path) -> Result<()> {
    let meta = fs::metadata(path).with_context(|| format!("{} isn't there", path.display()))?;
    ensure!(meta.is_file(), "{} isn't a file", path.display());
    ensure!(
        path.extension().is_some_and(|e| e.eq_ignore_ascii_case("zip")),
        "{} isn't a .zip",
        path.display()
    );
    Ok(())
}

/// Reads a module release ZIP from disk and verifies it: a root-level `bo3mt.components/1` (or `gscode.components/0`)
/// manifest, every file present with its manifest SHA-256 and size. The name may be `<release>-X.Y.Z-win-x64.zip`,
/// or anything else when the manifest carries its version (setup hands over `<release>-<version>.zip`).
pub fn load_zip(path: &Path) -> Result<Release> {
    use std::io::{Cursor, Read};
    check_zip_path(path)?;
    let bytes = fs::read(path).with_context(|| format!("Couldn't read {}", path.display()))?;
    let mut archive = zip::ZipArchive::new(Cursor::new(&bytes[..])).context("Not a readable ZIP")?;
    let mut sizes = BTreeMap::new();
    let mut inner = None;
    for i in 0..archive.len() {
        let mut entry = archive.by_index(i)?;
        if entry.is_dir() {
            continue;
        }
        let name = entry.name().replace('\\', "/");
        if !name.contains('/') && name.to_ascii_lowercase().ends_with(".json") && inner.is_none() {
            let mut data = Vec::new();
            entry.read_to_end(&mut data)?;
            inner = parse(&data).ok();
            continue;
        }
        sizes.insert(name, entry.size());
    }
    let Some(manifest) = inner else { bail!("This ZIP has no bo3mt.components manifest, so it isn't a module release") };
    let file_name = path.file_name().and_then(|n| n.to_str()).unwrap_or_default();
    let name = match (&manifest.version, gsi_engine::parse_name(file_name)) {
        (_, Some(_)) => file_name.to_string(),
        (Some(v), None) => format!("{}-{v}-win-x64.zip", manifest.release),
        (None, None) => bail!("{file_name} isn't named <release>-X.Y.Z-win-x64.zip and its manifest has no version"),
    };
    let release = Release::from_zip(bytes, &name, None).map_err(|e| anyhow!("{e}"))?;
    for file in release.manifest.components.iter().flat_map(|c| &c.files) {
        let Some(source) = file.source_path() else { continue };
        ensure!(file.sha256.is_some(), "{source} has no SHA-256 in the manifest; only packed releases install");
        if let Some(want) = file.size {
            ensure!(sizes.get(source.as_str()) == Some(&want), "{source} doesn't match its manifest size");
        }
    }
    Ok(release)
}

/// What a module ZIP holds and what installing it would do, for the confirmation.
#[derive(Clone, Debug)]
pub struct ZipSummary {
    pub path: PathBuf,
    pub release: String,
    pub version: String,
    pub modules: Vec<ZipModule>,
    /// The plan in apply order ("Install weapon-tech 0.1.1").
    pub steps: Vec<String>,
    /// Why it can't install; empty when it can.
    pub problems: Vec<String>,
}

#[derive(Clone, Debug)]
pub struct ZipModule {
    pub id: String,
    pub name: String,
    pub summary: String,
    /// The version installed now, if any.
    pub installed: Option<String>,
}

impl ZipSummary {
    pub fn can_install(&self) -> bool {
        self.problems.is_empty()
    }
}

fn describe(step: &Step) -> String {
    match step {
        Step::Install { id, version, .. } => format!("Install {id} {version}"),
        Step::Upgrade { id, from, to, .. } => format!("Update {id} {from} → {to}"),
        Step::Keep { id, version, .. } => format!("Keep {id} {version}"),
        Step::Remove { id, version } => format!("Remove {id} {version}"),
    }
}

#[derive(Clone, Debug)]
pub struct Manager {
    pub local: PathBuf,
    pub root: PathBuf,
    pub catalogue: Catalogue,
    pub contributions: ContributionCatalogue,
    /// The processes to treat as running; None reads this machine's (tests pin it).
    pub(crate) running: Option<BTreeSet<String>>,
}

#[derive(Clone, Debug)]
pub struct ModuleRow {
    pub id: String,
    pub name: String,
    pub version: String,
    pub state: &'static str,
    pub managed: bool,
    pub offered: bool,
}

impl Manager {
    /// The catalogue comes from `BO3MT_MODULE_CATALOGUE`, else `%LOCALAPPDATA%\BO3ModTools\catalogue.json`, else the
    /// first-party repositories' latest releases (see `discover`). Blocking: run it off the UI thread.
    pub fn open(root: PathBuf, contributions: ContributionCatalogue) -> Result<Self> {
        let local = PathBuf::from(std::env::var_os("LOCALAPPDATA").context("Missing LOCALAPPDATA")?);
        let catalogue = Self::catalogue(&local)?;
        Ok(Self::new(root, local, contributions, catalogue))
    }

    pub fn new(root: PathBuf, local: PathBuf, contributions: ContributionCatalogue, catalogue: Catalogue) -> Self {
        Self { local, root, catalogue, contributions, running: None }
    }

    pub fn catalogue(local: &Path) -> Result<Catalogue> {
        let path = local.join("BO3ModTools/catalogue.json");
        Ok(match std::env::var("BO3MT_MODULE_CATALOGUE").ok().filter(|v| !v.is_empty()) {
            Some(url) => Catalogue::read(&url)?,
            None if path.exists() => Catalogue::read(&path.to_string_lossy())?,
            None => Catalogue::discover(feed::feed_override().as_deref()),
        })
    }

    fn add_dragon(&self, facts: &mut gsi_resolve::Facts) -> Result<()> {
        // Legacy gsi-facts doesn't yet advertise Dragon's runtime capabilities.
        if !self.contributions.capabilities.is_empty() {
            let caps: Vec<_> =
                self.contributions.capabilities.iter().filter_map(|s| Capability::parse(s).ok()).collect();
            let component: Component =
                serde_json::from_value(json!({"id":"dragon","name":"Dragon","summary":"","files":[],"provides":caps}))?;
            facts
                .installed
                .entry(component.id.clone())
                .and_modify(|d| d.component.provides.extend(component.provides.clone()))
                .or_insert(gsi_resolve::Installed {
                    version: Version::new(0, 0, 0),
                    requested_by: gsi_resolve::RequestedBy::user(),
                    component,
                });
        }
        Ok(())
    }

    // Browsing must not recover journals, migrate receipts, or download ZIPs.
    fn browse_facts(&self, offers: &gsi_resolve::Catalogue) -> Result<gsi_resolve::Facts> {
        let installed = self
            .contributions
            .managed
            .iter()
            .filter_map(|(id, v)| {
                let component = self.contributions.installed.get(id)?.clone();
                let version = Version::parse(v).unwrap_or_else(|_| Version::new(0, 0, 0));
                Some((
                    component.id.clone(),
                    gsi_resolve::Installed { component, version, requested_by: gsi_resolve::RequestedBy::user() },
                ))
            })
            .collect();
        let mut facts = gsi_facts::gather(gsi_facts::Inputs {
            game: &self.root,
            local_app_data: &self.local,
            catalogue: offers,
            installed,
            ours: Default::default(),
            our_products: Default::default(),
            originals: &gsi_facts::Originals::new(),
            running: self.running.clone(),
        });
        self.add_dragon(&mut facts)?;
        Ok(facts)
    }

    pub fn inspect(&self) -> Vec<ModuleRow> {
        let mut rows = BTreeMap::new();
        let preview = self.catalogue.offers().and_then(|offers| Ok((self.browse_facts(&offers)?, offers)));
        for (id, c) in &self.contributions.installed {
            if c.runtime.is_none() && c.contributes.is_none() {
                continue;
            }
            let version = self.contributions.managed.get(id);
            let broken = version.is_some()
                && fs::read(gsi_engine::Store::new(&self.local).path(&self.root, &c.id))
                    .ok()
                    .and_then(|bytes| serde_json::from_slice::<gsi_engine::Receipt>(&bytes).ok())
                    .is_none_or(|r| {
                        !r.is_complete()
                            || r.files.iter().any(|f| {
                                !f.user_file
                                    && gsi_facts::sha256_file(&self.root.join(f.path.as_str()))
                                        .map_or(true, |v| !v.eq_ignore_ascii_case(&f.sha256))
                            })
                    });
            rows.insert(
                id.clone(),
                ModuleRow {
                    id: id.clone(),
                    name: c.name.clone(),
                    version: version.cloned().unwrap_or_default(),
                    state: if broken { "Repairable" } else { "Installed" },
                    managed: version.is_some(),
                    offered: false,
                },
            );
        }
        for p in &self.catalogue.releases {
            for c in &p.manifest.components {
                let row = rows.entry(c.id.to_string()).or_insert_with(|| ModuleRow {
                    id: c.id.to_string(),
                    name: c.name.clone(),
                    version: p.manifest.version.as_ref().map(ToString::to_string).unwrap_or_default(),
                    state: "Available",
                    managed: false,
                    offered: true,
                });
                row.offered = true;
                if row.managed
                    && p.manifest
                        .version
                        .as_ref()
                        .is_some_and(|v| gsi_engine::compare(&row.version, &v.to_string()).is_lt())
                {
                    row.state = "Update available";
                }
                let request = InstallRequest { explicit: BTreeSet::from([c.id.clone()]), ..Default::default() };
                if preview.as_ref().is_err()
                    || preview
                        .as_ref()
                        .is_ok_and(|(facts, offers)| !resolve_install(offers, facts, &request).conflicts.is_empty())
                {
                    row.state = "Incompatible";
                }
            }
        }
        rows.into_values().collect()
    }

    /// BO3 Mod Tools Setup's own writer lock (`BO3ModTools\setup.lock`): held while either program installs or removes.
    fn lock(&self) -> Result<gsi_engine::SetupLock> {
        gsi_engine::setup_lock::try_acquire(&self.local).map_err(|e| anyhow!("{e}"))
    }

    /// Reads and verifies a module ZIP, and resolves what installing it here would do. Changes nothing.
    pub fn inspect_zip(&self, path: &Path) -> Result<ZipSummary> {
        let release = load_zip(path)?;
        let ids: BTreeSet<_> = release.components().map(|c| c.id.clone()).collect();
        let mut problems = Vec::new();
        let mut steps = Vec::new();
        match self.catalogue.offers_with(std::slice::from_ref(&release)).and_then(|o| Ok((self.browse_facts(&o)?, o))) {
            Ok((facts, offers)) => {
                let r = resolve_install(&offers, &facts, &InstallRequest { explicit: ids, ..Default::default() });
                problems.extend(r.conflicts.iter().map(|c| format!("{} can't install: {:?}", c.component, c.reasons)));
                if !r.plan.close_first.is_empty() {
                    let names: Vec<_> = r.plan.close_first.iter().cloned().collect();
                    problems.push(format!("Close {} first", names.join(", ")));
                }
                steps = r.plan.steps.iter().map(describe).collect();
            }
            Err(e) => problems.push(e.to_string()),
        }
        Ok(ZipSummary {
            path: path.to_path_buf(),
            release: release.name.clone(),
            version: release.version.to_string(),
            modules: release
                .components()
                .map(|c| ZipModule {
                    id: c.id.to_string(),
                    name: c.name.clone(),
                    summary: c.summary.clone(),
                    installed: self.contributions.managed.get(c.id.as_str()).cloned(),
                })
                .collect(),
            steps,
            problems,
        })
    }

    /// Installs (or updates, or repairs) every module in a verified ZIP, with anything it needs from the catalogue.
    pub fn install_zip(&self, path: &Path) -> Result<Vec<String>> {
        let release = load_zip(path)?;
        let ids = release.components().map(|c| c.id.clone()).collect();
        self.install(ids, vec![release])
    }

    pub fn apply(&self, id: &str, remove: bool) -> Result<Vec<String>> {
        let id = ComponentId::new(id).map_err(anyhow::Error::msg)?;
        if remove { self.run(BTreeSet::from([id]), Vec::new(), true) } else { self.install(BTreeSet::from([id]), Vec::new()) }
    }

    fn install(&self, ids: BTreeSet<ComponentId>, mut releases: Vec<Release>) -> Result<Vec<String>> {
        let offers = self.catalogue.offers_with(&releases)?;
        for id in &ids {
            ensure!(offers.get(id).is_some(), "Missing release for {id}");
        }
        let facts = self.browse_facts(&offers)?;
        let plan = resolve_install(&offers, &facts, &InstallRequest { explicit: ids.clone(), ..Default::default() });
        ensure!(plan.conflicts.is_empty(), "Incompatible selection: {:?}", plan.conflicts);
        let mut downloads = Vec::new();
        for package in &self.catalogue.releases {
            if releases.iter().any(|r| shares_component(&r.manifest, &package.manifest)) {
                continue;
            }
            // A dependency kept at its version needs no download; one asked for does (Keep repairs it).
            let needed = package.manifest.components.iter().any(|c| {
                plan.plan.step(c.id.as_str()).is_some_and(|s| ids.contains(&c.id) || !matches!(s, Step::Keep { .. }))
            });
            if needed {
                downloads.push(package.download()?);
            }
        }
        releases.extend(downloads);
        self.run(ids, releases, false)
    }

    /// Re-resolves against fresh engine facts, under the writer lock, and applies.
    fn run(&self, ids: BTreeSet<ComponentId>, releases: Vec<Release>, remove: bool) -> Result<Vec<String>> {
        let _lock = self.lock()?;
        let engine = Engine::new(&self.local);
        let refs: Vec<_> = releases.iter().collect();
        let (catalogue, mut facts) = engine.facts(&self.root, &refs, self.running.clone())?;
        if !remove {
            self.add_dragon(&mut facts)?;
        }
        let resolution = if remove {
            resolve_uninstall(&facts, &ids)
        } else {
            resolve_install(&catalogue, &facts, &InstallRequest { explicit: ids, ..Default::default() })
        };
        ensure!(resolution.conflicts.is_empty(), "Incompatible selection: {:?}", resolution.conflicts);
        ensure!(resolution.plan.close_first.is_empty(), "Close {:?} first", resolution.plan.close_first);
        Ok(engine.apply(&self.root, &resolution.plan.steps, &refs, &BTreeMap::new())?)
    }
}
