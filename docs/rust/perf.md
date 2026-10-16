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
CARGO_TARGET_DIR=target/perf cargo build --release -p blackbird -p chase --features blackbird/chase
chase launch app; chase perf 'role:log' --steps 240 --delta 600; chase perf --keys "down up" --steps 200; chase set stats switch
cargo test -p bb-core --release -- --ignored log_append_slope --nocapture
```

The C# app is single-instance: close any running Blackbird before measuring it. The bench script never stops a
process it didn't start.
