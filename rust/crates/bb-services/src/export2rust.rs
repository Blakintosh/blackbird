//! Export2Rust's file side (BB-OPS-08): read an EXPORT or BIN file, convert it with `bb_export2rust`, write the
//! result beside it. A batch converts several files at once, one per core.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use bb_export2rust::{Direction, Error};

/// How one file went: the file written, or why not; and how long it took.
pub struct Converted {
    pub input: PathBuf,
    pub result: Result<PathBuf, String>,
    pub duration: Duration,
}

/// Converts `input` beside itself (`gun.xmodel_export` → `gun.XMODEL_BIN`, and back), replacing a read-only output.
pub fn convert_file(input: &Path) -> Result<PathBuf, String> {
    let direction = Direction::of(input).map_err(describe)?;
    let output = direction.output_path(input).map_err(describe)?;
    let bytes = std::fs::read(input).map_err(|e| format!("Couldn't read the file: {e}"))?;
    let converted = direction.convert(&bytes).map_err(describe)?;
    if let Ok(meta) = std::fs::metadata(&output) {
        let mut permissions = meta.permissions();
        if permissions.readonly() {
            #[allow(clippy::permissions_set_readonly_false)] // Windows: clear the read-only attribute
            permissions.set_readonly(false);
            std::fs::set_permissions(&output, permissions).ok();
        }
    }
    std::fs::write(&output, converted).map_err(|e| format!("Couldn't write {}: {e}", output.display()))?;
    Ok(output)
}

/// Converts `inputs` in parallel, in their order in the answer.
pub fn convert_files(inputs: &[PathBuf]) -> Vec<Converted> {
    let workers = std::thread::available_parallelism().map_or(4, |n| n.get()).min(inputs.len()).max(1);
    let per = inputs.len().div_ceil(workers).max(1);
    std::thread::scope(|scope| {
        // Every worker starts before any is joined; iterating lazily would run them one after another.
        #[allow(clippy::needless_collect)]
        let handles: Vec<_> = inputs
            .chunks(per)
            .map(|chunk| {
                scope.spawn(move || {
                    chunk
                        .iter()
                        .map(|input| {
                            let started = Instant::now();
                            let result = convert_file(input);
                            Converted { input: input.clone(), result, duration: started.elapsed() }
                        })
                        .collect::<Vec<_>>()
                })
            })
            .collect();
        handles
            .into_iter()
            .zip(inputs.chunks(per))
            .flat_map(|(handle, chunk)| {
                handle.join().unwrap_or_else(|_| {
                    chunk
                        .iter()
                        .map(|input| Converted { input: input.clone(), result: Err("The converter stopped unexpectedly.".into()), duration: Duration::ZERO })
                        .collect()
                })
            })
            .collect()
    })
}

fn describe(error: Error) -> String {
    match error {
        Error::UnsupportedExtension(_) => "Not an XMODEL or XANIM EXPORT or BIN file.".into(),
        other => other.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bb_ops_08_converts_beside_the_input_and_back() {
        let dir = tempfile::tempdir().unwrap();
        let export = dir.path().join("box.xmodel_export");
        std::fs::write(&export, "MODEL\nVERSION 7\nNUMBONES 1\nBONE 0 -1 \"tag_origin\"\n").unwrap();
        let bin = convert_file(&export).unwrap();
        assert_eq!(bin, dir.path().join("box.XMODEL_BIN"));
        std::fs::remove_file(&export).unwrap();
        let back = convert_file(&bin).unwrap();
        assert!(std::fs::read_to_string(back).unwrap().contains("BONE 0 -1 \"tag_origin\""));
    }

    #[test]
    fn bb_ops_08_a_batch_answers_every_file_in_order() {
        let dir = tempfile::tempdir().unwrap();
        let good = dir.path().join("a.xanim_export");
        std::fs::write(&good, "ANIMATION\nVERSION 3\n").unwrap();
        let bad = dir.path().join("b.xanim_export");
        std::fs::write(&bad, "VERSION banana\n").unwrap();
        let other = dir.path().join("notes.txt");
        std::fs::write(&other, "hi").unwrap();
        let done = convert_files(&[good.clone(), bad.clone(), other.clone()]);
        assert_eq!(done.iter().map(|c| c.input.clone()).collect::<Vec<_>>(), vec![good, bad, other]);
        assert!(done[0].result.is_ok());
        assert!(done[1].result.as_ref().unwrap_err().starts_with("line 1:"));
        assert_eq!(done[2].result.as_ref().unwrap_err(), "Not an XMODEL or XANIM EXPORT or BIN file.");
    }
}
