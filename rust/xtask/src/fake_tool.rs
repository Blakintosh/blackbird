//! A stand-in for the Mod Tools' executables in a fake install (`fixture.rs`), so builds can be driven end to end
//! without a real one. It is copied under every tool's name, and behaves by the name it runs under:
//!
//! - `dragon.exe` and `hexagon.exe` (Crucible) describe themselves when asked, and report progress to the pipe they
//!   are given.
//! - `dragon.exe -modules <file>` holds the request to the contract, puts the modules' DLLs in the zone folder, takes
//!   out the ones that are no longer in it, and records them in `linker.lock`, as Dragon does.
//! - `linker_modtools.exe` refuses Dragon's options.
//! - `gdtdb.exe` writes its database.
//! - `BlackOps3.exe` runs until it is ended.
//!
//! What a tool does also depends on the project it is given: one whose name has `held` in it stops half-way until it
//! is ended, so cancelling never races the tool, and one with `faulty` prints an error and fails.

#![allow(clippy::print_stdout)] // allow: a tool's output is what it prints.

use std::fs;
use std::io::{ErrorKind, Write as _};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Duration;

use serde_json::{Value, json};

const DRAGON: &str = r#"{"version":"0.9.0-fake","capabilities":["stock-carry","stock-sound","runtime-modules","hotpatch"],"commit":"0123456789abcdef","build_date":"16 Oct 2026 12:00","carry_contract":1}"#;
const CRUCIBLE: &str = r#"{"id":"hexagon","version":"0.1.0-fake","capabilities":["progress"]}"#;

fn main() -> ExitCode {
    let exe = std::env::current_exe().unwrap_or_default();
    let name = exe.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let first = args.first().map_or("", String::as_str);
    match (name.as_str(), first) {
        ("blackops3.exe", _) => hold(),
        ("dragon.exe", "-capabilities") => println!("{DRAGON}"),
        ("dragon.exe", "") => println!("usage: dragon [options]\n  -progress <pipe>  report progress"),
        ("hexagon.exe", "--hx-capabilities") => println!("{CRUCIBLE}"),
        _ => {
            println!("{name} {}", args.join(" "));
            if let Err(why) = work(&name, &exe, &args) {
                println!("^1ERROR: {why}");
                return ExitCode::FAILURE;
            }
        }
    }
    ExitCode::SUCCESS
}

fn hold() -> ! {
    loop {
        std::thread::sleep(Duration::from_secs(60));
    }
}

fn after<'a>(args: &'a [String], switch: &str) -> Option<&'a str> {
    args.iter().position(|a| a == switch).and_then(|i| args.get(i + 1)).map(String::as_str)
}

fn work(name: &str, exe: &Path, args: &[String]) -> Result<(), String> {
    let bin = exe.parent().ok_or("no folder")?;
    if name == "gdtdb.exe" {
        return fs::write(bin.join("gdt.db"), "fake database").map_err(|e| e.to_string());
    }
    if name == "linker_modtools.exe" && args.iter().any(|a| a == "-modules" || a == "-progress" || a == "-env") {
        return Err("unknown option".into());
    }
    if name == "dragon.exe"
        && let Some(file) = after(args, "-modules")
    {
        let project = after(args, "-fs_game").or_else(|| after(args, "-modsource")).ok_or("no project")?;
        let install = bin.parent().ok_or("no install")?;
        let folder = ["usermaps", "mods"].map(|kind| install.join(kind).join(project));
        let folder = folder.into_iter().find(|f| f.is_dir()).ok_or(format!("no project {project}"))?;
        link_modules(Path::new(file), &folder, after(args, "-env") == Some("ship"))
            .map_err(|why| format!("[Modules] {why}"))?;
    }

    let mut pipe = after(args, "-progress")
        .or_else(|| after(args, "--hx-progress"))
        .and_then(|p| fs::OpenOptions::new().write(true).open(p).ok());
    let mut tell = |event: Value| {
        if let Some(pipe) = pipe.as_mut() {
            writeln!(pipe, "{event}").ok();
        }
    };
    let about = args.join(" ");
    tell(json!({ "event": "run", "zones": 1 }));
    tell(json!({ "event": "zone", "zone": "zm_fake", "index": 0, "count": 1 }));
    let label = if name == "hexagon.exe" { "Processing brushes" } else { "Linking assets" };
    for i in 1..=20 {
        println!("^7Processing asset {i} of 20");
        tell(json!({ "event": "progress", "pct": i * 5, "label": label, "done": i, "total": 20, "eta": 1 }));
        if i == 10 {
            println!("^3WARNING: fake warning from {name}");
            if about.contains("faulty") {
                return Err(format!("fake error from {name}"));
            }
            if about.contains("held") {
                std::io::stdout().flush().ok();
                hold();
            }
        }
    }
    tell(json!({ "event": "end" }));
    Ok(())
}

