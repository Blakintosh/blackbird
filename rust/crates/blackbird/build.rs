//! Ships Blackbird's own `steam_api64.dll` beside the exe, in `steam\` (BB-WS-01). It's the copy the C# app ships
//! (`Blackbird\native\win-x64`), kept in a subfolder so it never replaces the older one BO3 has in its `bin`.
//!
//! Also embeds the C# app's `blackbird.ico` as icon resource 1: Explorer shows it for the exe, and GPUI loads that
//! resource for the window class, so the taskbar, Alt+Tab and the window menu show it too.

use std::path::PathBuf;

fn main() {
    // Installs keep DXVK's dxgi.dll and d3d11.dll (and others) beside the exe in the BO3 bin folder for the Mod Tools. Static imports
    // resolve from the exe's folder before main runs, so these are delay-loaded instead: they load on first use, after main's
    // SetDefaultDllDirectories(System32 | UserDirs), and so always from System32. The C# apps got this for free (.NET loads
    // them late); without it GPUI meets DXVK, which has no CreateSwapChainForComposition.
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        for dll in ["d3d11.dll", "dxgi.dll", "dcomp.dll", "d3dcompiler_47.dll"] {
            println!("cargo:rustc-link-arg-bins=/DELAYLOAD:{dll}");
        }
        println!("cargo:rustc-link-arg-bins=delayimp.lib");
    }
    let manifest = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap_or_default());
    embed_icon(&manifest);
    let source = manifest.join("../../../Blackbird/native/win-x64/steam_api64.dll");
    println!("cargo:rerun-if-changed={}", source.display());
    // OUT_DIR is target\<profile>\build\blackbird-<hash>\out; the exe lands in target\<profile>.
    let Some(profile_dir) =
        std::env::var_os("OUT_DIR").map(PathBuf::from).and_then(|out| out.ancestors().nth(3).map(PathBuf::from))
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

// allow: a build script, not the app; the app tier's IO rule (go through bb-services) doesn't apply here.
#[allow(clippy::disallowed_methods)]
fn embed_icon(manifest: &std::path::Path) {
    let icon = manifest.join("../../../Blackbird/Assets/blackbird.ico");
    println!("cargo:rerun-if-changed={}", icon.display());
    let Some(out) = std::env::var_os("OUT_DIR").map(PathBuf::from) else {
        return;
    };
    // The script names the icon by absolute path, so it's written beside the build output rather than kept in the tree.
    let icon = icon.canonicalize().unwrap_or(icon);
    let script = out.join("blackbird.rc");
    let line = format!("1 ICON \"{}\"\n", icon.display().to_string().trim_start_matches(r"\\?\").replace('\\', "\\\\"));
    if std::fs::write(&script, line).is_err() {
        println!("cargo:warning=couldn't write {}; the exe will have no icon", script.display());
        return;
    }
    if let Err(error) = embed_resource::compile(&script, embed_resource::NONE).manifest_optional() {
        println!("cargo:warning=couldn't embed the app icon: {error}");
    }
}
