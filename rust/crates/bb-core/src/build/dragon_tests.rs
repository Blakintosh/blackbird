use super::*;

fn dep(assets: i32, aliases: i32) -> StockDependency {
    StockDependency { marker: "m".into(), assets, sound_aliases: aliases }
}

#[test]
fn bb_build_09_exit_codes_decide_fallback() {
    assert_eq!(after_step(0, false, false), Next::Accept);
    assert_eq!(after_step(1, true, false), Next::Accept);
    assert_eq!(after_step(EXIT_UNSUPPORTED, false, false), Next::UseStockLinker);
    assert_eq!(after_step(EXIT_INTERNAL, false, false), Next::UseStockLinker);
    assert_eq!(after_step(EXIT_UNSUPPORTED, true, false), Next::FailStockCarry);
    assert_eq!(after_step(EXIT_INTERNAL, true, false), Next::FailStockCarry);
    // Modules are Dragon's too, but a normal failure is the link's own.
    assert_eq!(after_step(EXIT_UNSUPPORTED, false, true), Next::FailModules);
    assert_eq!(after_step(1, false, true), Next::Accept);
    assert_eq!(after_step(EXIT_STOCK_CARRY, false, false), Next::FailStockCarry);
    assert_eq!(after_step(EXIT_OUTPUTS_HELD, false, false), Next::Accept);
    assert_eq!(after_step(EXIT_OUTPUTS_HELD, true, false), Next::Accept);
    assert_eq!(hex_exit(EXIT_UNSUPPORTED), "0x0BB10001");
    assert_eq!(hex_exit(-1), "0xFFFFFFFF");
}

#[test]
fn bb_build_09_carry_failure_messages() {
    assert_eq!(
        carry_failure_message(EXIT_STOCK_CARRY, None),
        "Dragon couldn't carry every stock asset this project uses (exit 0x0BB10003). The stock linker can't link them, so it wasn't used. Create a local copy in Apex, or choose Dragon as the linker."
    );
    assert_eq!(
        carry_failure_message(EXIT_UNSUPPORTED, Some(&dep(4, 0))),
        "Dragon couldn't link this project (exit 0x0BB10001), and it uses stock assets only Dragon can link, so the stock linker wasn't used. Create a local copy in Apex, or choose Dragon as the linker."
    );
    assert_eq!(
        carry_failure_message(EXIT_STOCK_CARRY, Some(&dep(0, 2))),
        "Dragon couldn't carry every stock sound this project uses (exit 0x0BB10003). The stock linker can't link them, so it wasn't used. Apex's Stock sounds view can make local copies of them, or choose Dragon as the linker."
    );
    assert_eq!(
        carry_failure_message(EXIT_INTERNAL, Some(&dep(0, 1))),
        "Dragon couldn't link this project (exit 0x0BB10002), and it uses 1 stock sound only Dragon can link, so the stock linker wasn't used. Apex's Stock sounds view can make local copies of them, or choose Dragon as the linker."
    );
}

