//! Runtime modules in a build: what one project's modules add to its steps, the request Dragon links them from
//! (`bo3mt.link-modules/1`), and why a set can't be linked. `bb-modules` turns manifests and settings into
//! [`ProjectModules`]; nothing here reads the disk.

use std::collections::BTreeMap;

use serde::Serialize;
use serde_json::Value;

use super::plan::DragonSetup;

/// The `-capabilities` name of a Dragon that takes `-modules`.
pub const CAPABILITY: &str = "runtime-modules";
const SCHEMA: &str = "bo3mt.link-modules/1";

/// Dragon's switches are environment variables: the manifest's name for a feature, and the variable.
const FEATURES: [(&str, &str); 5] = [
    ("luadebug", "BO3_LUA_DEBUG"),
    ("tessellation", "BO3_TESSELLATION"),
    ("alphaCoverageMips", "BO3_ALPHA_COVERAGE"),
    ("weapontech", "BO3_WEAPONTECH"),
    ("devruntime", "BO3_DEVRUNTIME"),
];

pub fn feature_variable(feature: &str) -> Option<&'static str> {
    FEATURES.iter().find(|(name, _)| *name == feature).map(|(_, variable)| *variable)
}

/// One module as Dragon is told about it.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct LinkModule {
    pub id: String,
    pub name: String,
    pub version: Option<String>,
    pub options: BTreeMap<String, Value>,
    /// The `runtime` object of the module's manifest.
    pub runtime: Value,
}

/// What Dragon left in a project's output on an earlier link (`linker.lock`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Deployed {
    pub any: bool,
    /// Development-only files still there.
    pub dev_only: Vec<String>,
}

/// Everything a project's modules add to its build.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ProjectModules {
    pub modules: Vec<LinkModule>,
    /// The names of the modules only Dragon can link, for messages.
    pub need_dragon: Vec<String>,
    pub features: BTreeMap<String, bool>,
    pub compile_env: Vec<(String, String)>,
    pub link_env: Vec<(String, String)>,
    pub run_env: Vec<(String, String)>,
    /// Something wrong with a module that is on: its files are gone, or this Blackbird can't read it.
    pub problem: Option<String>,
    pub deployed: Deployed,
    /// Where this project's request goes.
    pub request_path: String,
}

impl ProjectModules {
    /// Whether the link has to be Dragon's: for the modules that are on, or to take out ones that no longer are.
    pub fn wants_dragon(&self) -> bool {
        !self.need_dragon.is_empty() || self.deployed.any
    }

    /// The request, listing every module the project has on: Dragon removes the rest. None when there is nothing to
    /// add or remove.
    pub fn request(&self, install: &str) -> Option<String> {
        #[derive(Serialize)]
        struct Request<'a> {
            schema: &'a str,
            install: &'a str,
            modules: &'a [LinkModule],
        }
        if self.modules.is_empty() && !self.deployed.any {
            return None;
        }
        serde_json::to_string_pretty(&Request { schema: SCHEMA, install, modules: &self.modules }).ok()
    }

    /// Why these modules can't be linked this way, with what to do about it.
    pub fn blocked(&self, dragon: DragonSetup<'_>, ship: bool) -> Option<String> {
        if self.problem.is_some() {
            return self.problem.clone();
        }
        let ready = dragon.use_dragon && dragon.exe.is_some();
        if self.need_dragon.is_empty() {
            let left = (ship && !ready).then(|| self.deployed.dev_only.first()).flatten()?;
            return Some(format!(
                "{left} from a development build is still in this project, and only Dragon can take it out. {}",
                if dragon.exe.is_some() {
                    "Choose Dragon as the linker."
                } else {
                    "Install Dragon from Tools > Components."
                }
            ));
        }
        let names = join_names(&self.need_dragon);
        let (need, them) = if self.need_dragon.len() == 1 { ("needs", "it") } else { ("need", "them") };
        if dragon.exe.is_none() {
            Some(format!(
                "{names} {need} Dragon, which isn't installed. Install it from Tools > Components, or turn {them} off."
            ))
        } else if !dragon.use_dragon {
            Some(format!("{names} {need} Dragon. Choose Dragon as the linker, or turn {them} off."))
        } else if !dragon.runtime_modules && !self.modules.is_empty() {
            Some(format!("This Dragon is too old for {names}. Update it from Tools > Components, or turn {them} off."))
        } else {
            None
        }
    }
}

/// "A", "A and B", "A, B and C".
pub fn join_names(names: &[String]) -> String {
    match names {
        [] => String::new(),
        [one] => one.clone(),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const READY: DragonSetup<'static> =
        DragonSetup { use_dragon: true, exe: Some("dragon.exe"), runtime_modules: true };

    fn on(names: &[&str]) -> ProjectModules {
        let module = |name: &&str| LinkModule {
            id: name.to_lowercase(),
            name: (*name).into(),
            version: None,
            options: BTreeMap::new(),
            runtime: Value::Null,
        };
        ProjectModules {
            modules: names.iter().map(module).collect(),
            need_dragon: names.iter().map(|n| (*n).to_string()).collect(),
            ..Default::default()
        }
    }

    #[test]
    fn modules_that_cant_link_say_what_to_do() {
        let two = on(&["Livewire", "Weapon Tech"]);
        assert_eq!(two.blocked(READY, false), None);
        let why = |dragon| two.blocked(dragon, false).unwrap();
        assert_eq!(
            why(DragonSetup { use_dragon: false, ..READY }),
            "Livewire and Weapon Tech need Dragon. Choose Dragon as the linker, or turn them off."
        );
        assert!(why(DragonSetup { exe: None, ..READY }).contains("isn't installed"));
        assert!(
            why(DragonSetup { runtime_modules: false, ..READY }).starts_with("This Dragon is too old for Livewire")
        );
    }

    #[test]
    fn a_ship_build_never_leaves_a_development_dll_behind() {
        let left = ProjectModules {
            deployed: Deployed { any: true, dev_only: vec!["livewire.dll".into()] },
            ..Default::default()
        };
        let stock = DragonSetup { use_dragon: false, ..READY };
        assert!(left.blocked(stock, true).unwrap().starts_with("livewire.dll from a development build is still"));
        assert_eq!(left.blocked(stock, false), None);
        assert_eq!(left.blocked(READY, true), None);
        // Dragon is asked for the empty set, which takes it out.
        assert!(left.request("C:\\BO3").unwrap().contains(r#""modules": []"#));
        assert_eq!(ProjectModules::default().request("C:\\BO3"), None);
    }
}
