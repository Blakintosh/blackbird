//! Validated component declarations and pure, per-project evaluation.
mod discover;
mod manager;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod zip_tests;
pub use bb_core::build::plan::ResolvedModuleEffects;
use bb_settings::ModuleSettings;
use gsi_manifest::*;
pub use gsi_manifest::{Placement, ProjectKind, SettingDecl, SettingType};
pub use discover::{FIRST_PARTY, feed_url};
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
}

#[derive(Clone, Copy)]
pub struct Context<'a> {
    pub kind: ProjectKind,
    pub ship: bool,
    pub settings: &'a ModuleSettings,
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
        self.declarations().filter(move |(c, _)| {
            !matches!(
                (c.runtime.as_ref().map(|r| r.scope), ctx.ship),
                (Some(RuntimeScope::DevOnly), true) | (Some(RuntimeScope::ShipOnly), false)
            )
        })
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
            let make = |s: &SettingDecl| Control {
                module: id.into(),
                id: s.id.clone(),
                setting: s.clone(),
                value: value(ctx.settings, id, s),
                placement: None,
                order: 0,
            };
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

    pub fn resolve(&self, ctx: Context<'_>) -> ResolvedModuleEffects {
        let mut out = ResolvedModuleEffects::default();
        for (c, b) in self.active(ctx) {
            let id = c.id.as_str();
            for rule in &b.build {
                let active = self.matches(ctx, id, b, rule.when.as_ref());
                match &rule.effect {
                    BuildEffect::RuntimeModule { module, options_from_settings } => {
                        if !active {
                            if rule.when.as_ref().is_some_and(|p| {
                                let mut gate = p.clone();
                                gate.setting = None;
                                gate.equals = None;
                                gate.any_setting_true.clear();
                                self.matches(ctx, id, b, Some(&gate))
                                    && p.setting
                                        .iter()
                                        .chain(&p.any_setting_true)
                                        .any(|k| ctx.settings.get(id).is_some_and(|m| m.contains_key(k)))
                            }) {
                                out.modules.entry(module.to_string()).or_insert(json!({"enabled":false,"options":{}}));
                            }
                            continue;
                        }
                        let options: BTreeMap<_, _> = b
                            .settings
                            .iter()
                            .filter(|s| options_from_settings.contains(&s.id))
                            .map(|s| (&s.id, value(ctx.settings, id, s)))
                            .collect();
                        out.modules.insert(module.to_string(), json!({"enabled":true,"options":options}));
                    }
                    BuildEffect::Env { name, value } if active => {
                        let env = match rule.stage {
                            BuildStage::Compile => &mut out.compile_env,
                            BuildStage::Link => &mut out.link_env,
                            BuildStage::Run => &mut out.run_env,
                        };
                        env.push((name.clone(), value.clone()));
                    }
                    BuildEffect::LinkerFeature { feature, enabled } if active => {
                        out.features.insert(feature.clone(), *enabled);
                    }
                    _ => {}
                }
            }
        }
        out
    }
}
