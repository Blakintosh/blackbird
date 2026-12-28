use super::*;
use anyhow::{Context as _, Result, anyhow, bail, ensure};
use bb_updates::feed;
use gsi_engine::{Engine, Release};
use gsi_resolve::{Conflict, InstallRequest, Reason, Step, resolve_install, resolve_uninstall};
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
    ensure!(path.extension().is_some_and(|e| e.eq_ignore_ascii_case("zip")), "{} isn't a .zip", path.display());
    Ok(())
}

/// Whether this ZIP is a module release, from its root manifest alone. It may still be refused by `load_zip`.
pub fn is_module_zip(path: &Path) -> bool {
    let Some(mut archive) = fs::File::open(path).ok().and_then(|f| zip::ZipArchive::new(f).ok()) else { return false };
    (0..archive.len()).any(|i| archive.by_index(i).is_ok_and(|mut entry| root_manifest(&mut entry).is_some()))
}

/// The entry as a module manifest, when it's a root-level JSON file holding one.
fn root_manifest(entry: &mut zip::read::ZipFile<'_>) -> Option<Manifest> {
    let name = entry.name().replace('\\', "/");
    if name.contains('/') || !name.to_ascii_lowercase().ends_with(".json") {
        return None;
    }
    let mut data = Vec::new();
    std::io::Read::read_to_end(entry, &mut data).ok()?;
    parse(&data).ok()
}

/// Reads a module release ZIP from disk and verifies it: a root-level `bo3mt.components/1` (or `gscode.components/0`)
/// manifest, every file present with its manifest SHA-256 and size. The name may be `<release>-X.Y.Z-win-x64.zip`,
/// or anything else when the manifest carries its version (setup hands over `<release>-<version>.zip`).
pub fn load_zip(path: &Path) -> Result<(Release, String)> {
    use std::io::Cursor;
    check_zip_path(path)?;
    let bytes = fs::read(path).with_context(|| format!("Couldn't read {}", path.display()))?;
    let sha256 = gsi_facts::sha256_bytes(&bytes);
    let mut archive = zip::ZipArchive::new(Cursor::new(&bytes[..])).context("Not a readable ZIP")?;
    let mut sizes = BTreeMap::new();
    let mut inner = None;
    for i in 0..archive.len() {
        let mut entry = archive.by_index(i)?;
        if entry.is_dir() {
            continue;
        }
        let name = entry.name().replace('\\', "/");
        sizes.insert(name, entry.size());
        if inner.is_none() {
            inner = root_manifest(&mut entry);
        }
    }
    let Some(manifest) = inner else {
        bail!("This ZIP has no bo3mt.components manifest, so it isn't a module release")
    };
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
    Ok((release, sha256))
}

/// What a module ZIP holds and what installing it would do, for the confirmation.
#[derive(Clone, Debug)]
pub struct ZipSummary {
    pub path: PathBuf,
    /// The bytes that were read: only they install.
    pub sha256: String,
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ModuleStatus {
    Installed,
    UpdateAvailable,
    /// Some of its files are gone or changed.
    Damaged,
    Available,
    /// Offered, but it can't go into this install; [`ModuleRow::note`] says why.
    Incompatible,
}

/// A module as the Modules dialog lists it.
#[derive(Clone, Debug)]
pub struct ModuleRow {
    pub id: String,
    pub name: String,
    pub summary: String,
    pub status: ModuleStatus,
    /// The version installed, for a module installed from a release.
    pub installed: Option<String>,
    /// The version offered, when a release offers one.
    pub offered: Option<String>,
    pub note: Option<String>,
}

/// Why a set can't be installed, for the user.
fn explain(conflicts: &[Conflict]) -> String {
    let reason = |r: &Reason| match r {
        Reason::UnknownComponent { component } => format!("{component} isn't available"),
        Reason::ToolMismatch { component, tool, .. } => format!("{component} doesn't support this version of {tool}"),
        Reason::ForeignFile { path, owner, what, .. } => {
            let whose = owner.as_ref().or(what.as_ref()).map(|w| format!(" from {w}")).unwrap_or_default();
            format!("another {path}{whose} is in the way")
        }
        Reason::MissingExternal { component, external, .. } => {
            format!("{component} needs {external}, which isn't installed")
        }
        Reason::Unsatisfied { component, need } => format!("{component} needs {}", needs(need)),
        Reason::WouldDowngrade { component, installed, needed, .. } => {
            format!("the installed {component} {installed} doesn't provide {needed}")
        }
        Reason::BreaksDependent { component, dependent, .. } => format!("updating {component} would break {dependent}"),
        Reason::StillNeeded { component, needed_by, .. } => format!("{needed_by} still needs {component}"),
        #[allow(unreachable_patterns)]
        other => format!("{other:?}"),
    };
    let mut reasons: Vec<String> = Vec::new();
    for text in conflicts.iter().flat_map(|c| &c.reasons).map(reason) {
        if !reasons.contains(&text) {
            reasons.push(text);
        }
    }
    let text = reasons.join("; ");
    let mut chars = text.chars();
    chars.next().map(|first| format!("{}{}.", first.to_uppercase(), chars.as_str())).unwrap_or_default()
}

fn needs(need: &Need) -> String {
    match need {
        Need::Component { id, .. } | Need::External { id, .. } => id.to_string(),
        Need::Capability(cap) if cap.to_string().starts_with("link.") => "a newer Dragon".into(),
        Need::Capability(cap) => cap.to_string(),
    }
}

impl Manager {
    pub fn new(root: PathBuf, local: PathBuf, contributions: ContributionCatalogue, catalogue: Catalogue) -> Self {
        Self { local, root, catalogue, contributions, running: None }
    }

