//! BB-PROJ-01: map and mod discovery, project keys, map templates.

mod common;

use bo3::{MOD_ZONES, ProjectKey, ProjectKind, scan_map_templates, scan_maps, scan_mods, scan_projects};
use common::*;

#[test]
fn bb_proj_01_maps_need_a_zone_named_after_the_folder() {
    let tmp = tempfile::tempdir().unwrap();
    let game = make_game(&tmp.path().join("BO3"));
    let usermaps = game.join("usermaps");
    touch(&usermaps.join("zm_factory2/zone_source/zm_factory2.zone"));
    touch(&usermaps.join("mp_alpha/zone_source/mp_alpha.zone"));
    touch(&usermaps.join("wrong_zone/zone_source/other.zone"));
    std::fs::create_dir_all(usermaps.join("empty")).unwrap();
    touch(&usermaps.join("loose_file.zone"));

    let maps = scan_maps(&s(&game), &probe());
    let names: Vec<_> = maps.iter().map(|m| m.name.as_str()).collect();
    assert_eq!(names, ["mp_alpha", "zm_factory2"]);
    let map = &maps[1];
    assert_eq!(map.kind, ProjectKind::Map);
    assert_eq!(map.path, usermaps.join("zm_factory2"));
    assert_eq!(map.zones.len(), 1);
    assert_eq!(map.zones[0].name, "zm_factory2");
    assert_eq!(map.zones[0].file, usermaps.join("zm_factory2").join("zone_source").join("zm_factory2.zone"));
}

#[test]
fn bb_proj_01_mods_need_at_least_one_mod_zone_kept_in_order() {
    let tmp = tempfile::tempdir().unwrap();
    let game = make_game(&tmp.path().join("BO3"));
    let mods = game.join("mods");
    for zone in ["zm_mod", "core_mod", "mp_mod"] {
        touch(&mods.join(format!("bigmod/zone_source/{zone}.zone")));
    }
    touch(&mods.join("zmonly/zone_source/zm_mod.zone"));
    touch(&mods.join("notamod/zone_source/notamod.zone"));
    touch(&mods.join("notamod/zone_source/sp_mod.zone"));

    let found = scan_mods(&s(&game), &probe());
    let names: Vec<_> = found.iter().map(|m| m.name.as_str()).collect();
    assert_eq!(names, ["bigmod", "zmonly"]);
    let zones: Vec<_> = found[0].zones.iter().map(|z| z.name.as_str()).collect();
    assert_eq!(zones, ["core_mod", "mp_mod", "zm_mod"]);
    assert_eq!(found[0].zones[2].file, mods.join("bigmod").join("zone_source").join("zm_mod.zone"));
    assert_eq!(MOD_ZONES, ["core_mod", "mp_mod", "cp_mod", "zm_mod"]);
    assert!(found.iter().all(|m| m.kind == ProjectKind::Mod));
}

#[test]
fn bb_proj_01_projects_list_maps_then_mods_with_distinct_keys() {
    let tmp = tempfile::tempdir().unwrap();
    let game = make_game(&tmp.path().join("BO3"));
    touch(&game.join("usermaps/Shared/zone_source/Shared.zone"));
    touch(&game.join("mods/Shared/zone_source/core_mod.zone"));

    let projects = scan_projects(&s(&game), &probe());
    let keys: Vec<_> = projects.iter().map(|p| p.key().to_string()).collect();
    assert_eq!(keys, ["map:Shared", "mod:Shared"]);
    assert_eq!(ProjectKey::new(ProjectKind::Mod, "Shared").as_str(), "mod:Shared");
}

#[test]
fn bb_proj_01_missing_or_blank_game_folder_finds_nothing() {
    let tmp = tempfile::tempdir().unwrap();
    assert!(scan_projects(&s(&tmp.path().join("nowhere")), &probe()).is_empty());
    assert!(scan_projects("", &probe()).is_empty());
    let game = make_game(&tmp.path().join("BO3"));
    assert!(scan_projects(&s(&game), &probe()).is_empty());
}

#[test]
fn bb_proj_01_map_templates_need_a_usermaps_template_tree() {
    let tmp = tempfile::tempdir().unwrap();
    let tools = make_tools(&tmp.path().join("BO3"));
    let templates = tools.join("rex").join("templates");
    for name in ["zm_template", "MP Template", "mp_template"] {
        std::fs::create_dir_all(templates.join(name).join("usermaps").join("template")).unwrap();
    }
    std::fs::create_dir_all(templates.join("Mod").join("mods")).unwrap();

    assert_eq!(scan_map_templates(&s(&tools), &probe()), ["MP Template", "mp_template", "zm_template"]);
    assert!(scan_map_templates("", &probe()).is_empty());
}
