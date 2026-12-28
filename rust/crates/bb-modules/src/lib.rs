//! Validated component declarations and pure, per-project evaluation.
mod discover;
mod manager;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod zip_tests;
use bb_core::build::modules::{LinkModule, ProjectModules, feature_variable};
use bb_settings::ModuleSettings;
pub use discover::{FIRST_PARTY, feed_url};
use gsi_manifest::*;
pub use gsi_manifest::{Placement, ProjectKind, SettingDecl, SettingType};
pub use manager::*;
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::Path,
};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ContributionCatalogue {
    pub installed: BTreeMap<String, Component>,
    pub managed: BTreeMap<String, String>,
    pub capabilities: BTreeSet<String>,
    /// The installed modules whose files aren't all there.
    pub damaged: BTreeSet<String>,
}

#[derive(Clone, Copy)]
pub struct Context<'a> {
    pub kind: ProjectKind,
    pub ship: bool,
    pub settings: &'a ModuleSettings,
}

/// One module as a project sees it: its switches, and whether it takes part in this build.
#[derive(Clone)]
pub struct ModuleState {
    pub id: String,
    pub name: String,
    /// Its on/off settings. Other kinds are edited in Project info.
    pub switches: Vec<Control>,
    /// Some switch is on, whatever this build does with it.
    pub on: bool,
    /// It has settings that aren't switches, edited in Project info.
    pub has_options: bool,
    /// Why it sits out of this build, for a module that isn't broken: it only runs in the other launch config.
    pub sits_out: Option<&'static str>,
    pub problem: Option<String>,
}

impl ModuleState {
    pub fn is_active(&self) -> bool {
        self.on && self.sits_out.is_none()
    }
}

#[derive(Clone)]
pub struct Control {
    pub module: String,
    pub id: String,
    pub setting: SettingDecl,
    pub value: Value,
    pub placement: Option<Placement>,
    pub order: i32,
}

pub fn value(settings: &ModuleSettings, id: &str, s: &SettingDecl) -> Value {
    settings
        .get(id)
        .and_then(|m| m.get(&s.id))
        .filter(|v| match s.kind {
            SettingType::Boolean => v.is_boolean(),
            SettingType::String => v.is_string(),
            SettingType::Number => v.is_number(),
            SettingType::Enum => s.values.iter().any(|x| *v == x),
        })
        .cloned()
        .unwrap_or_else(|| json!(s.default))
}

impl ContributionCatalogue {
    pub fn add_dragon(&mut self, info: &bb_core::build::dragon::DragonInfo) {
        self.capabilities.extend(bb_updates::components::scan::module_capabilities(info));
    }
    pub fn load(local: &Path, root: &Path) -> Self {
        let mut out = Self::default();
        let base = local.join("BO3ModTools");
        let hash = gsi_facts::install_hash(root);
        for folder in ["components", "receipts"] {
            let Ok(entries) = fs::read_dir(base.join(folder).join(&hash)) else { continue };
            for entry in entries.flatten() {
                let path = entry.path();
                if path.extension().is_none_or(|s| s != "json") {
                    continue;
                }
                let Ok(bytes) = fs::read(&path) else { continue };
                let id = path.file_stem().and_then(|s| s.to_str()).unwrap_or_default();
                let same = |p: &Path| gsi_facts::install_hash(p) == hash;
                let mut version = None;
                let component = if folder == "receipts" {
                    let Ok(r) = serde_json::from_slice::<gsi_engine::Receipt>(&bytes) else { continue };
                    if r.schema != gsi_engine::RECEIPT_SCHEMA || !same(&r.root) || r.component.as_str() != id {
                        continue;
                    }
                    version = Some(r.version);
                    r.manifest
                } else {
                    let Ok(v) = serde_json::from_slice::<Value>(&bytes) else { continue };
                    if v["id"] != id || v["install"].as_str().is_some_and(|p| !same(Path::new(p))) {
                        continue;
                    }
                    let mut c = json!({"id":id,"name":id,"summary":"","files":[]});
                    for k in ["runtime", "contributes", "provides", "name", "summary"] {
                        if let Some(x) = v.get(k) {
                            c[k] = x.clone()
                        }
                    }
                    let declaration = v.get("manifest").filter(|m| m.is_object()).cloned().unwrap_or(c);
                    serde_json::from_value(declaration).ok()
                };
                let Some(c) = component else { continue };
                if c.id.as_str() != id || !out.insert(c) {
                    continue;
                }
                if let Some(v) = version {
                    out.managed.insert(id.into(), v);
                }
                if !out.installed.get(id).is_some_and(|c| has_files(c, root)) {
                    out.damaged.insert(id.into());
                } else {
                    out.damaged.remove(id);
                }
            }
        }
        out
    }