/// What Dragon does with a `bo3mt.link-modules/1` request, as far as a launcher can see it.
fn link_modules(request: &Path, project: &Path, ship: bool) -> Result<(), String> {
    let said = |e: std::io::Error| e.to_string();
    let request: Value = serde_json::from_slice(&fs::read(request).map_err(said)?).map_err(|e| e.to_string())?;
    if request["schema"] != "bo3mt.link-modules/1" {
        return Err(format!("unknown schema {}", request["schema"]));
    }
    let install = PathBuf::from(request["install"].as_str().ok_or("no install folder")?);
    let zone = project.join("zone");
    fs::create_dir_all(&zone).map_err(said)?;
    let lock = project.join("linker.lock");
    let before: Value = fs::read(&lock).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();

    let (mut files, mut stuck) = (Vec::new(), Vec::new());
    for module in request["modules"].as_array().ok_or("no modules")? {
        let text =
            |value: &Value, what: &str| value.as_str().map(str::to_owned).ok_or(format!("no {what} in {module}"));
        let (id, name, runtime) = (text(&module["id"], "id")?, text(&module["name"], "name")?, &module["runtime"]);
        if runtime["api"] != 1 || !module["options"].is_object() {
            return Err(format!("{name} can't be read"));
        }
        let dev_only = runtime["scope"] == "dev-only";
        if ship && dev_only {
            continue;
        }
        let (source, file) =
            (text(&runtime["dll"]["source"], "source")?, text(&runtime["dll"]["deployName"], "deployName")?);
        fs::copy(install.join(&source), zone.join(&file)).map_err(|e| format!("{name}: {source}: {e}"))?;
        println!("[Modules] {name}: {file}");
        files.push(json!({
            "entry": id, "module": name, "file": file, "zone": zone, "source": source, "dev_only": dev_only, "user": false,
            "sha256": "",
        }));
    }
    for old in before["deployed"]["files"].as_array().into_iter().flatten() {
        if let Some(file) = old["file"].as_str()
            && !files.iter().any(|f| f["file"] == old["file"])
        {
            let name = old["module"].as_str().unwrap_or_default();
            match fs::remove_file(zone.join(file)) {
                Err(e) if e.kind() != ErrorKind::NotFound => {
                    stuck.push(format!("couldn't remove {name}: {file}: {e}"));
                    files.push(old.clone());
                }
                _ => println!("[Modules] Removed {name}: {file}"),
            }
        }
    }
    fs::write(lock, json!({ "deployed": { "files": files } }).to_string()).map_err(said)?;
    if stuck.is_empty() { Ok(()) } else { Err(stuck.join("; ")) }
}

#[cfg(test)]
mod tests {
    use std::os::windows::fs::OpenOptionsExt as _;

    use super::*;

    #[test]
    fn a_module_that_cant_be_removed_stays_in_the_inventory_and_fails_the_link() {
        let dir = tempfile::tempdir().unwrap();
        let (request, dll) = (dir.path().join("request.json"), dir.path().join("zone/livewire.dll"));
        fs::write(dir.path().join("source.dll"), "MZ").unwrap();
        let link = |modules: Value| {
            let request_text = json!({ "schema": "bo3mt.link-modules/1", "install": dir.path(), "modules": modules });
            fs::write(&request, request_text.to_string()).unwrap();
            link_modules(&request, dir.path(), false)
        };
        let deployed = || {
            let lock: Value = serde_json::from_slice(&fs::read(dir.path().join("linker.lock")).unwrap()).unwrap();
            lock["deployed"]["files"].as_array().unwrap().iter().map(|f| f["file"].clone()).collect::<Vec<_>>()
        };
        let runtime = json!({ "api": 1, "dll": { "source": "source.dll", "deployName": "livewire.dll" } });
        link(json!([{ "id": "livewire", "name": "Livewire", "options": {}, "runtime": runtime }])).unwrap();
        assert!(dll.is_file());

        // The game has it open: others may read it but not delete it.
        const FILE_SHARE_READ: u32 = 1;
        let game = fs::OpenOptions::new().read(true).share_mode(FILE_SHARE_READ).open(&dll).unwrap();
        assert!(link(json!([])).unwrap_err().contains("Livewire"));
        assert_eq!(deployed(), ["livewire.dll"]);

        drop(game);
        link(json!([])).unwrap();
        assert!(!dll.exists() && deployed().is_empty());
    }
}