    /// The offered releases: from `BO3MT_MODULE_CATALOGUE`, else `%LOCALAPPDATA%\BO3ModTools\catalogue.json`, else the
    /// first-party repositories' latest releases (see `discover`). Reads the network: run it off the UI thread.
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

    /// Every module that is installed or offered, the installed ones first.
    pub fn inspect(&self) -> Vec<ModuleRow> {
        let mut rows = BTreeMap::new();
        for (id, c) in &self.contributions.installed {
            if c.runtime.is_none() && c.contributes.is_none() {
                continue;
            }
            let version = self.contributions.managed.get(id).cloned();
            let damaged = self.contributions.damaged.contains(id) || (version.is_some() && !self.is_intact(&c.id));
            let row = ModuleRow {
                id: id.clone(),
                name: c.name.clone(),
                summary: c.summary.clone(),
                status: if damaged { ModuleStatus::Damaged } else { ModuleStatus::Installed },
                note: None,
                installed: version,
                offered: None,
            };
            rows.insert(id.clone(), row);
        }
        let preview = self.catalogue.offers().and_then(|offers| Ok((self.browse_facts(&offers)?, offers)));
        for p in &self.catalogue.releases {
            let version = p.manifest.version.as_ref().map(ToString::to_string).unwrap_or_default();
            for c in &p.manifest.components {
                let request = InstallRequest { explicit: BTreeSet::from([c.id.clone()]), ..Default::default() };
                let conflict = match &preview {
                    Ok((facts, offers)) => Some(resolve_install(offers, facts, &request).conflicts)
                        .filter(|c| !c.is_empty())
                        .map(|c| explain(&c)),
                    Err(e) => Some(e.to_string()),
                };
                let row = rows.entry(c.id.to_string()).or_insert_with(|| ModuleRow {
                    id: c.id.to_string(),
                    name: c.name.clone(),
                    summary: c.summary.clone(),
                    status: if conflict.is_some() { ModuleStatus::Incompatible } else { ModuleStatus::Available },
                    installed: None,
                    offered: None,
                    note: conflict.clone(),
                });
                row.offered = Some(version.clone());
                let newer = row.installed.as_ref().is_some_and(|v| gsi_engine::compare(v, &version).is_lt());
                if newer && let Some(why) = conflict {
                    // What's installed still works; only the update can't go in.
                    row.note = Some(format!("{version} can't be installed: {why}"));
                    row.offered = None;
                } else if newer && row.status == ModuleStatus::Installed {
                    row.status = ModuleStatus::UpdateAvailable;
                }
            }
        }
        let mut rows: Vec<_> = rows.into_values().collect();
        rows.sort_by_key(|r| {
            (matches!(r.status, ModuleStatus::Available | ModuleStatus::Incompatible), r.name.to_lowercase())
        });
        rows
    }