    pub fn insert(&mut self, c: Component) -> bool {
        let m = Manifest {
            schema: SCHEMA.into(),
            release: c.id.clone(),
            repo: String::new(),
            about: None,
            proxy_rule: None,
            version: None,
            components: vec![c.clone()],
        };
        if !validate(&m).is_empty() {
            return false;
        }
        self.installed.insert(c.id.to_string(), c);
        true
    }

    pub fn supports(&self, cap: &Capability) -> bool {
        if matches!(cap.to_string().as_str(), "link.hotpatch@1" | "link.runtime-modules@1") {
            return self.capabilities.contains(&cap.to_string());
        }
        self.capabilities.iter().any(|v| Capability::parse(v).is_ok_and(|p| p.satisfies(cap)))
            || self.installed.values().any(|c| c.provides_capability(cap))
    }

    fn declarations(&self) -> impl Iterator<Item = (&Component, &BlackbirdContribution)> {
        self.installed.values().filter_map(|c| Some((c, c.contributes.as_ref()?.blackbird.as_ref()?)))
    }

    pub fn preset(&self, settings: &ModuleSettings) -> ModuleSettings {
        let mut result = ModuleSettings::new();
        for (c, b) in self.declarations() {
            for s in b.settings.iter().filter(|s| s.preset) {
                result.entry(c.id.to_string()).or_default().insert(s.id.clone(), value(settings, c.id.as_str(), s));
            }
        }
        result
    }

    fn active(&self, ctx: Context<'_>) -> impl Iterator<Item = (&Component, &BlackbirdContribution)> {
        self.declarations().filter(move |(c, _)| sits_out(c, ctx.ship).is_none())
    }

    /// Every installed module this kind of project can turn on, then any it still has on that isn't installed.
    pub fn states(&self, ctx: Context<'_>) -> Vec<ModuleState> {
        self.declarations()
            .filter(|(_, b)| {
                let fits = |rule: &BuildRule| {
                    rule.when.as_ref().is_none_or(|p| p.project_kind.is_empty() || p.project_kind.contains(&ctx.kind))
                };
                b.build.is_empty() || b.build.iter().any(fits)
            })
            .map(|(c, b)| {
                let id = c.id.as_str();
                let switches: Vec<Control> = b
                    .settings
                    .iter()
                    .filter(|s| s.kind == SettingType::Boolean)
                    .map(|s| Control::of(id, s, ctx.settings))
                    .collect();
                let on = switches.iter().any(|s| s.value == true);
                ModuleState {
                    id: id.into(),
                    name: c.name.clone(),
                    on,
                    has_options: switches.len() < b.settings.len(),
                    sits_out: sits_out(c, ctx.ship),
                    problem: if on { self.problem(c, b) } else { None },
                    switches,
                }
            })
            .chain(self.missing(ctx.settings).map(|(id, on)| {
                ModuleState {
                    id: id.into(),
                    name: id.into(),
                    on: true,
                    has_options: false,
                    sits_out: None,
                    problem: Some(not_installed(id)),
                    switches: on
                        .map(|setting| {
                            let setting = SettingDecl {
                                id: setting.into(),
                                kind: SettingType::Boolean,
                                scope: SettingScope::Project,
                                default: Literal::Boolean(false),
                                label: setting.into(),
                                description: None,
                                preset: false,
                                values: Vec::new(),
                            };
                            Control::of(id, &setting, ctx.settings)
                        })
                        .collect(),
                }
            }))
            .collect()
    }

