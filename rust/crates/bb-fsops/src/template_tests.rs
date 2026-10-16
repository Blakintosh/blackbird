use super::*;
use std::fs;

struct Fixture {
    _dir: tempfile::TempDir,
    game: PathBuf,
    tools: PathBuf,
}

fn fixture() -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let game = dir.path().join("game");
    let tools = dir.path().join("tools");
    fs::create_dir_all(&game).unwrap();
    fs::create_dir_all(tools.join("rex").join("templates")).unwrap();
    Fixture { _dir: dir, game, tools }
}

fn put(path: &Path, bytes: &[u8]) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, bytes).unwrap();
}

fn zm_template(f: &Fixture) -> PathBuf {
    let t = f.tools.join(r"rex\templates\ZM Mod Level");
    put(
        &t.join(r"usermaps\template\zone_source\template.zone"),
        b"\xEF\xBB\xBF>mode,zm\r\nscriptparsetree,scripts/zm/template.gsc\r\n// templates stay\r\n",
    );
    put(
        &t.join(r"usermaps\template\scripts\zm\template.gsc"),
        b"// caf\xE9\r\n#using scripts\\zm\\template_fx;\r\nmy_template Template templates template1 template\r\n",
    );
    put(&t.join(r"usermaps\template\images\template.png"), b"\x89PNG template \xFF\x00");
    put(
        &t.join(r"map_source\zm\template.map"),
        b"iwmap 4\r\n// entity 0\r\n{\r\nguid \"{0a1b2c3d-1111-2222-3333-444455556666}\"\r\n\"classname\" \"template\"\r\n}\r\n",
    );
    t
}

#[test]
fn bb_ops_01_new_map_replaces_the_token_keeps_encoding_and_regenerates_guids() {
    let f = fixture();
    zm_template(&f);

    let created = create_map_from_template(&f.game, &f.tools, "zm_new", "ZM Mod Level").unwrap();

    let relative: Vec<String> =
        created.iter().map(|p| p.strip_prefix(&f.game).unwrap().display().to_string()).collect();
    assert_eq!(
        relative,
        [
            r"map_source\zm\zm_new.map",
            r"usermaps\zm_new\images\zm_new.png",
            r"usermaps\zm_new\zone_source\zm_new.zone",
            r"usermaps\zm_new\scripts\zm\zm_new.gsc",
        ]
    );
    let read = |p: &str| fs::read(f.game.join(p)).unwrap();
    assert_eq!(
        read(r"usermaps\zm_new\zone_source\zm_new.zone"),
        b"\xEF\xBB\xBF>mode,zm\r\nscriptparsetree,scripts/zm/zm_new.gsc\r\n// templates stay\r\n"
    );
    assert_eq!(
        read(r"usermaps\zm_new\scripts\zm\zm_new.gsc"),
        b"// caf\xE9\r\n#using scripts\\zm\\zm_new_fx;\r\nmy_template Template templates template1 zm_new\r\n"
    );
    assert_eq!(read(r"usermaps\zm_new\images\zm_new.png"), b"\x89PNG template \xFF\x00");

    let map = String::from_utf8(read(r"map_source\zm\zm_new.map")).unwrap();
    let guid_line = map.lines().find(|l| l.starts_with("guid")).unwrap();
    assert_eq!(guid_line.len(), "guid \"{0A1B2C3D-1111-2222-3333-444455556666}\"".len());
    assert_ne!(guid_line, "guid \"{0a1b2c3d-1111-2222-3333-444455556666}\"");
    assert_eq!(guid_line, guid_line.to_uppercase().replace("GUID", "guid"));
    assert_eq!(map.replace(guid_line, "G"), "iwmap 4\r\n// entity 0\r\n{\r\nG\r\n\"classname\" \"zm_new\"\r\n}\r\n");
}

#[test]
fn bb_ops_01_token_and_guid_rules() {
    assert_eq!(replace_template_token(r"usermaps\template\template_fx.gsc", "zm_x"), r"usermaps\zm_x\zm_x_fx.gsc");
    assert_eq!(
        replace_template_token("zm_template _template templates Template", "zm_x"),
        "zm_template _template templates Template"
    );
    assert_eq!(replace_template_token("(template)", "zm_x"), "(zm_x)");
    let mut n = 0;
    let replaced = replace_guids("guid \"1-2\" guid \"{AB}\" guid \"{}\" myguid \"{c}\" guid \"x\"", || {
        n += 1;
        format!("<{n}>")
    });
    assert_eq!(replaced, "guid \"<1>\" guid \"<2>\" guid \"{}\" myguid \"<3>\" guid \"x\"");
    assert_eq!(fallback_mod_zone("zm_mod"), ">mode,zm\r\n>type,common\r\n\r\n#include \"zm_mod.class\"\r\n");
}

