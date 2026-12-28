//! `cargo xtask fixture <write-to> [run-from]`: a data folder for Blackbird with a fake Black Ops III install inside
//! it, for driving builds end to end. `chase.toml` names it, and Chase starts every scenario on a fresh copy, so
//! nothing one scenario builds is there for the next. Nothing here touches a real install or `%APPDATA%\Blackbird`.

use std::fs;
use std::path::Path;

use anyhow::Context;
use serde_json::json;

const TOOLS: [&str; 7] = [
    "BlackOps3.exe",
    "bin/linker_modtools.exe",
    "bin/cod2map64.exe",
    "bin/radiant_modtools.exe",
    "bin/dragon.exe",
    "bin/hexagon.exe",
    "gdtdb/gdtdb.exe",
];

/// The maps: one that builds, one whose tools fail, and one whose tools stop half-way until they are ended.
const MAPS: [&str; 3] = ["zm_fake", "zm_faulty", "zm_held"];

/// Writes the fixture to `to`. Its settings name `run_from`, where Chase copies it before starting the app.
pub fn write(tool: &Path, to: &Path, run_from: &Path) -> anyhow::Result<()> {
    let put = |path: &str, text: &str| {
        let path = to.join(path);
        fs::create_dir_all(path.parent().context("no folder")?)?;
        fs::write(&path, text).with_context(|| format!("writing {}", path.display()))
    };
    for name in TOOLS {
        put(&format!("game/{name}"), "")?;
        fs::copy(tool, to.join("game").join(name)).with_context(|| format!("copying {}", tool.display()))?;
    }
    put("game/bin/converter_gdt_dirs_0.txt", "usermaps\r\nmods")?;
    for map in MAPS {
        put(&format!("game/usermaps/{map}/zone_source/{map}.zone"), ">level.script")?;
        put(&format!("game/usermaps/{map}/gdts/{map}.gdt"), "{}")?;
        put(&format!("game/map_source/zm/{map}.map"), "iwmap 4")?;
    }
    put("game/mods/fake_mod/zone_source/core_mod.zone", ">mod")?;
    for folder in ["share/raw/maps/zm", "deffiles"] {
        fs::create_dir_all(to.join("game").join(folder))?;
    }

    let game = run_from.join("game").to_string_lossy().replace('/', "\\");
    let settings =
        json!({ "GamePath": game, "ToolsPath": game, "LastActiveProject": "map:zm_fake", "UseDragon": true });
    put("settings.json", &settings.to_string())?;

    // Two installed modules (one with a switch, one development-only with two) and an empty catalogue, so nothing
    // asks the network.
    put("BO3ModTools/catalogue.json", r#"{"releases":[]}"#)?;
    let registry = format!("BO3ModTools/components/{:016x}", install_key(&game));
    for (id, name, scope, switches) in [
        ("weapon-tech", "Weapon Tech", "both", &[("enabled", "Weapon Tech")][..]),
        ("livewire", "Livewire", "dev-only", &[("hotReload", "Hot Reload"), ("gscDebug", "GSC Debugger")]),
    ] {
        put(&format!("game/bin/{id}/{id}.dll"), "MZ")?;
        put(&format!("{registry}/{id}.json"), &module(id, name, scope, switches, &game).to_string())?;
    }
    Ok(())
}

fn module(id: &str, name: &str, scope: &str, switches: &[(&str, &str)], game: &str) -> serde_json::Value {
    let settings: Vec<_> = switches
        .iter()
        .map(|(id, label)| json!({ "id": id, "type": "boolean", "scope": "project", "default": false, "label": label }))
        .collect();
    let ids: Vec<_> = switches.iter().map(|(id, _)| id).collect();
    json!({
        "id": id, "name": name, "summary": format!("The fake {name} module."), "install": game,
        "runtime": {
            "api": 1, "scope": scope,
            "dll": { "source": format!("bin/{id}/{id}.dll"), "deployName": format!("{id}.dll") },
            "loader": {
                "mode": "standard", "rawfile": format!("ui/t7/utility/{id}_loader.lua"), "export": "init",
                "phase": "normal", "order": 1,
            },
        },
        "contributes": { "blackbird": {
            "api": 1, "projectKey": id, "settings": settings,
            "build": [{
                "stage": "link", "when": { "anySettingTrue": ids },
                "effect": { "type": "runtimeModule", "module": id },
            }],
        } },
    })
}

/// The folder BO3 Mod Tools Setup keeps an install's receipts in: FNV-1a of its lowercase path.
fn install_key(game: &str) -> u64 {
    game.trim_end_matches('\\')
        .to_lowercase()
        .bytes()
        .fold(0xcbf2_9ce4_8422_2325, |hash, byte| (hash ^ u64::from(byte)).wrapping_mul(0x100_0000_01b3))
}