    /// Modules a project has on that aren't installed (another PC's, or removed since), with the switches that are on.
    fn missing<'a>(
        &self,
        settings: &'a ModuleSettings,
    ) -> impl Iterator<Item = (&'a str, impl Iterator<Item = &'a str>)> {
        settings
            .iter()
            .filter(|(id, values)| !self.installed.contains_key(*id) && values.values().any(|v| *v == true))
            .map(|(id, values)| (id.as_str(), values.iter().filter(|(_, v)| **v == true).map(|(k, _)| k.as_str())))
    }

    /// All of a module's settings, for Project info.
    pub fn settings(&self, state: &ModuleState, ctx: Context<'_>) -> Vec<Control> {
        match self.declarations().find(|(c, _)| c.id.as_str() == state.id) {
            Some((_, b)) => b.settings.iter().map(|s| Control::of(&state.id, s, ctx.settings)).collect(),
            None => state.switches.clone(),
        }
    }

    /// What stops a module that is on from linking, other than which linker is chosen.
    fn problem(&self, c: &Component, b: &BlackbirdContribution) -> Option<String> {
        let name = &c.name;
        if self.damaged.contains(c.id.as_str()) {
            return Some(format!("{name} is missing files. Repair it from Tools > Modules, or turn it off."));
        }
        // With no capabilities at all, Dragon is off or missing, which the plan says better.
        let newer = |r: &Requirement| matches!(&r.need, Need::Capability(cap) if cap.to_string().starts_with("link.") && !self.supports(cap));
        if !self.capabilities.is_empty() && c.requires.iter().any(newer) {
            return Some(format!(
                "{name} needs a newer Dragon. Update it from Tools > Components, or turn {name} off."
            ));
        }
        let unknown = |r: &BuildRule| matches!(&r.effect, BuildEffect::LinkerFeature { feature, .. } if feature_variable(feature).is_none());
        b.build
            .iter()
            .any(unknown)
            .then(|| format!("{name} needs a newer Blackbird. Update Blackbird, or turn {name} off."))
    }

    fn matches(&self, ctx: Context<'_>, id: &str, b: &BlackbirdContribution, p: Option<&Predicate>) -> bool {
        let Some(p) = p else { return true };
        let get =
            |k: &str| b.settings.iter().find(|s| s.id == k).map(|s| value(ctx.settings, id, s)).unwrap_or_default();
        (p.project_kind.is_empty() || p.project_kind.contains(&ctx.kind))
            && !p.not_env.iter().any(|e| e == if ctx.ship { "ship" } else { "dev" })
            && p.requires_capability.as_ref().is_none_or(|cap| self.supports(cap))
            && p.setting.as_ref().is_none_or(|k| get(k) == p.equals.as_ref().map_or(json!(true), |v| json!(v)))
            && (p.any_setting_true.is_empty() || p.any_setting_true.iter().any(|k| get(k) == true))
    }

    pub fn controls(&self, ctx: Context<'_>, bar: bool) -> Vec<Control> {
        let mut rows = Vec::new();
        for (c, b) in self.active(ctx) {
            let id = c.id.as_str();
            let make = |s: &SettingDecl| Control::of(id, s, ctx.settings);
            if !bar {
                rows.extend(b.settings.iter().map(make));
                continue;
            }
            for ctl in &b.build_bar {
                if self.matches(ctx, id, b, ctl.when.as_ref())
                    && let Some(s) = b.settings.iter().find(|s| s.id == ctl.setting)
                {
                    rows.push(Control {
                        id: ctl.id.clone(),
                        placement: Some(ctl.placement),
                        order: ctl.order,
                        ..make(s)
                    });
                }
            }
        }
        rows.sort_by_key(|r| r.order);
        rows
    }

    /// What the project's modules add to its build. The caller fills in what Dragon left behind and where the request
    /// goes: those come from the project, not from its settings.
    pub fn resolve(&self, ctx: Context<'_>) -> ProjectModules {
        let problem = self.missing(ctx.settings).next().map(|(id, _)| not_installed(id));
        let mut out = ProjectModules { problem, ..Default::default() };
        for (c, b) in self.active(ctx) {
            let id = c.id.as_str();
            let rules = b.build.iter().filter(|r| self.matches(ctx, id, b, r.when.as_ref()));
            for rule in rules {
                if out.problem.is_none() {
                    out.problem = self.problem(c, b);
                }
                match &rule.effect {
                    BuildEffect::RuntimeModule { module, options_from_settings } => {
                        let Some((target, runtime)) = self
                            .installed
                            .get(module.as_str())
                            .and_then(|t| Some((t, serde_json::to_value(t.runtime.as_ref()?).ok()?)))
                        else {
                            out.problem.get_or_insert(format!(
                                "{} needs the module {module}, which isn't installed. Get it from Tools > Modules, or turn {} off.",
                                c.name, c.name
                            ));
                            continue;
                        };
                        let options = b
                            .settings
                            .iter()
                            .filter(|s| options_from_settings.contains(&s.id))
                            .map(|s| (s.id.clone(), value(ctx.settings, id, s)))
                            .collect();
                        needs_dragon(&mut out, &target.name);
                        let version = self.managed.get(module.as_str()).cloned();
                        let link =
                            LinkModule { id: module.to_string(), name: target.name.clone(), version, options, runtime };
                        match out.modules.iter_mut().find(|m| m.id == link.id) {
                            Some(same) => same.options.extend(link.options),
                            None => out.modules.push(link),
                        }
                    }
                    BuildEffect::Env { name, value } => {
                        let env = match rule.stage {
                            BuildStage::Compile => &mut out.compile_env,
                            BuildStage::Link => &mut out.link_env,
                            BuildStage::Run => &mut out.run_env,
                        };
                        env.push((name.clone(), value.clone()));
                    }
                    BuildEffect::LinkerFeature { feature, enabled } => {
                        needs_dragon(&mut out, &c.name);
                        out.features.insert(feature.clone(), *enabled);
                    }
                }
            }
        }
        out
    }
}