#[test]
fn bb_drag_01_headers_name_the_linker() {
    let info = DragonInfo {
        version: Some("1.0.0".into()),
        capabilities: vec![],
        commit: Some("a1b2c3d4e5f6a7b8".into()),
        built: Some("12 Oct 2026 21:04".into()),
        carry_contract: Some(1),
    };
    assert_eq!(
        header("C:\\d\\dragon.exe", Some(&info), false, None),
        "^4Dragon 1.0.0 (a1b2c3d4e, built 12 Oct 2026 21:04)"
    );
    assert_eq!(
        header("C:\\d\\dragon.exe", Some(&info), true, None),
        "^4Dragon 1.0.0 (dev build: C:\\d\\dragon.exe, a1b2c3d4e, built 12 Oct 2026 21:04)"
    );
    // A commit of 12 characters or fewer is shown whole (the C# rule: `Length > 12 ? [..9] : commit`).
    let short = DragonInfo { commit: Some("abcdef123456".into()), built: None, ..info.clone() };
    let written = Stamp { year: 2026, month: 10, day: 2, hour: 7, minute: 5 };
    assert_eq!(
        header("x", Some(&short), false, Some(written)),
        "^4Dragon 1.0.0 (abcdef123456, built 2 Oct 2026 07:05)"
    );
    assert_eq!(header("x", None, false, None), "^4Dragon (version unknown) ()");
    assert_eq!(
        stock_header("C:\\t\\bin\\linker_modtools.exe", None),
        "[launcher] Linking with the stock linker (linker_modtools.exe)."
    );
    assert_eq!(
        stock_header("C:\\t\\bin\\linker_modtools.exe", Some(SWITCHED_OFF_NOTE)),
        "[launcher] Linking with the stock linker (linker_modtools.exe). Dragon is installed, but the stock linker is chosen."
    );
    assert_eq!(
        stock_header("linker_modtools.exe", Some(PUBLISH_NOTE)),
        "[launcher] Linking with the stock linker (linker_modtools.exe). Prepare for publish always links with it."
    );
}

