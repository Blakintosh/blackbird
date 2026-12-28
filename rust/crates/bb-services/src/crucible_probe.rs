//! Crucible as it is on disk (BB-CRU-01/02): where it is, what `--hx-capabilities` says and what its install manifest
//! records. Blocking: call from a background task.

use std::path::Path;
use std::sync::OnceLock;

use bb_core::build::crucible::{self, Compiler, CrucibleInfo, OVERRIDE_VARIABLE};
use bb_updates::components::scan::CrucibleFacts;

use crate::dragon_probe::{CAPTURE_TIMEOUT, ProbeCache, capture, local_stamp};

fn override_var() -> Option<String> {
    std::env::var(OVERRIDE_VARIABLE).ok()
}

/// The Crucible that would compile, when there is one.
pub fn locate(tools: &str) -> Option<String> {
    crucible::candidates(override_var().as_deref(), tools).into_iter().find(|path| Path::new(path).is_file())
}

/// Why Compile with Crucible can't be on, or None when it can.
pub fn missing(tools: &str) -> Option<String> {
    locate(tools).is_none().then(|| crucible::missing_reason(override_var().as_deref(), tools))
}

/// The exe's capabilities and manifest. Runs it once per build of it.
pub fn probe(exe: &str) -> Option<CrucibleInfo> {
    static CACHE: OnceLock<ProbeCache<Option<CrucibleInfo>>> = OnceLock::new();
    CACHE.get_or_init(ProbeCache::default).get(exe, || {
        let said = capture(exe, &[crucible::CAPABILITIES_FLAG], &[], CAPTURE_TIMEOUT)?;
        let manifest = std::fs::read_to_string(crucible::manifest_path(exe)).ok();
        Some(crucible::parse_info(&said, manifest.as_deref()))
    })
}

/// What Tools > Components says about it.
pub fn component(tools: &str, chosen: bool) -> Option<CrucibleFacts> {
    let exe = locate(tools)?;
    let dev_build = crucible::is_override(override_var().as_deref(), &exe);
    Some(CrucibleFacts { version: probe(&exe).and_then(|i| i.version), dev_build, chosen })
}

/// The compiler for a map's compile step.
pub fn compiler(tools: &str, use_crucible: bool) -> Compiler {
    if !use_crucible {
        return Compiler::default();
    }
    let over = override_var();
    let Some(exe) = locate(tools) else {
        return Compiler::Stock { missing: Some(crucible::missing_reason(over.as_deref(), tools)) };
    };
    let info = probe(&exe);
    let written = std::fs::metadata(&exe).and_then(|m| m.modified()).ok().map(local_stamp);
    let header = crucible::header(&exe, info.as_ref(), crucible::is_override(over.as_deref(), &exe), written);
    Compiler::Crucible { header, progress: info.is_some_and(|i| i.progress), exe }
}
