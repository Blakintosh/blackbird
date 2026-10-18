# Blackbird performance: C# (Avalonia) 1.0.0 vs Rust (GPUI)

Measured on 16 Oct 2026 on the development machine (Windows 11, the real Black Ops III install with 11 projects),
with no other builds running. Both apps read the same copy of the data folder (`BLACKBIRD_DATA_DIR`) with
today's update check already recorded, so neither reached GitHub. Release builds: C# `modlauncher.exe`
1.0.0+6b23fef (`Blackbird/bin/Release/net10.0/win-x64`), Rust `target/release/modlauncher.exe` from
`feat/rust-phase0`.

## From outside the process (`xtask/bench/hotpaths.ps1`, UI Automation)

Median of 5 runs.

| Hot path | C# 1.0.0 | Rust | Change |
|---|---|---|---|
| Launch → window shown | 1,069 ms | 651 ms | 1.6× faster |
| Launch → project list populated | 1,582 ms | 733 ms | 2.2× faster |
| Working set, 3 s after the list | 170.6 MB | 83.5 MB | −51% |
| Private memory, same moment | 135.8 MB | 110.6 MB | −19% |
| CPU time to reach the project list | 3.7–4.75 s | 0.56–0.63 s | ~7× less |
| Idle CPU over 10 s, no UIA client | 359–641 ms | 234–266 ms | ~2× less |

The CPU rows come from a second set of runs (3 each) taken while another build was compiling, so their wall
times aren't reported; CPU time holds up under contention. Idle CPU is mostly GPUI's own frame loop: a bare
Titanium story window idles at 156 ms per 10 s, and the workbench renders zero times while idle (`chase set
stats renders`).

## Inside the process (`chase perf`, release build with the probe)

UI-thread time per frame: input dispatch plus a full draw. Budget: 16 ms (`budgets.toml` `frame`).

| Interaction | p50 | p95 | max | Over 16 ms |
|---|---|---|---|---|
| Scroll a 200,000-line saved log (14 MB) | 3.2 ms | 4.3 ms | 5.1 ms | 0 of 240 |
| Same log filtered to "ERROR" | 3.9 ms | 5.3 ms | 6.0 ms | 0 of 120 |
| Scroll the project tree | 2.7 ms | 3.7 ms | 4.3 ms | 0 of 120 |
| Switch project with ↑/↓ (selection, steps column, log kickoff) | 3.1 ms | 3.9 ms | 7.3 ms | 0 of 200 |
| Move through the command palette | 3.7 ms | 4.2 ms | 4.7 ms | 0 of 60 |

| Budget | Measured | Budget value |
|---|---|---|
| `switch_project`: selection to the saved log swapped in, including the 200,000-line log | p50 37 ms, max 42 ms (12 switches) | 50 ms |
| `log_append_slope`: per-batch append, last 10% vs first 10% of 1M lines | 0.88 (0.05 ms per 1,000 lines, filter active) | ≤ 1.2 |

## How to repeat

```
cargo build --release -p blackbird
powershell -File rust/xtask/bench/hotpaths.ps1 -Exe <modlauncher.exe> -Label new -Runs 5 -Project <a map> -DataDir <copy of the data folder>
cargo build --release -p blackbird -p chase --features blackbird/chase   # replaces the plain release exe in the shared target; rebuild it without the feature to ship
chase launch app; chase perf 'role:log' --steps 240 --delta 600; chase perf --keys "down up" --steps 200; chase set stats switch
cargo test -p bb-core --release -- --ignored log_append_slope --nocapture
```

The C# app is single-instance: close any running Blackbird before measuring it. The bench script never stops a
process it didn't start.

## Re-run after the last refactor (commit 3c8bff7), quiet machine

External, median of 5 each, run back to back:

| Hot path | C# 1.0.0 | Rust | Change |
|---|---|---|---|
| Launch → window shown | 1,045 ms | 641 ms | 1.6× faster |
| Launch → project list | 1,531 ms | 730 ms | 2.1× faster |
| CPU time to the project list | 1,922 ms | 469 ms | 4.1× less |
| Working set | 170.9 MB | 99.7 MB | −42% |
| Private memory | 135.8 MB | 124.9 MB | −8% |
| Idle CPU over 10 s | 484 ms | 250 ms | 1.9× less |

Rust's memory rose about 17 MB from the first run, as the title-bar tools, update chips, components, Publish and
Analysis merged in; Mica isn't the cause (the same with `BLACKBIRD_MICA=0`).

In-app frames (release build with the probe, 200,000-line log): log scroll p50 3.5 ms / p95 4.9 / max 6.3; filtered
log 3.7 / 4.8 / 5.8; tree 2.6 / 3.4 / 4.1; project switch 2.9 / 3.4 / 7.4; palette 4.0 / 4.9 / 5.6. None over 16 ms.
`switch_project`: p50 34 ms, max 39 ms over 12 switches (budget 50).

Idle renders: none in 10 s with the window focused. With a text field focused the caret blink redraws twice a second
(19 in 10 s), as any GPUI text field does.

## Stability soak

Release build, fake install, 15 cycles of: a build to completion (gdtdb, Dragon with progress), a build cancelled
mid-run, Run then Close game, a two-project batch build, and project switches by keyboard (45 builds, 15 cancels,
15 launches). Private memory 102.8 MB after 5 cycles, 104.1 after 10, 104.2 after 15; handles 656–663; threads 67–71;
no game process left behind; the app answered throughout.

### Soak with outcome checks (`xtask/render/soak.sh`)

10 cycles on the final release build, 112 checks, 0 failures. Each cycle checks that a build saves "succeeded" and its
log ends "Build completed successfully.", a cancelled build saves "cancelled" and leaves no dragon or gdtdb process, Run
starts exactly one game and Close ends it, and a two-project batch updates both projects' results. At the end the
settings file still parses and the app answers. Memory 139.1 MB private at start (before the first trim), 103.6 MB
after 10 cycles; handles 656 → 659; threads 71 → 67.