impl Control {
    fn of(module: &str, setting: &SettingDecl, settings: &ModuleSettings) -> Self {
        Control {
            module: module.into(),
            id: setting.id.clone(),
            setting: setting.clone(),
            value: value(settings, module, setting),
            placement: None,
            order: 0,
        }
    }
}

fn not_installed(id: &str) -> String {
    format!("This project uses the module {id}, which isn't installed. Get it from Tools > Modules, or turn it off.")
}

fn needs_dragon(out: &mut ProjectModules, name: &str) {
    if !out.need_dragon.iter().any(|n| n == name) {
        out.need_dragon.push(name.into());
    }
}

fn sits_out(c: &Component, ship: bool) -> Option<&'static str> {
    match (c.runtime.as_ref()?.scope, ship) {
        (RuntimeScope::DevOnly, true) => Some("Saved for Dev · excluded from Ship"),
        (RuntimeScope::ShipOnly, false) => Some("Saved for Ship · excluded from Dev"),
        _ => None,
    }
}

/// Whether everything the module deploys is in the install.
fn has_files(c: &Component, root: &Path) -> bool {
    let Some(runtime) = &c.runtime else { return true };
    let assets = runtime.assets.iter().filter(|a| !a.optional).map(|a| &a.source);
    std::iter::once(&runtime.dll.source)
        .chain(runtime.config.as_ref().map(|config| &config.template))
        .chain(&runtime.loader.template)
        .chain(assets)
        .all(|path| root.join(path.as_str()).exists())
}
