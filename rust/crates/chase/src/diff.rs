//! `chase diff <baseline> <actual> [--out dir]`: compares a run's screenshots with accepted ones, so screens are
//! checked by a tool and only frames that changed need a look.
//!
//! Frames pair up by relative path (`graphite/01-main.png`). A pixel differs when a channel moves by more than
//! `CHANNEL`; a frame changed when more than `NOISE` pixels differ (a caret blink is a few dozen). For each
//! changed frame, `--out` gets one image: baseline, actual, and the differences in red, side by side at half size.
//! Two consecutive frames of a run that are pixel-identical fail too: the step between them changed nothing on
//! screen, which is how a screenshot sweep silently stops testing what it names.

use std::path::{Path, PathBuf};

use anyhow::{Context, bail};
use image::imageops::{self, FilterType};
use image::{Rgba, RgbaImage};

const CHANNEL: u8 = 24;
const NOISE: usize = 80;

pub fn run(baseline: &Path, actual: &Path, out: Option<&Path>) -> anyhow::Result<String> {
    let frames = pngs(actual)?;
    if frames.is_empty() {
        bail!("no PNGs under {}", actual.display());
    }
    if let Some(out) = out {
        std::fs::create_dir_all(out).with_context(|| format!("creating {}", out.display()))?;
    }
    let mut lines = Vec::new();
    let (mut same, mut problems) = (0, 0);
    let mut previous: Option<(PathBuf, RgbaImage)> = None;
    for rel in &frames {
        let now = image::open(actual.join(rel)).with_context(|| format!("reading {}", rel.display()))?.to_rgba8();
        // A run's frames are numbered in order; two in a row that match mean the step between did nothing.
        if let Some((prev_rel, prev)) = &previous
            && prev_rel.parent() == rel.parent()
            && prev.as_raw() == now.as_raw()
        {
            problems += 1;
            lines.push(format!("SAME    {} is identical to {}: the steps between changed nothing", rel.display(), prev_rel.display()));
        }
        let base_path = baseline.join(rel);
        if !base_path.exists() {
            problems += 1;
            lines.push(format!("NEW     {} (no baseline; accept it if it's right)", rel.display()));
        } else {
            let base = image::open(&base_path).with_context(|| format!("reading {}", base_path.display()))?.to_rgba8();
            match compare(&base, &now) {
                Compared::Same(0) => same += 1,
                Compared::Same(noise) => {
                    same += 1;
                    lines.push(format!("ok      {} ({noise} px of noise)", rel.display()));
                }
                Compared::Size => {
                    problems += 1;
                    lines.push(format!(
                        "CHANGED {}: size {}×{} → {}×{}",
                        rel.display(),
                        base.width(),
                        base.height(),
                        now.width(),
                        now.height()
                    ));
                }
                Compared::Changed { pixels, bounds, mask } => {
                    problems += 1;
                    let [x, y, w, h] = bounds;
                    let mut line = format!("CHANGED {}: {pixels} px in ({x},{y} {w}×{h})", rel.display());
                    if let Some(out) = out {
                        let path = out.join(rel);
                        if let Some(parent) = path.parent() {
                            std::fs::create_dir_all(parent).ok();
                        }
                        triptych(&base, &now, &mask).save(&path).with_context(|| format!("writing {}", path.display()))?;
                        line.push_str(&format!(" → {}", path.display()));
                    }
                    lines.push(line);
                }
            }
        }
        previous = Some((rel.clone(), now));
    }
    for rel in pngs(baseline).unwrap_or_default() {
        if !actual.join(&rel).exists() && frames.iter().any(|f| f.parent() == rel.parent()) {
            problems += 1;
            lines.push(format!("MISSING {} (in the baseline, not in this run)", rel.display()));
        }
    }
    lines.push(format!("{} frames: {same} match, {problems} to look at", frames.len()));
    let report = lines.join("\n");
    if problems > 0 { bail!("{report}") } else { Ok(report) }
}

enum Compared {
    Same(usize),
    Size,
    Changed { pixels: usize, bounds: [u32; 4], mask: Vec<bool> },
}

