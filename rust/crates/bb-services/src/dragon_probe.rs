//! Dragon's probe: short runs whose output is read whole, for Dragon's `-capabilities` and its usage text (BB-DRAG-05,
//! BB-BUILD-10). Ported from `DragonLinker.Run`/`Probe`/`SupportsAsync`. Blocking: call from a background task.

use std::collections::HashMap;
use std::path::Path;
use std::sync::mpsc;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime};

use bb_core::build::dragon::{self, OVERRIDE_VARIABLE};
use bb_core::build::run::DragonProbe;
use bb_core::build::text::Stamp;
use chrono::{DateTime, Datelike, Local, Timelike};

use crate::process::{self, Output, Spec};

/// How long a capture may run before its tree is killed and it counts as no output.
pub const CAPTURE_TIMEOUT: Duration = Duration::from_secs(5);

/// Runs `exe args` with `env` on top of Blackbird's, and returns its output, or "" when it couldn't start or ran
/// past `timeout`.
pub fn capture(exe: &str, args: &[&str], env: &[(String, String)], timeout: Duration) -> String {
    let spec = Spec {
        program: exe.into(),
        args: args.iter().map(|a| (*a).to_string()).collect(),
        cwd: None,
        env: env.iter().cloned().collect(),
    };
    let (tx, rx) = mpsc::channel();
    let Ok(running) = process::spawn(&spec, tx) else { return String::new() };
    let deadline = Instant::now() + timeout;
    let mut text = String::new();
    loop {
        match rx.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
            Ok(Output::Text(t)) => text.push_str(&t),
            Ok(Output::Exited { .. }) => return text,
            Ok(Output::Failed(_)) | Err(_) => {
                running.kill();
                return String::new();
            }
        }
    }
}

type Key = (String, u64, SystemTime);

fn exe_key(exe: &str) -> Option<Key> {
    let meta = std::fs::metadata(exe).ok()?;
    Some((exe.to_lowercase(), meta.len(), meta.modified().ok()?))
}

fn cache() -> &'static Mutex<HashMap<Key, DragonProbe>> {
    static CACHE: OnceLock<Mutex<HashMap<Key, DragonProbe>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

/// What the reducer's `ProbeDragon` asks for: capabilities, the exe's local write time, whether it's the
/// `BLACKBIRD_DRAGON` build and whether its usage lists `-progress`. Cached per exe build (size and write time).
pub fn probe_dragon(exe: &str, env: &[(String, String)]) -> DragonProbe {
    let override_var = std::env::var(OVERRIDE_VARIABLE).ok();
    let dev_build = dragon::is_override(override_var.as_deref(), exe);
    let key = exe_key(exe);
    if let Some(key) = &key
        && let Some(hit) = cache().lock().ok().and_then(|c| c.get(key).cloned())
    {
        return DragonProbe { dev_build, ..hit };
    }
    let info = dragon::parse_capabilities(&capture(exe, &["-capabilities"], env, CAPTURE_TIMEOUT));
    let usage = capture(exe, &[], env, CAPTURE_TIMEOUT);
    let written = std::fs::metadata(exe).and_then(|m| m.modified()).ok().map(local_stamp);
    let probe = DragonProbe { info, written, dev_build, supports_progress: dragon::supports_option(&usage, "-progress") };
    if let Some(key) = key
        && let Ok(mut c) = cache().lock()
    {
        c.insert(key, probe.clone());
    }
    probe
}

/// A time as the local clock reads it, to the minute.
pub fn local_stamp(time: SystemTime) -> Stamp {
    let t: DateTime<Local> = time.into();
    #[allow(clippy::cast_possible_truncation)]
    Stamp { year: t.year(), month: t.month() as u8, day: t.day() as u8, hour: t.hour() as u8, minute: t.minute() as u8 }
}

/// Whether `path` names an existing file.
pub fn exists(path: &str) -> bool {
    !path.is_empty() && Path::new(path).is_file()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn capture_reads_output_and_a_missing_exe_is_empty() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("caps.json");
        std::fs::write(&file, r#"Dragon {"version":"1.2","capabilities":["stock-carry",],}"#).unwrap();
        let text = capture("cmd", &["/c", "type", &file.to_string_lossy()], &[], CAPTURE_TIMEOUT);
        let info = dragon::parse_capabilities(&text).unwrap();
        assert_eq!(info.version.as_deref(), Some("1.2"));
        assert!(info.has_stock_carry());
        assert_eq!(capture(r"J:\nope\dragon.exe", &[], &[], CAPTURE_TIMEOUT), "");
    }

    #[test]
    fn capture_gives_up_after_the_timeout() {
        let started = Instant::now();
        assert_eq!(capture("cmd", &["/c", "ping -n 30 127.0.0.1 >nul"], &[], Duration::from_millis(300)), "");
        assert!(started.elapsed() < Duration::from_secs(5));
    }
}