#[test]
fn bb_drag_02_marker_counts_when_it_carries_anything() {
    assert_eq!(stock_dependency("m", Some(r#"{"carried":[],"sound_aliases":0}"#)), None);
    assert_eq!(stock_dependency("m", Some(r#"{"carried":["a","b"]}"#)), Some(dep(2, 0)));
    assert_eq!(stock_dependency("m", Some(r#"{"carried":[],"sound_aliases":3}"#)), Some(dep(0, 3)));
    // Unreadable, not JSON, not an object, or no list: still a dependency.
    assert_eq!(stock_dependency("m", None), Some(dep(-1, 0)));
    assert_eq!(stock_dependency("m", Some("{ half")), Some(dep(-1, 0)));
    assert_eq!(stock_dependency("m", Some("[1]")), Some(dep(-1, 0)));
    assert_eq!(stock_dependency("m", Some(r#"{"sound_aliases":2.5}"#)), Some(dep(-1, 0)));
    let sounds = dep(0, 3);
    assert!(sounds.sound_only());
    assert_eq!(sounds.what(), "3 stock sounds");
    assert_eq!(sounds.capability(), "stock-sound");
    assert_eq!(dep(0, 1).what(), "1 stock sound");
    assert_eq!(dep(-1, 3).what(), "stock assets");
    assert_eq!(dep(2, 0).capability(), "stock-carry");
    assert_eq!(
        carry_marker_path("C:\\g\\usermaps\\zm_x", "zm_x"),
        "C:\\g\\usermaps\\zm_x\\zone_source\\zm_x.stockcarry.json"
    );
}

#[test]
fn bb_drag_03_stock_anyway_texts() {
    assert_eq!(
        stock_anyway_message(Some(&dep(3, 0))),
        "This map uses stock assets carried by Dragon. Install Dragon or switch it on; linking with the stock linker will leave those assets out."
    );
    assert_eq!(
        stock_anyway_message(Some(&dep(0, 2))),
        "This map uses 2 stock sounds carried by Dragon. Install Dragon or switch it on; linking with the stock linker will leave those sounds out. Apex's Stock sounds view can make local copies of them."
    );
    assert_eq!(
        stock_anyway_header("C:\\t\\bin\\linker_modtools.exe", Some(&dep(0, 2))),
        "^3[launcher] Linking with the stock linker (linker_modtools.exe) anyway: the 2 stock sounds Dragon carried for this map are left out."
    );
    assert_eq!(
        carry_blocked_reason(true, false, true, true, None).as_deref(),
        Some(
            "This project uses stock assets that only Dragon can link, and Dragon isn't chosen as the linker, so the stock linker would drop them. Create a local copy in Apex, or choose Dragon as the linker."
        )
    );
    assert_eq!(
        carry_blocked_reason(true, true, false, true, Some(&dep(0, 2))).as_deref(),
        Some(
            "This project uses 2 stock sounds that only Dragon can link, and Dragon isn't installed, so the stock linker would drop them. Apex's Stock sounds view can make local copies of them, or choose Dragon as the linker."
        )
    );
    assert_eq!(
        carry_blocked_reason(true, true, true, false, Some(&dep(0, 2))).as_deref(),
        Some(
            "This project uses 2 stock sounds that only Dragon can link, and this Dragon can't carry stock sounds, so the stock linker would drop them. Apex's Stock sounds view can make local copies of them, or choose Dragon as the linker."
        )
    );
    assert_eq!(carry_blocked_reason(true, true, true, true, None), None);
    assert_eq!(carry_blocked_reason(false, false, false, false, None), None);
}

#[test]
fn bb_drag_05_capabilities_json() {
    let out = "Dragon\n{\"version\":\"1.0.0\",\"capabilities\":[\"stock-carry\",\"stock-sound\",3],\"commit\":\"abc\",\"build_date\":\"1 Oct 2026\",\"carry_contract\":1,}\n";
    let info = parse_capabilities(out).unwrap();
    assert_eq!(info.version.as_deref(), Some("1.0.0"));
    assert_eq!(info.capabilities, vec!["stock-carry", "stock-sound"]);
    assert!(info.has_stock_carry() && info.has(STOCK_SOUND_CAPABILITY));
    assert_eq!(info.commit.as_deref(), Some("abc"));
    assert_eq!(info.built.as_deref(), Some("1 Oct 2026"));
    assert_eq!(info.carry_contract, Some(CARRY_CONTRACT));
    let old = parse_capabilities(r#"{"version":"0.1.0","built":"x, y"}"#).unwrap();
    assert_eq!(old.built.as_deref(), Some("x, y"));
    assert!(old.capabilities.is_empty());
    assert_eq!(parse_capabilities("usage: dragon [-progress <pipe>]"), None);
    assert_eq!(parse_capabilities("[1,2]"), None);
    assert!(supports_option("usage: dragon [-progress <pipe>]", "-progress"));
    assert!(!supports_option("usage: dragon", "-progress"));
}

#[test]
fn bb_build_08_dragon_location_and_environment() {
    assert_eq!(configured_path(None, "C:\\tools"), "C:\\tools\\bin\\dragon.exe");
    assert_eq!(configured_path(Some(""), "C:\\tools"), "C:\\tools\\bin\\dragon.exe");
    assert_eq!(configured_path(Some("D:\\dev\\dragon.exe"), "C:\\tools"), "D:\\dev\\dragon.exe");
    assert_eq!(configured_path(None, ""), "");
    assert_eq!(missing_reason(None, "C:\\tools\\bin\\dragon.exe", true), None);
    assert_eq!(
        missing_reason(None, "C:\\tools\\bin\\dragon.exe", false).as_deref(),
        Some(
            "Dragon isn't installed (Blackbird looks for C:\\tools\\bin\\dragon.exe). The stock linker links every build."
        )
    );
    assert_eq!(
        missing_reason(Some("D:\\d.exe"), "D:\\d.exe", false).as_deref(),
        Some("BLACKBIRD_DRAGON names D:\\d.exe, which doesn't exist. The stock linker links every build.")
    );
    assert!(is_override(Some("D:\\Dev\\Dragon.exe"), "d:\\dev\\dragon.exe"));
    assert!(!is_override(None, "d:\\dev\\dragon.exe"));
    assert_eq!(
        install_environment("C:\\Games\\BO3\\", "C:\\Games\\BO3"),
        vec![
            ("TA_GAME_PATH".to_string(), "C:\\Games\\BO3\\".to_string()),
            ("TA_TOOLS_PATH".to_string(), "C:\\Games\\BO3\\".to_string())
        ]
    );
    assert_eq!(
        install_environment("C:\\G", " "),
        vec![("TA_GAME_PATH".to_string(), "C:\\G\\".to_string()), ("TA_TOOLS_PATH".to_string(), "C:\\G\\".to_string())]
    );
    assert!(install_environment("", "").is_empty());
}
