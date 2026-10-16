//! BB-INST-04: the game language from the appmanifest.

mod common;

use bo3::{GameLanguage, detect_game_language};
use common::*;

fn game_with_language(root: &std::path::Path, language: &str) -> String {
    let lib = make_library(&root.join("SteamLibrary"));
    let game = make_install(&common_bo3(&lib));
    write_manifest(&lib, "311210", "Call of Duty Black Ops III", language);
    s(&game)
}

#[test]
fn bb_inst_04_language_from_user_config_not_mounted_config() {
    let tmp = tempfile::tempdir().unwrap();
    // The fixture's MountedConfig says english; UserConfig wins.
    let game = game_with_language(tmp.path(), "latam");
    assert_eq!(detect_game_language(&game, &probe()), GameLanguage::Spanish);
    let game = game_with_language(&tmp.path().join("b"), "tchinese");
    assert_eq!(detect_game_language(&game, &probe()).as_str(), "traditionalchinese");
}

#[test]
fn bb_inst_04_steam_to_game_language_map() {
    let cases = [
        ("english", "english"),
        ("french", "french"),
        ("italian", "italian"),
        ("spanish", "spanish"),
        ("latam", "spanish"),
        ("german", "german"),
        ("portuguese", "portuguese"),
        ("brazilian", "portuguese"),
        ("russian", "russian"),
        ("polish", "polish"),
        ("japanese", "japanese"),
        ("tchinese", "traditionalchinese"),
        ("schinese", "simplifiedchinese"),
        ("arabic", "englisharabic"),
        ("TChinese", "traditionalchinese"),
    ];
    for (steam, game) in cases {
        assert_eq!(GameLanguage::from_steam(steam).map(GameLanguage::as_str), Some(game), "{steam}");
    }
    assert_eq!(GameLanguage::from_steam("koreana"), None);
}

#[test]
fn bb_inst_04_falls_back_to_english() {
    let tmp = tempfile::tempdir().unwrap();
    // A language BO3 doesn't ship.
    let game = game_with_language(&tmp.path().join("a"), "koreana");
    assert_eq!(detect_game_language(&game, &probe()), GameLanguage::English);
    // An empty language.
    let game = game_with_language(&tmp.path().join("b"), "");
    assert_eq!(detect_game_language(&game, &probe()), GameLanguage::English);
    // No manifest.
    let lib = make_library(&tmp.path().join("c"));
    let game = make_game(&common_bo3(&lib));
    assert_eq!(detect_game_language(&s(&game), &probe()), GameLanguage::English);
    // A manifest without UserConfig: MountedConfig doesn't count.
    write(
        &lib.join("steamapps").join("appmanifest_311210.acf"),
        "\"AppState\" { \"MountedConfig\" { \"language\" \"german\" } }",
    );
    assert_eq!(detect_game_language(&s(&game), &probe()), GameLanguage::English);
    // Blank or root game paths.
    assert_eq!(detect_game_language("", &probe()), GameLanguage::English);
    assert_eq!(detect_game_language("C:\\", &probe()), GameLanguage::English);
}

#[test]
fn bb_inst_04_manifest_parsing_accepts_the_csharp_regex_inputs() {
    use bo3::steam::user_config_language_from_acf as lang;
    // The regex was case-insensitive and allowed no whitespace between key and value.
    assert_eq!(lang("\"userconfig\"{\"LANGUAGE\"\"french\"}").as_deref(), Some("french"));
    // It skipped other keys before language, and a UserConfig without one.
    assert_eq!(
        lang("\"UserConfig\" { } \"UserConfig\" { \"x\" \"1\" \"language\" \"german\" }").as_deref(),
        Some("german")
    );
    // A truncated file still reads.
    assert_eq!(lang("\"AppState\" { \"UserConfig\" { \"language\" \"polish\"").as_deref(), Some("polish"));
    // An empty value is skipped for a later one.
    assert_eq!(lang("\"UserConfig\" { \"language\" \"\" \"language\" \"russian\" }").as_deref(), Some("russian"));
}
