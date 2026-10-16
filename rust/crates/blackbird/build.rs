//! Ships Blackbird's own `steam_api64.dll` beside the exe, in `steam\` (BB-WS-01). It's the copy the C# app ships
//! (`Blackbird\native\win-x64`), kept in a subfolder so it never replaces the older one BO3 has in its `bin`.

use std::path::PathBuf;

fn main() {
    let manifest = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap_or_default());
    let source = manifest.join("../../../Blackbird/native/win-x64/steam_api64.dll");
    println!("cargo:rerun-if-changed={}", source.display());
    // OUT_DIR is target\<profile>\build\blackbird-<hash>\out; the exe lands in target\<profile>.
    let Some(profile_dir) = std::env::var_os("OUT_DIR").map(PathBuf::from).and_then(|out| out.ancestors().nth(3).map(PathBuf::from))
    else {
        return;
    };
    let target = profile_dir.join("steam");
    if std::fs::create_dir_all(&target).is_err() || std::fs::copy(&source, target.join("steam_api64.dll")).is_err() {
        println!(
            "cargo:warning=couldn't copy {} into {}; Publish will say Steam isn't available",
            source.display(),
            target.display()
        );
    }
}
