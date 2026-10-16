# Blackbird on Rust + GPUI: the plan

Blackbird moves from Avalonia/.NET to Rust with a GPUI interface. It is the pilot: everything built here has to carry
over unchanged to Apex, which follows. This document lists the deliverables, phases, validation and performance
gates, and the workspace layout. The companion documents go deeper:

| Doc | Covers |
|---|---|
| [architecture.md](architecture.md) | Runtime architecture: entities, reducers and effects, concurrency, flows as state machines, fault tolerance |
| titanium-kit `docs/titanium.md` | Design system: identity, tokens, component model and catalogue (moved to [titanium-kit](https://github.com/Blakintosh/titanium-kit), shared with Apex) |
| titanium-kit `docs/chase.md` | Agent harness for developing and testing: probe, CLI, scenarios, runner (moved to titanium-kit); Blackbird keeps `rust/chase.toml` and `rust/scenarios/` |
| [rules.md](rules.md) | Static rules and lints: types, clippy, cargo-deny, `xtask lint`, tests as rules |
| [parity.md](parity.md) | The parity checklist with IDs. The port is done when every row is green. |
| [config/](config/) | Drop-in `clippy.toml`, `deny.toml`, workspace lints, `budgets.toml`, token sample |

Names used throughout:
- **Titanium** is the design system. The SR-71 Blackbird was built from titanium.
- **Chase** is the harness. A chase plane flies alongside a test aircraft and reports what it sees; it doesn't fly
  the aircraft.

## Principles

1. **Parity is the floor.** Every behaviour in [parity.md](parity.md) ships, with tests. Business rules that live in
   code today (build arguments, stale-result handling, Recycle Bin semantics) are ported with golden tests, not
   reinvented.
2. **Behaviour lives in the core; the UI is thin.** Anything with a rule in it is a pure Rust function or a service
   behind a trait, tested without a window. Views only compose Titanium components and dispatch commands. That keeps
   UI tests small, and small UI tests are how we avoid ending up with a second Shots.
3. **Illegal UI is a compile error.** App code can't reach raw styling: Titanium's component types don't expose
   GPUI's `Styled` methods. Lints catch what the type system can't (see [rules.md](rules.md)).
4. **Shared by construction.** Titanium, Chase, the BO3 install crate, the Windows helpers and the updater have no
   Blackbird knowledge from day one, so Apex can use them without forking.
5. **Measure, don't assert.** The budgets in `blackbird-craft` and Apex's `PerfBudgets.cs` become `budgets.toml` and
   are checked by `chase perf` against real runs.

## Workspace

The Rust workspace sits in `rust/` beside the C# solution until cutover, then moves to the repository root.

```
rust/
  Cargo.toml              workspace, [workspace.lints], pinned gpui-kit + gpui-pre
  rust-toolchain.toml     1.95.0 (GPUI needs it)
  clippy.toml             strictest tier (app crates); crates loosen only in their own clippy.toml
  deny.toml               licences, bans, layering via `wrappers`
  budgets.toml            performance budgets (shared format with Apex)
  crates/
    titanium/             SHARED  tokens, themes, primitives, components. The only crate that touches gpui-kit.
    titanium-story/       SHARED  gallery binary: every component in every state, plus app-registered screens
    chase/                SHARED  in-app probe (feature "chase") + `chase` CLI
    bo3/                  SHARED  install detection, Steam library/VDF/ACF parsing, language map, zone/project discovery
    winx/                 SHARED  Windows: Recycle Bin, icon extraction, single instance, job objects, DLL dirs,
                                  registry, process memory patching
    updater/              SHARED  GitHub release check, digest verification, .new/.old swap (Apex uses it today)
    bb-core/              pure    domain types, name rules, build plan, dvars, log codes, presets, preflight rules,
                                  settings model + migrations. No IO, no gpui, no async runtime.
    bb-services/          effects build runner, gdtdb gate, link stamps, fs ops (template/rename/duplicate),
                                  game launch + tracking, Workshop (behind a Steam trait), settings store
    blackbird/            app     GPUI app: state entities, screens, dialogs, command catalogue, composition root.
                                  Produces modlauncher.exe.
  xtask/                  lint, docs, shots, perf, fixtures
  fixtures/               generated fake installs (git-ignored) + small checked-in seeds
  golden/                 parity goldens recorded from the C# app (see Validation)
```

### Layering (enforced by `deny.toml` wrappers and `xtask lint`)

```
blackbird ──► titanium ──► gpui-kit, gpui-pre
    │    └──► chase (feature "chase", debug builds only)
    ├──► bb-services ──► bb-core
    │         ├──► bo3, winx, updater
    └──► bb-core
```

- `bb-core` depends on nothing with IO. Its clippy tier bans `std::fs`, `std::process`, `std::net` and `std::thread`.
- Only `titanium` and `chase` may depend on `gpui-kit`. Only `titanium`, `chase` and `blackbird` may depend on
  `gpui-pre`.
- `blackbird` reaches GPUI through `titanium::prelude`, which re-exports the app-facing types (`App`, `Context`,
  `Window`, `Entity`, `Task`, `Render`, `IntoElement`, actions) and none of the styling surface.

## Architecture: the smells we leave behind

| C# smell (evidence) | Rust shape |
|---|---|
| 5,017-line god view model `MainWindowViewModel.cs` doing scanning, IO, the build command builder, game tracking, watchers and icons | State split into entities by lifetime: `Install`, `ProjectList`, `ActiveProject`, `BuildSession`, `GameSession`, `Workshop`, `Settings`. Each owns its tasks. Views observe entities; they never own IO. |
| 2,924-line code-behind running the publish workflow, palette dispatch and dialog wiring | Publish workflow is `bb-services::workshop::Publish`, a state machine with typed stages. Dialogs are views over it. |
| Palette keys duplicated across two string `switch` blocks; commands injected into the VM from `OnOpened` | One `Command` enum plus a `CommandSpec` catalogue (label, detail, keywords, shortcut, **home**, `can_run`). Menu, palette and shortcuts all read it. "One entry point per action" becomes a test. |
| Six hand-rolled stale-result counters (`_projectRefreshVersion`, `_logLoadVersion`, …) | One primitive: a slot holding the latest `Task`. Replacing it drops, and therefore cancels, the stale one. No generation integers in app code. |
| Static service locator `App.Services`, statics in `BbLinker`, `AppPaths`, `IconExtractorService` | Composition root builds a `Services` struct of `Arc<dyn Trait>` once and hands it to entities. No globals besides the GPUI `App`. |
| Constructor IO: `FileSystemService` saves settings during DI resolution | Constructors are pure. Startup is an explicit async sequence with a budgeted first frame. |
| IO on the UI thread (`RunMaps.Exists`, the run-map picker load, sync settings serialisation) | Lint: no `std::fs`/`std::process` in `blackbird`. All IO goes through `bb-services` async APIs run on the background executor. |
| Stringly and int-coded state: `"publish prep succeeded"`, build mode 0/1/2, filter index magic 8, check `Kind` strings | Enums with serde renames. Settings v1 → v2 migration maps the old strings once. |
| Mutable settings bag that dialogs edit in place | Settings are an immutable snapshot. Edits go through `settings.update(|s| …)`, which validates, publishes a new snapshot and schedules the atomic write. |
| Polling: `Thread.Sleep(1000)` for the game process, a `Task.Delay(50)` Steam callback pump, spawning bb-linker to read its usage text | Process wait via a job object plus a wait handle. Steam callbacks run on one owned pump task. bb-linker capability is cached against the exe's stamp. |
| Duplication: two Steam registry lookups, two `MakeSafeFileName`s, near-identical `RunBuildAsync`/`RunPublishReadyBuildAsync`, two text-extension lists | One function each, in `bo3`/`bb-core`. The build runner takes a `BuildPlan`; publish prep is just a different plan. |

## Phases and deliverables

Each phase has an exit gate. Nothing starts until the gate before it is met.

### Phase 0: Foundations (about 2 weeks)

| # | Deliverable | Done when |
|---|---|---|
| 0.1 | Workspace, toolchain pin, CI (`cargo xtask ci`) | Clean build. `xtask ci` runs fmt, clippy, deny, lint and tests in under 3 minutes warm. |
| 0.2 | Titanium tokens, the four themes, primitives | Token JSON generates typed Rust. The contrast test passes for every foreground/background pair in all four themes. |
| 0.3 | First 12 components: Button, IconButton, SplitButton, Segmented, TextField, SearchField, Checkbox, Select, Menu, Tooltip, Badge, Dialog | Each has a story matrix, a snapshot baseline and an AccessKit name test. |
| 0.4 | `titanium-story` gallery | Every story opens by name (`chase open story:button`). Theme hot-reloads. |
| 0.5 | Chase probe and CLI: `launch`, `tree`, `shot`, `act`, `wait`, `state`, `perf`, `log` | An agent, from a cold session, opens a story, clicks a button by its label and confirms the state change in under 5 tool calls. |
| 0.6 | `xtask lint` with the rules in [rules.md](rules.md), plus the `deny.toml` layering | Every rule has a failing fixture under `xtask/tests/` proving it fires. |
| 0.7 | Spikes for Apex, run now so they can't surprise us later: a 125k-row DataTable, and the D3D11 texture in a GPUI window | Table scroll p95 ≤ 16 ms. Viewport draws a shared texture. If either fails, stop and re-plan. |
| 0.8 | Parity oracle (C#) and the first goldens | `Blackbird.Oracle` dumps JSON for the fixture installs (see Validation). |

### Phase 1: Core port, no UI (about 2–3 weeks)

| # | Deliverable | Done when |
|---|---|---|
| 1.1 | `bo3`: install detection, VDF/ACF, language map, project discovery | Goldens match for every fixture install, including broken ones. |
| 1.2 | `bb-core`: name rules, token replacer, build plan (all modes, presets, languages, bb-linker fallback), dvars, log codes, preflight rules, settings model plus v1 migration | Goldens match. Property tests on name rules and the token replacer. |
| 1.3 | `bb-services`: atomic settings store, build runner (job objects, pipe drain, progress pipe), gdtdb gate, link stamps, template/rename/duplicate, game launch/tracking, Steam trait plus the steamworks-rs implementation | Integration tests against fake processes and fixture installs. |
| 1.4 | `winx`: Recycle Bin, icons, single instance, DLL directories, Umbra patch | Unit tests where possible. The Umbra patch is verified manually against a real linker and logged in parity.md. |
| 1.5 | Headless CLI `bbctl` (dev only): `scan`, `plan`, `build`, `launch` | A real map builds end to end from the CLI on a real install, with output identical to the C# app's. |

### Phase 2: Shell and the main loop (about 2–3 weeks)

The main window in the familiar layout, as titanium-kit's `docs/titanium.md` and the mockups show it: title bar, toolbar,
project tree, steps column with Run and the Build split, log view, status bar, empty states, First Run, command
palette. **Gate:** you dogfood the Rust build for
a week of real map work, and every budget in `budgets.toml` passes `chase perf` on a real install.

### Phase 3: Dialogs and secondary flows (about 2 weeks)

New map or mod, Rename, Duplicate, Project info, Launch config (with the dvar grid), Setup Doctor, Project analysis,
Export2Rust, Updates, messages and confirmations. **Gate:** every dialog's parity rows are green, and every dialog has
stories for its empty, busy, error and success states.

### Phase 4: Publish (about 2 weeks)

Preflight, profiles ("Workshop versions"), the BBCode editor with preview, upload with progress, the pull and sync
diff, and recovery from corrupt JSON. **Gate:** a real Workshop update published to a private test item. Its
before/after metadata matches what the C# app produced.

### Phase 5: Cutover (about 1 week)

- Parity sheet 100% green.
- One release-candidate week with both apps installed side by side.
- Packaging through `gscode-installer`, keeping `modlauncher.exe` and `bin\steam\steam_api64.dll`.
- Settings migrated from the C# `settings.json` on first run.
- Then: delete the C# projects, `Blackbird.Shots`, the oracle and the Avalonia skill, and move `rust/` to the repo root.

### Phase 6: Extract for Apex

Move `titanium`, `titanium-story`, `chase`, `bo3`, `winx` and `updater` into a shared repository, and consume them by
pinned git revision. Apex's own phase 0 then starts from a working design system and harness. Its new work is
DataTable editing, PropertyGrid, Tree, DocTabs, Splitters, ScrubNumber, RefField, ColorPanel, Viewport and Timeline,
all already specced in titanium.md.

## Validation

1. **Golden parity.** A throwaway C# console, `Blackbird.Oracle`, references `Blackbird.dll` and dumps canonical JSON
   for these inputs over the fixture installs:
   - discovery results
   - build command lists for every mode × preset × language × linker combination
   - name-rule verdicts
   - token-replacement outputs
   - dvar argument lines
   - log-code parses
   - preflight results
   - settings migration

   Rust tests compare against the checked-in goldens in `rust/golden/`. A mismatch is either a Rust bug or a C# bug.
   If it's a C# bug, fix the golden on purpose with a note in parity.md. The oracle is deleted at cutover.
2. **Parity IDs.** Each row in parity.md has an ID (`BB-BUILD-07`). Tests carry the ID in their name
   (`bb_build_07_bbl_fallback_inserts_stock`). `xtask lint` fails if a row marked done has no test naming it.
3. **Stories.** Every screen state in parity.md has a story with fixture data and a snapshot baseline.
4. **Real-install smoke.** `chase smoke` runs on your machine before each release: launch, scan, build a small map,
   run it, close the game. It is a short scripted run of real commands, not a suite.
5. **Dogfood gates.** Phases 2 and 5 end with a week of you using it for real work.

## Performance

| Budget (from `budgets.toml`) | Value | How it's measured |
|---|---|---|
| Input → visible response | ≤ 16 ms (p95 ≤ 32 ms) | Probe frame timings during `chase perf` scenarios |
| Launch → project list visible | ≤ 500 ms | Process start → first frame where the project list is non-empty, from the probe timeline |
| Switch project → log and state visible | ≤ 50 ms | Command dispatch → first frame showing the new log |
| Log append | Constant per line | Append 1 M lines in batches. Per-batch time doesn't grow (slope test). |
| UI thread hold by non-input work | ≤ 50 ms | Probe watchdog flags any frame gap over 50 ms with the span that caused it |
| Spinner | Only after 150 ms | Built into `DelayedSpinner`. Not optional. |

The designs that make these budgets reachable:
- **Log store:** an append-only byte buffer plus a line-offset index. Colour runs and the error/warn flags are parsed
  once per line on append. Filters are index lists. Find runs `memchr` on the background executor. The view is a
  `uniform_list` over the active index.
- **Startup:**
  - Paint the cached project list from settings first.
  - Then run the rescan, the size walk, Steam and the update check, in that order, as owned background tasks.
  - Don't initialise Steam until the first Workshop action needs it.
- **Virtualise everything:** every collection over 100 items is a `VirtualList` or `DataTable`. Titanium's
  `List::fixed` debug-asserts its length is ≤ 100.
- **Render discipline:** no IO, locks or allocation-heavy formatting in `render` (linted). Derived view data is cached
  on the entity and invalidated by events, not recomputed every frame.
- **Instrumentation:** `tracing` spans on every command and background task, recorded by the probe and summarised by
  `chase perf`. A Chrome trace file is written on request for deeper looks.

## Risks

| Risk | Mitigation |
|---|---|
| GPUI/GPUI Kit churn | Pin both in the workspace. Upgrade in one dedicated PR per bump, with the story snapshots as the safety net. App code never touches gpui-kit, so breaks stop at Titanium. |
| Model familiarity with GPUI | The `titanium` skill and generated component docs give agents the real API. Agents compose Titanium, which is small and ours, rather than GPUI. |
| Steam upload API gaps in `steamworks` | Check `AddItemPreviewFile`/`UpdateItemPreviewFile`/`RemoveItemPreview` in phase 0. Fall back to `steamworks-sys` calls behind the same trait. |
| AccessKit coverage of gpui-kit components | Titanium sets role and name on every component itself. A story test asserts it. |
| Port scope creep | Parity is the floor and the ceiling until cutover. New ideas go to a list in parity.md for afterwards. |