fn compare(base: &RgbaImage, now: &RgbaImage) -> Compared {
    if base.dimensions() != now.dimensions() {
        return Compared::Size;
    }
    let (w, h) = base.dimensions();
    let mut mask = vec![false; (w * h) as usize];
    let (mut pixels, mut min_x, mut min_y, mut max_x, mut max_y) = (0usize, w, h, 0, 0);
    for (i, (a, b)) in base.pixels().zip(now.pixels()).enumerate() {
        if a.0.iter().zip(b.0.iter()).any(|(p, q)| p.abs_diff(*q) > CHANNEL) {
            mask[i] = true;
            pixels += 1;
            let (x, y) = (i as u32 % w, i as u32 / w);
            (min_x, min_y, max_x, max_y) = (min_x.min(x), min_y.min(y), max_x.max(x), max_y.max(y));
        }
    }
    if pixels <= NOISE {
        Compared::Same(pixels)
    } else {
        Compared::Changed { pixels, bounds: [min_x, min_y, max_x - min_x + 1, max_y - min_y + 1], mask }
    }
}

/// Baseline | actual | differences (actual faded, changed pixels red), each at half size.
fn triptych(base: &RgbaImage, now: &RgbaImage, mask: &[bool]) -> RgbaImage {
    let (w, h) = now.dimensions();
    let mut marked = now.clone();
    for (i, px) in marked.pixels_mut().enumerate() {
        *px = if mask[i] {
            Rgba([255, 0, 64, 255])
        } else {
            let [r, g, b, _] = px.0;
            let fade = |c: u8| (u16::from(c) / 4 + 140) as u8;
            Rgba([fade(r), fade(g), fade(b), 255])
        };
    }
    let (hw, hh) = (w / 2, h / 2);
    let mut sheet = RgbaImage::from_pixel(hw * 3 + 16, hh, Rgba([255, 255, 255, 255]));
    for (i, img) in [base, now, &marked].into_iter().enumerate() {
        let small = imageops::resize(img, hw, hh, FilterType::Triangle);
        imageops::replace(&mut sheet, &small, i64::from((hw + 8) * i as u32), 0);
    }
    sheet
}

/// Every PNG under `root`, as sorted relative paths.
fn pngs(root: &Path) -> anyhow::Result<Vec<PathBuf>> {
    let mut found = Vec::new();
    let mut dirs = vec![root.to_path_buf()];
    while let Some(dir) = dirs.pop() {
        let entries = match std::fs::read_dir(&dir) {
            Ok(entries) => entries,
            Err(_) if dir == root => return Ok(found),
            Err(error) => return Err(error).with_context(|| format!("listing {}", dir.display())),
        };
        for entry in entries {
            let path = entry?.path();
            if path.is_dir() {
                dirs.push(path);
            } else if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("png")) {
                found.push(path.strip_prefix(root).map(Path::to_path_buf).unwrap_or(path));
            }
        }
    }
    found.sort();
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn flat(w: u32, h: u32, v: u8) -> RgbaImage {
        RgbaImage::from_pixel(w, h, Rgba([v, v, v, 255]))
    }

    #[test]
    fn identical_and_noisy_frames_match() {
        let a = flat(40, 40, 30);
        let mut b = a.clone();
        assert!(matches!(compare(&a, &b), Compared::Same(0)));
        for x in 0..10 {
            b.put_pixel(x, 5, Rgba([200, 200, 200, 255]));
        }
        assert!(matches!(compare(&a, &b), Compared::Same(10)), "a caret's worth of pixels is noise");
        let mut c = a.clone();
        c.put_pixel(3, 3, Rgba([40, 40, 40, 255]));
        assert!(matches!(compare(&a, &c), Compared::Same(0)), "small channel shifts (antialiasing) don't count");
    }

    #[test]
    fn real_changes_report_where() {
        let a = flat(40, 40, 30);
        let mut b = a.clone();
        for y in 10..20 {
            for x in 5..25 {
                b.put_pixel(x, y, Rgba([220, 30, 30, 255]));
            }
        }
        assert!(
            matches!(compare(&a, &b), Compared::Changed { pixels: 200, bounds: [5, 10, 20, 10], .. }),
            "a 20×10 block is a change, reported where it is"
        );
        assert!(matches!(compare(&a, &flat(40, 41, 30)), Compared::Size));
    }
}
