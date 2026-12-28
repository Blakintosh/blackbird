//! The component specs (BB-COMP-06): repository, exe, bundle files, how to check and verify, and the processes that
//! hold its files.

/// A file a component's bundle installs, relative to the Black Ops III folder.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ComponentFile {
    pub path: &'static str,
    /// Installed only when this file (same base folder) exists: the Radiant plugin needs MTPlugins.
    pub requires_file: Option<&'static str>,
    /// A settings file: written when it isn't there, never replaced.
    pub keep_existing: bool,
}

const fn file(path: &'static str) -> ComponentFile {
    ComponentFile { path, requires_file: None, keep_existing: false }
}

/// A closed-source component Blackbird keeps up to date.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ComponentSpec {
    pub id: &'static str,
    pub display_name: &'static str,
    pub repository: &'static str,
    pub exe_path: &'static str,
    pub files: &'static [ComponentFile],
    pub check_args: &'static [&'static str],
    pub verify_args: &'static [&'static str],
    /// The JSON field the verify run reports its version in.
    pub verify_field: &'static str,
    pub process_names: &'static [&'static str],
    /// A process that loads the component's plugin (Radiant).
    pub plugin_process: Option<&'static str>,
    /// Its files are relative to the game folder (Ultrasound), not the tools folder.
    pub uses_game_folder: bool,
}

impl ComponentSpec {
    /// The plugin file, when this component has one (Radiant loads it).
    pub fn plugin(&self) -> Option<&ComponentFile> {
        self.files.iter().find(|f| f.requires_file.is_some() && !f.keep_existing)
    }

    /// `<id>-X.Y.Z-win-x64.zip`.
    pub fn bundle_name(&self, version: &str) -> String {
        format!("{}-{version}-win-x64.zip", self.id)
    }

    /// The release page for a version, when the check didn't name one.
    pub fn release_page(&self, version: &str) -> String {
        format!("https://github.com/{}/releases/tag/v{version}", self.repository)
    }
}

pub const DRAGON: ComponentSpec = ComponentSpec {
    id: "dragon",
    display_name: "Dragon",
    repository: "Blakintosh/dragon-releases",
    exe_path: "bin/dragon.exe",
    files: &[file("bin/dragon.exe")],
    check_args: &["-check-update", "-json"],
    verify_args: &["-capabilities"],
    verify_field: "version",
    process_names: &["dragon"],
    plugin_process: None,
    uses_game_folder: false,
};

pub const STOCK_LIBRARY: ComponentSpec = ComponentSpec {
    id: "stocklib",
    display_name: "Stock Library",
    repository: "Blakintosh/stocklib-releases",
    exe_path: "bin/stocklib/stocklib.exe",
    files: &[
        file("bin/stocklib/stocklib.exe"),
        ComponentFile {
            path: "bin/plugins/StockLibrary/StockLibrary.dll",
            requires_file: Some("bin/plugins/RadiantPlugins.dll"),
            keep_existing: false,
        },
        ComponentFile {
            path: "bin/plugins/StockLibrary/StockLibrary.ini",
            requires_file: Some("bin/plugins/RadiantPlugins.dll"),
            keep_existing: true,
        },
    ],
    check_args: &["update-check", "--json"],
    verify_args: &["update-check", "--json"],
    verify_field: "current",
    process_names: &["stocklib"],
    plugin_process: Some("radiant_modtools"),
    uses_game_folder: false,
};

/// Ultrasound replaces the Mod Tools' `sound\snd_convert.exe`, so it lives in the game folder. It is only Ultrasound
/// when the exe says so: Treyarch's own snd_convert is never touched.
pub const ULTRASOUND: ComponentSpec = ComponentSpec {
    id: "ultrasound",
    display_name: "Ultrasound",
    repository: "Blakintosh/ultrasound",
    exe_path: "sound/snd_convert.exe",
    files: &[file("sound/snd_convert.exe"), file("sound/libFLAC.dll")],
    check_args: &["--check-update", "--json"],
    verify_args: &["--capabilities"],
    verify_field: "version",
    process_names: &["snd_convert"],
    plugin_process: None,
    uses_game_folder: true,
};

/// Every component, in check order.
pub fn specs() -> [&'static ComponentSpec; 3] {
    [&DRAGON, &STOCK_LIBRARY, &ULTRASOUND]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bb_comp_06_specs() {
        let ids: Vec<_> = specs().iter().map(|s| (s.id, s.repository, s.exe_path)).collect();
        assert_eq!(
            ids,
            vec![
                ("dragon", "Blakintosh/dragon-releases", "bin/dragon.exe"),
                ("stocklib", "Blakintosh/stocklib-releases", "bin/stocklib/stocklib.exe"),
                ("ultrasound", "Blakintosh/ultrasound", "sound/snd_convert.exe"),
            ]
        );
        assert_eq!(
            (DRAGON.check_args, DRAGON.verify_args, DRAGON.verify_field),
            (&["-check-update", "-json"][..], &["-capabilities"][..], "version")
        );
        assert_eq!(
            (STOCK_LIBRARY.check_args, STOCK_LIBRARY.verify_field),
            (&["update-check", "--json"][..], "current")
        );
        assert_eq!(STOCK_LIBRARY.plugin().map(|p| p.path), Some("bin/plugins/StockLibrary/StockLibrary.dll"));
        assert_eq!(STOCK_LIBRARY.plugin_process, Some("radiant_modtools"));
        assert_eq!(
            (ULTRASOUND.check_args, ULTRASOUND.verify_args),
            (&["--check-update", "--json"][..], &["--capabilities"][..])
        );
        assert!(ULTRASOUND.uses_game_folder && ULTRASOUND.plugin().is_none());
        assert_eq!(DRAGON.bundle_name("1.0.1"), "dragon-1.0.1-win-x64.zip");
        assert_eq!(DRAGON.release_page("1.0.1"), "https://github.com/Blakintosh/dragon-releases/releases/tag/v1.0.1");
    }
}
