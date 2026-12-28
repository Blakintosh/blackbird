//! A stand-in for the Mod Tools' executables in a fake install, so builds can be driven end to end without a real
//! BO3 install. Built by `xtask/fake-bo3/make.ps1` as every tool name. Behaviour by its own file name:
//!
//! - `dragon.exe -capabilities` prints JSON; bare, it prints usage listing `-progress`; with `-progress <pipe>`
//!   it writes progress events to the pipe while it "links".
//!   With `-modules <file>` it names each module in the request, and fails when the request can't be read.
//! - `hexagon.exe` (Crucible) does the same for `--hx-capabilities` and `--hx-progress <pipe>`.
//! - Every tool prints its arguments and a few lines over about two seconds, then exits 0.
//! - `FAKE_TOOL_ERRORS=1` adds a `^1ERROR:` line; `FAKE_TOOL_EXIT=<n>` changes the exit code.
//! - `BlackOps3.exe` stays up until killed (for Close game).

use std::io::Write;
use std::time::Duration;

fn main() {
    let exe = std::env::current_exe().ok().and_then(|p| p.file_name().map(|n| n.to_string_lossy().to_lowercase())).unwrap_or_default();
    let args: Vec<String> = std::env::args().skip(1).collect();
    if exe == "blackops3.exe" {
        loop {
            std::thread::sleep(Duration::from_secs(1));
        }
    }
    if exe == "dragon.exe" {
        if args.first().is_some_and(|a| a == "-capabilities") {
            println!(r#"{{"version":"0.9.0-fake","capabilities":["stock-carry","stock-sound","runtime-modules","hotpatch"],"commit":"0123456789abcdef","build_date":"16 Oct 2026 12:00","carry_contract":1}}"#);
            return;
        }
        if args.is_empty() {
            println!("usage: dragon [options]\n  -progress <pipe>  report progress");
            return;
        }
    }
    if exe == "hexagon.exe" && args.first().is_some_and(|a| a == "--hx-capabilities") {
        println!(r#"{{"id":"hexagon","version":"0.1.0-fake","capabilities":["progress"]}}"#);
        return;
    }
    println!("{exe} {}", args.join(" "));
    if let Some(file) = args.iter().position(|a| a == "-modules").and_then(|i| args.get(i + 1)) {
        let request = std::fs::read_to_string(file).unwrap_or_default();
        if !request.contains("bo3mt.link-modules/1") {
            println!("^1ERROR: [Modules] {file} isn't a module request");
            std::process::exit(1);
        }
        // Only the modules themselves have a `name`; `deployName` and `filename` don't match.
        for name in request.split("\"name\": \"").skip(1).filter_map(|rest| rest.split('"').next()) {
            println!("[Modules] {name}");
        }
    }
    let pipe = args.iter().position(|a| a == "-progress" || a == "--hx-progress").and_then(|i| args.get(i + 1)).and_then(|p| std::fs::OpenOptions::new().write(true).open(p).ok());
    let mut pipe = pipe;
    if let Some(p) = pipe.as_mut() {
        writeln!(p, r#"{{"event":"run","zones":1}}"#).ok();
        writeln!(p, r#"{{"event":"zone","zone":"zm_fake","index":0,"count":1}}"#).ok();
    }
    let stage = if exe == "hexagon.exe" { "Processing brushes" } else { "Linking assets" };
    for i in 1..=20 {
        println!("^7Processing asset {i} of 20");
        if i == 10 {
            println!("^3WARNING: fake warning from {exe}");
        }
        if i == 15 && std::env::var("FAKE_TOOL_ERRORS").is_ok_and(|v| v == "1") {
            println!("^1ERROR: fake error from {exe}");
        }
        if let Some(p) = pipe.as_mut() {
            writeln!(p, r#"{{"event":"progress","pct":{},"label":"{stage}","done":{i},"total":20,"eta":{}}}"#, i * 5, (20 - i) / 10).ok();
        }
        std::io::stdout().flush().ok();
        std::thread::sleep(Duration::from_millis(100));
    }
    if let Some(p) = pipe.as_mut() {
        writeln!(p, r#"{{"event":"end"}}"#).ok();
    }
    let code = std::env::var("FAKE_TOOL_EXIT").ok().and_then(|c| c.parse().ok()).unwrap_or(0);
    std::process::exit(code);
}
