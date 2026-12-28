//! Boot hygiene, before GPUI starts (`Program.Main`): DLL search hardening (BB-BOOT-01), finishing a previous update
//! (BB-BOOT-02), one Blackbird per data folder (BB-BOOT-03), and the crash path (BB-BOOT-04).

use std::sync::atomic::{AtomicBool, Ordering};

use winx::single_instance::{BLACKBIRD_MUTEX, Instance, InstanceGuard};

/// Runs the boot steps in order. None means another Blackbird has the data folder: it was brought to the front and
/// this one exits. Keep the guard for the life of the process.
pub fn start() -> Option<Option<InstanceGuard>> {
    // Installs often keep other copies of dxgi.dll and d3d11.dll beside modlauncher.exe for the Mod Tools.
    winx::dll_dirs::harden_dll_search().ok();

    // Before the single-instance check: after Install now, the version that started this one may still be exiting.
    // The variable is taken out of the environment so the tools Blackbird starts don't see it.
    let parent = bb_updates::win32::take_env(bb_updates::app::PARENT_VARIABLE);
    let data = bb_services::logs::data_dir();
    let options = bb_updates::app::AppUpdateOptions::blackbird(crate::updates::APP_VERSION, &data);
    bb_updates::app::AppUpdateIo::new(options).finish_previous_update(parent.as_deref());

    // `--install-module <zip>` (setup's "Continue with Blackbird"): shown by this one, or by the one already running.
    // Made absolute here: a running Blackbird has its own working folder.
    let handoff = crate::handoff::parse(std::env::args_os().skip(1)).map(|p| std::path::absolute(&p).unwrap_or(p));
    if let Some(zip) = &handoff {
        // This start may be about to hand over and exit, so nothing else would say that the module was lost.
        if let Err(error) = bb_services::handoff::forward(&data, zip) {
            let text = format!(
                "Blackbird couldn't open the module from BO3 Mod Tools Setup: {error}\n\nIn Blackbird, choose Tools > \
                 Modules, then Install from ZIP, and pick:\n{}",
                zip.display()
            );
            winx::message_box::show_fatal_error("Blackbird", &text).ok();
        }
    }
    let guard = match winx::single_instance::acquire(&mutex_name(std::env::var("BLACKBIRD_DATA_DIR").ok())) {
        Ok(Instance::First(guard)) => Some(guard),
        Ok(Instance::AlreadyRunning) => {
            winx::single_instance::activate_running_instance();
            return None;
        }
        // Without the mutex there's no way to tell; run rather than refuse to start.
        Err(_) => None,
    };
    install_panic_hook();
    Some(guard)
}

/// Two Blackbirds would race each other's settings and logs, so the mutex is per data folder: the usual one for
/// `%APPDATA%\Blackbird`, and its own for a `BLACKBIRD_DATA_DIR` copy (a dev or test run beside the real app).
fn mutex_name(data_dir: Option<String>) -> String {
    match data_dir.filter(|d| !d.is_empty()) {
        Some(dir) => {
            let hash = dir
                .to_lowercase()
                .bytes()
                .fold(0xcbf2_9ce4_8422_2325_u64, |h, b| (h ^ u64::from(b)).wrapping_mul(0x100_0000_01b3));
            format!("{BLACKBIRD_MUTEX}.{hash:016x}")
        }
        None => BLACKBIRD_MUTEX.to_string(),
    }
}

static REPORTED: AtomicBool = AtomicBool::new(false);

/// A panic is written to `crash.log` with its backtrace. One on the UI thread ends the app, so it also says so once,
/// in the native message box (`Program.ReportFatal`).
fn install_panic_hook() {
    std::panic::set_hook(Box::new(|info| {
        let file = bb_services::logs::data_dir().join("crash.log");
        let thread = std::thread::current();
        let source = format!("Unhandled panic on thread {}", thread.name().unwrap_or("unnamed"));
        let detail = format!("{info}\n{}", std::backtrace::Backtrace::force_capture());
        bb_services::crash::write(&file, &source, &detail);
        if thread.name() == Some("main") && !REPORTED.swap(true, Ordering::SeqCst) {
            let text = format!(
                "Blackbird ran into a problem it can't recover from and has to close.\n\nThe details are in:\n{}",
                file.display()
            );
            winx::message_box::show_fatal_error("Blackbird", &text).ok();
        }
    }));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bb_boot_03_the_mutex_is_per_data_folder() {
        let name = |dir: &str| mutex_name(Some(dir.into()));
        // The C# app's name, so the two never run at once over the same settings.
        assert_eq!(mutex_name(None), r"Local\Blackbird.SingleInstance");
        assert_eq!(name(""), mutex_name(None));
        assert_eq!(name(r"D:\Data"), name(r"d:\data"));
        assert!(name(r"D:\Data") != mutex_name(None) && name(r"D:\Data") != name(r"D:\Other"));
    }
}