#[test]
fn bb_ops_01_refuses_to_overwrite_and_checks_first() {
    let f = fixture();
    zm_template(&f);
    put(&f.game.join(r"map_source\zm\zm_new.map"), b"someone else's");

    let error = create_map_from_template(&f.game, &f.tools, "zm_new", "ZM Mod Level").unwrap_err();
    assert_eq!(
        error.to_string(),
        format!(
            "{} already exists, and creating the project would overwrite it.",
            f.game.join(r"map_source\zm\zm_new.map").display()
        )
    );
    assert!(!f.game.join("usermaps").exists());
    assert_eq!(fs::read(f.game.join(r"map_source\zm\zm_new.map")).unwrap(), b"someone else's");

    fs::create_dir_all(f.game.join(r"usermaps\zm_taken")).unwrap();
    let error = create_map_from_template(&f.game, &f.tools, "zm_taken", "ZM Mod Level").unwrap_err();
    assert_eq!(error.to_string(), "A map folder named zm_taken already exists.");

    let error = create_map_from_template(&f.game, &f.tools, "zm_x", "Nope").unwrap_err();
    assert_eq!(
        error.to_string(),
        format!("The “Nope” map template isn't in {}.", f.tools.join(r"rex\templates").display())
    );

    put(&f.tools.join(r"rex\templates\Empty\usermaps\template\readme.txt"), b"x");
    let error = create_map_from_template(&f.game, &f.tools, "zm_x", "Empty").unwrap_err();
    assert_eq!(error.to_string(), "The “Empty” template has no usermaps\\template\\zone_source\\template.zone.");

    let error = create_map_from_template(Path::new(""), &f.tools, "zm_x", "ZM Mod Level").unwrap_err();
    assert_eq!(error.to_string(), "The Black Ops III folder isn't set. Choose it in Setup Doctor.");
    let error = create_map_from_template(&f.game, Path::new("relative"), "zm_x", "ZM Mod Level").unwrap_err();
    assert_eq!(error.to_string(), "The Mod Tools folder isn't set. Choose it in Setup Doctor.");
}

#[test]
fn bb_ops_01_rolls_back_what_it_created() {
    let f = fixture();
    let t = f.tools.join(r"rex\templates\ZM Mod Level");
    put(&t.join(r"usermaps\template\zone_source\template.zone"), b">mode,zm\r\n");
    put(&t.join(r"usermaps\template\a.txt"), b"a");
    put(&t.join(r"sound_assets\template\deep\b.txt"), b"b");
    // A file where a folder must go: the copy fails after usermaps\zm_new\a.txt exists.
    put(&f.game.join("sound_assets"), b"in the way");

    let error = create_map_from_template(&f.game, &f.tools, "zm_new", "ZM Mod Level").unwrap_err();

    assert!(matches!(error, CreateError::Io { .. }));
    let left: Vec<String> =
        fs::read_dir(&f.game).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
    assert_eq!(left, ["sound_assets"]);
}

#[test]
fn bb_ops_02_new_mod_with_chosen_zones_and_the_fallback_header() {
    let f = fixture();
    put(
        &f.tools.join(r"rex\templates\Mod\mods\template\zone_source\core_mod.zone"),
        b">mode,core\r\n// template mod\r\n",
    );

    let created = create_mod(&f.game, &f.tools, "my_mod", &["ZM_MOD", "core_mod", "bogus"]).unwrap();

    let relative: Vec<String> =
        created.iter().map(|p| p.strip_prefix(&f.game).unwrap().display().to_string()).collect();
    assert_eq!(relative, [r"mods\my_mod\zone_source\core_mod.zone", r"mods\my_mod\zone_source\zm_mod.zone"]);
    assert_eq!(
        fs::read(f.game.join(r"mods\my_mod\zone_source\core_mod.zone")).unwrap(),
        b">mode,core\r\n// my_mod mod\r\n"
    );
    assert_eq!(
        fs::read(f.game.join(r"mods\my_mod\zone_source\zm_mod.zone")).unwrap(),
        b">mode,zm\r\n>type,common\r\n\r\n#include \"zm_mod.class\"\r\n"
    );
    assert!(f.game.join(r"mods\my_mod\zone").is_dir());

    assert_eq!(create_mod(&f.game, &f.tools, "x", &["nope"]).unwrap_err().to_string(), "Choose at least one zone.");
    assert_eq!(
        create_mod(&f.game, &f.tools, "my_mod", &["mp_mod"]).unwrap_err().to_string(),
        "A mod folder named my_mod already exists."
    );
}