    /// Whether a managed module's files are what its receipt says.
    fn is_intact(&self, id: &ComponentId) -> bool {
        fs::read(gsi_engine::Store::new(&self.local).path(&self.root, id))
            .ok()
            .and_then(|bytes| serde_json::from_slice::<gsi_engine::Receipt>(&bytes).ok())
            .is_some_and(|r| {
                r.is_complete()
                    && r.files.iter().filter(|f| !f.user_file).all(|f| {
                        gsi_facts::sha256_file(&self.root.join(f.path.as_str()))
                            .is_ok_and(|v| v.eq_ignore_ascii_case(&f.sha256))
                    })
            })
    }

    /// BO3 Mod Tools Setup's own writer lock (`BO3ModTools\setup.lock`): held while either program installs or removes.
    fn lock(&self) -> Result<gsi_engine::SetupLock> {
        gsi_engine::setup_lock::try_acquire(&self.local).map_err(|e| anyhow!("{e}"))
    }

    /// Whether BO3 Mod Tools Setup, or another Blackbird, is installing or removing something right now.
    pub fn is_setup_busy(local: &Path) -> bool {
        matches!(gsi_engine::setup_lock::try_acquire(local), Err(gsi_engine::setup_lock::LockError::Busy))
    }

    /// Reads and verifies a module ZIP, and resolves what installing it here would do. Changes nothing.
    pub fn inspect_zip(&self, path: &Path) -> Result<ZipSummary> {
        let (release, sha256) = load_zip(path)?;
        let ids: BTreeSet<_> = release.components().map(|c| c.id.clone()).collect();
        let mut problems = Vec::new();
        let mut steps = Vec::new();
        match self.catalogue.offers_with(std::slice::from_ref(&release)).and_then(|o| Ok((self.browse_facts(&o)?, o))) {
            Ok((facts, offers)) => {
                let r = resolve_install(&offers, &facts, &InstallRequest { explicit: ids, ..Default::default() });
                if !r.conflicts.is_empty() {
                    problems.push(explain(&r.conflicts));
                }
                if !r.plan.close_first.is_empty() {
                    let names: Vec<_> = r.plan.close_first.iter().cloned().collect();
                    problems.push(format!("Close {} first.", names.join(", ")));
                }
                steps = r.plan.steps.iter().map(describe).collect();
            }
            Err(e) => problems.push(e.to_string()),
        }
        Ok(ZipSummary {
            path: path.to_path_buf(),
            sha256,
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

    /// Installs (or updates, or repairs) every module in the ZIP `inspect_zip` read, with anything it needs from the
    /// catalogue. A file that changed since is refused.
    pub fn install_zip(&self, reviewed: &ZipSummary) -> Result<Vec<String>> {
        let (release, sha256) = load_zip(&reviewed.path)?;
        ensure!(sha256 == reviewed.sha256, "The ZIP changed since it was checked. Choose it again.");
        let ids = release.components().map(|c| c.id.clone()).collect();
        self.install(ids, vec![release])
    }

    pub fn apply(&self, id: &str, remove: bool) -> Result<Vec<String>> {
        let id = ComponentId::new(id).map_err(anyhow::Error::msg)?;
        if remove {
            self.run(BTreeSet::from([id]), Vec::new(), true)
        } else {
            self.install(BTreeSet::from([id]), Vec::new())
        }
    }

    fn install(&self, ids: BTreeSet<ComponentId>, mut releases: Vec<Release>) -> Result<Vec<String>> {
        let offers = self.catalogue.offers_with(&releases)?;
        for id in &ids {
            ensure!(offers.get(id).is_some(), "Missing release for {id}");
        }
        let facts = self.browse_facts(&offers)?;
        let plan = resolve_install(&offers, &facts, &InstallRequest { explicit: ids.clone(), ..Default::default() });
        ensure!(plan.conflicts.is_empty(), "{}", explain(&plan.conflicts));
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
        ensure!(resolution.conflicts.is_empty(), "{}", explain(&resolution.conflicts));
        let close: Vec<_> = resolution.plan.close_first.iter().cloned().collect();
        ensure!(close.is_empty(), "Close {} first.", close.join(", "));
        Ok(engine.apply(&self.root, &resolution.plan.steps, &refs, &BTreeMap::new())?)
    }
}
