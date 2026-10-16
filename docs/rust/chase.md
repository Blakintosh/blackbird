# Chase: the agent harness

A chase plane flies beside a test aircraft and reports what it sees, but it doesn't fly the aircraft. Chase works the
same way for Blackbird and Apex. It lets an agent (or you) see and drive the running app, render any screen in any
state, and measure frames, while adding nothing to the release build and as little code to the repo as possible.

## Why not another Shots

`Blackbird.Shots` and `Apex.Shots` grew into a second product: about 30k LOC of scenario code, slow full runs, and
screenshots nobody reads. Chase avoids that by design:

| Shots | Chase |
|---|---|
| Hand-written scenario per feature, mirroring the UI in code | No scenarios. Behaviour is tested in the core (T1) and in short view tests (T2). Chase is an interactive tool plus three generic jobs: shots, perf and smoke. |
| Finds controls by walking the visual tree with app-specific helpers | Generic semantic selectors (`#id`, `role:button "Build"`, `text:"…"`) over a registry every Titanium component fills in |
| Full suite run to see one state | `chase launch story:<name>` renders exactly one screen in one state in about a second |
| Every check takes a screenshot | Screenshots are on demand. The baseline set is limited to stories (see T3). |
| Grows with every feature | Size budget enforced by lint: probe ≤ 1,200 LOC, CLI ≤ 800 LOC. App-specific code is limited to fixtures and story registrations. |

## Pieces

```
crates/chase/
  src/probe/      in-app server, compiled only with feature "chase" (debug builds)
  src/cli/        the `chase` binary; also `chase mcp` (stdio MCP over the same verbs)
  src/select.rs   selector parsing and matching
  src/perf.rs     frame timeline, spans, budget checks against budgets.toml
crates/titanium/  each component calls `chase::register(…)` when the feature is on (zero cost otherwise)
crates/titanium-story/  the component gallery
blackbird --story <name>  app screens rendered with fixture services (debug builds)
xtask fixture     generates fake BO3 installs from fixtures/*.toml seeds
```

### The semantic registry

The registry is GPUI Kit's observation layer (`gpui_base::test_support`), confirmed in Phase 0. Any identified
element that calls `.test_support()` is recorded on every paint with its role, accessible label, value, states and
bounds. Without the `test-support` feature the call compiles to nothing. Every Titanium component calls it, and so do
many GPUI Kit components (DataTable, Select, menus, dialogs). Each node looks like this:

```
{ id, kind: "Button", role, label, value, state: [focused, disabled("No project selected"), busy], bounds, parent }
```

This is the agent's DOM. It comes from Titanium, not from GPUI internals, so it survives GPUI upgrades and carries
richer meaning than AccessKit: the component kind, its variant, and the reason it's disabled. AccessKit/UIA is
checked separately in T2 tests so screen readers and outside automation stay correct.

### Verbs

All verbs work against the most recent session unless you pass `--session`. Output is compact text sized for agent
context.

| Verb | Does | Example output |
|---|---|---|
| `chase launch <target>` | Starts `app` or `story:<name>` with `--fixture`, `--theme`, `--scale` and `--size` options; waits for the first frame | `session 4120 · story:build-log/errors · graphite · 1150×640 · first frame 212 ms` |
| `chase tree [--root sel] [--depth n]` | Prints the semantic tree, capped at 120 lines with a "narrow with --root" hint | `Button#build "Build" [primary] (1532,62 168×36)` |
| `chase shot [sel] [--out name]` | PNG of the window or one element; prints its path | `target/chase/shots/build-split.png (168×36)` |
| `chase act <action> <sel> [args]` | `click`, `dblclick`, `right`, `hover`, `key ctrl+b`, `type "zm_"`, `scroll down 5`, `drag <sel> <sel>`. Input goes through GPUI's in-process event dispatch, never OS-level SendKeys. | `clicked Button#build → BuildSession: running` |
| | Built so far as top-level verbs: `click`, `right`, `hover <sel>`, `drag <sel\|x,y> <dx> <dy>` (press, then a frame per step, release), `key`, `type`, `scroll`, `pointer` (what's under the mouse), `query <sel>` (matching nodes as JSON), `run <scenario>…`, `quit`. | `pointer (232,86) over TextInput … "Filter projects"` |
| `chase cmd <Command>` | Runs a command from the catalogue directly | `ran Build (Ctrl+B)` |
| `chase state [entity]` | JSON snapshot of app entities that implement `Inspect` | `{"build":{"status":"running","steps":["compile","link"]}}` |
| `chase wait <cond> [--timeout]` | `idle`, `el:<sel>`, `gone:<sel>`, `text:"…"`, `state:<path>=<v>` | `waited 1.84 s for text:"Build completed"` |
| `chase perf start` / `stop` / `report` | Records the frame timeline and spans. `report` compares against `budgets.toml`. | `p50 4.1 ms · p95 9.8 ms · worst 31 ms (LogView::render, 1.2 k lines) · 0 budget breaches` |
| `chase log [--since]` | Tail of `tracing` output | |
| `chase set theme\|scale\|size …` | Switches live, without relaunching | |
| `chase smoke` | Real-install run: launch, scan, build a small map, run it, close the game | Pass/fail per step |
| `chase mcp` | Exposes the same verbs as MCP tools for clients that prefer MCP | |

Ambiguous selectors return the candidates instead of failing, so the agent can narrow its query without a second
round trip.

## As built: scenarios and `xtask/check.sh`

A check made once is kept as a **scenario** in `rust/scenarios/*.chase`, one step per line:

```
# Opening a menu, then pointing at its neighbour, opens the neighbour.
click role:button "File"
expect "New map or mod…"
hover role:button "Edit"
expect "Copy log"
expect no "New map or mod…"
mark role:log
drag 0 60 #split-reach-above
expect role:log | moved 0 60
expect #log/scrollbar | not value = fits
```

- **Actions:** `click`, `right`, `hover`, `key`, `type`, `scroll <px> [sel]`, `drag <dx> <dy> <sel|x,y>`,
  `set <key> <value>`, `wait [ms]`, `mark <sel>`, `timeout <ms>`.
- **Checks:** `expect <sel>`, `expect no <sel>`, and `expect <sel> | <clause>`. A clause is a state (`focused`,
  `selected`, `checked`, `expanded`, `disabled`), `value ~ text` (contains), `value ^= text` (starts with),
  `value = text`, or `moved <dx> <dy>` since its `mark`. `not` before a clause inverts it.
- **Checks retry** until they hold or the timeout (3 s by default) runs out, so scenarios never sleep.
- **`expect named <sel>`** passes when every visible match has an accessible name: `expect named role:button`.
- **Script scenarios** (`scenarios/*.sh`) cover what a scenario can't: restarting the app, or the real window
  (`xtask/winrect.ps1` reads and moves it through Win32). `check.sh` runs them with `$C`, `$DATA` and `$APP_EXE`
  set, and they launch and quit the app themselves; `window.sh` is the example.
- **Selectors:** `#id` matches the last path segment, and `#log/scrollbar` matches the last two.

`rust/xtask/check.sh [scenario…]` builds the app with the probe and runs each scenario in a fresh app on a fresh copy
of the fake install's data. The copy is made by `xtask/fake-bo3/make.ps1 -Data`. A failure names the line, what was
wanted and what was there:

```
FAIL scenarios/menus.chase:9: expect "Copy log"
    nothing visible matches "Copy log"
```

It only ever stops its own `target\debug` app, never a release preview or the installed Blackbird.

Titanium exposes what scenarios need, as real accessibility:
- every scrolling list's track is a `ScrollBar` whose value is `fits` or `120 of 840 px`;
- the split's seam is a `Splitter` valued at the top pane's height;
- the status bar is a `Status` valued at its message;
- dialogs are named by their title.

### The fast loop: `xtask/hot.sh`

`rust/xtask/hot.sh scenarios/to/file-menu.chase` rebuilds, restarts the app on fresh fake data, replays the scenario
to the screen being worked on and screenshots it to `target/chase/hot/now.png`. The app stays open afterwards for
`chase` to poke at. After a one-line edit that takes about 4 s: 3 s to build, 0.5 to start, 0.4 to replay.
`--watch` repeats it on every save under `crates/*/src`, and `--theme` picks a theme.

- **Theme colours reload live.** `hot.sh` starts the app with `TITANIUM_THEMES` pointing at
  `crates/titanium/tokens/themes.json`. Saving that file repaints the open window in under a second, with no rebuild.
  A file that doesn't parse keeps the last good colours and says why.
- **Rust code isn't hot-patched.** It's a hot restart; the scenario puts you back where you were.
- **`scenarios/to/`** holds the short "get me to this screen" scenarios.
- **Finding GPUI Kit APIs.** `cargo xtask kit-index` writes a grep-able index of the locked versions' public API to
  `target/kit-index/`: `rg -i escape rust/target/kit-index/`. `docs/rust/kit-notes.md` has the behaviour the index
  can't show.

### Screens: `xtask/golden.sh`

`scenarios/golden/screens.chase` walks through the main screens and every dialog with a `shot <name>` after each,
20 frames. `rust/xtask/golden.sh` runs it in Graphite, Slate, Midnight and Light (about a minute) and runs
`chase diff` against the accepted frames:

```
CHANGED graphite-main-map.png: 1530 px in (12,1073 214×14) → target/chase/golden-diff\graphite-main-map.png
SAME    graphite-run-target-menu.png is identical to graphite-batch.png: the steps between changed nothing
80 frames: 0 match, 80 to look at
```

- **What counts as a change.** A pixel differs when a channel moves by more than 24, and a frame changed when more
  than 80 pixels differ (a caret blink is about 30).
- **Diff images.** Each changed frame gets one image in `target/chase/golden-diff/`: baseline, actual, and the
  changed pixels in red. Only those need a look.
- **No-op steps fail.** Two consecutive identical frames mean the steps between did nothing, as when the old sweep's
  "update chip" frame silently matched the one before it.
- **Accepting.** `golden.sh --accept` makes a run the accepted frames, and `--compare` re-checks the last run.
- **Baselines are local.** They live in `rust/.golden/` (git-ignored), because fonts, scaling and ClearType make
  frames machine-specific.
- **Proven.** Two independent runs matched on all 80 frames. A deliberate 2 px padding change was caught in every
  frame, at the status bar.
- **Deterministic runs.** `BLACKBIRD_STABLE_PIPE=<tag>` gives the Dragon progress pipe (shown in the log) the same
  name every run. The pointer rests on the status bar before shots, so no hover or tooltip timing leaks in. States
  that move on their own (a build in progress) are checked by scenarios, not frames.

Rules learned building it:
- **Probes find each other beside the exe.** The probe and the CLI meet in `chase-sessions` next to their exe
  (`target/debug`, `target/perf/release`), so builds, worktrees and agents never pick up each other's session.
  `CHASE_SESSIONS` overrides the location.
- **Synthetic input must look like real input.** A drag draws a frame between steps. GPUI Kit's resize handles read
  their drag state when they paint, so a drag squeezed into one frame was dropped every other time.
- **Prove a scenario can fail.** Break the behaviour on purpose and watch the scenario fail at the right line
  before trusting a pass.

## Test tiers

| Tier | What | Where | When | Typical time |
|---|---|---|---|---|
| T0 static | fmt, clippy (tiered), cargo-deny, `xtask lint` | whole workspace | every change | under 20 s warm |
| T1 core | Unit, property and golden tests for `bb-core`, `bo3`, `bb-services` and `winx` | the crates themselves | every change | seconds |
| T2 view | `#[gpui_kit::test]` headless: click, press and input on a screen, then assert entity state, focus, the dispatched command and the AccessKit role/name | `crates/blackbird/tests/<screen>.rs` | every change touching UI | seconds |
| T3 shots | Each story rendered offscreen in Graphite, Slate, Midnight and Light (plus 1.5× for screens) and compared to baselines with a perceptual tolerance | `xtask shots` | UI changes, and CI | under 1 min |
| T4 perf | `chase perf` over short transcripts (`perf/*.chase`, one CLI command per line) on fixtures, checked against `budgets.toml` | `xtask perf` | hot-path changes, nightly, before release | 1–3 min |
| T5 smoke | `chase smoke` on the real install | your machine | before each release | about 2 min |

Rules that keep the tiers light:
- **Behaviour goes in T1.** If a T2 test needs more than about 15 lines of setup, the logic is in the wrong layer: move
  it into `bb-core` and test it there.
- **T2 asserts state, not pixels.** T3 asserts pixels, and only for stories.
- **Baselines belong to stories.** Delete a story and its baselines go too. `xtask shots --prune` removes orphans.
  The target is about 300 images across both apps. If the count grows past that, merge stories, don't add tiers.
- **No sleeps.** Every wait is a `chase wait` condition or a T2 `run_until_parked()`.
- **Transcripts are CLI lines, not a scripting language.** They read exactly like what an agent typed.

## Stories and fixtures

- **Component stories** live beside each component (`pub fn stories() -> Stories`) and cover kinds × sizes × states.
  `titanium-story` collects them.
- **Screen stories** live in `crates/blackbird/src/stories.rs`. Each is a name plus a function that builds the screen
  over fixture services in a given state:

```rust
stories![
    "main/empty-no-install"   => |cx| MainWindow::story(cx, Fixture::NoInstall),
    "main/idle"               => |cx| MainWindow::story(cx, Fixture::Small),
    "build-log/streaming"     => |cx| MainWindow::story(cx, Fixture::Small.building(Script::ZmCastle, 0.41)),
    "build-log/errors"        => |cx| MainWindow::story(cx, Fixture::Small.built(Outcome::Errors)),
    "palette/open"            => |cx| MainWindow::story(cx, Fixture::Small.palette("")),
    "dialog/new-map/invalid"  => |cx| NewProjectDialog::story(cx, "Zm castle", Fixture::Small),
    "publish/preflight-block" => |cx| PublishDialog::story(cx, Fixture::Published.blocked()),
];
```

- **Fixtures** come from `fixtures/*.toml` seeds, which declare games, tools, maps, mods, a Steam library layout and
  broken variants. `xtask fixture` materialises them into temp folders. Services get fake implementations behind the
  same traits:
  - `FakeSteam`: canned item IDs, upload stages, failures on demand.
  - `ScriptedRunner`: replays recorded cod2map, linker and bb-linker output with its real timing, from `golden/runs/`.
  - `FakeClock`.

  T1, T2, T3, stories and Chase all use the same fixtures and fakes.
- Every screen state named in parity.md has a story. That is the full extent of story coverage.

## The agent's loop

```
cargo xtask check                                   # T0 + T1 for touched crates, seconds
chase launch story:build-log/errors --theme slate   # see the exact state being worked on
chase tree --root '#log-header'                     # read structure before pixels
chase shot '#log-header'                            # look only where it matters
  …edit…
cargo build -p blackbird && chase relaunch          # incremental rebuild keeps the same story, theme and size
chase act click 'role:button "2 errors"' && chase tree --root '#log'
cargo xtask verify                                  # T0–T3 for affected crates and stories before calling it done
chase perf report                                   # only if the change touched a hot path
```

Theme JSON hot-reloads, so palette and spacing work doesn't need a rebuild. Build times for Rust edits stay short
because:
- screens are split into small modules;
- dependencies are built at `opt-level = 2` in dev while workspace crates stay at `opt-level = 1`;
- `blackbird` holds only views; logic edits in `bb-core` don't relink GPUI-heavy code until the app is rebuilt.

## Phase 0 verification results

| Assumption | Result |
|---|---|
| `Window::render_to_image` works on Windows | **Confirmed.** It renders the live window through the DirectX renderer when the probe's `test-support` feature is on, with no visible side effects. Element shots are crops using the scale factor. |
| In-process input reaches components like real input | **Confirmed.** `chase click` dispatches mouse move, down and up through `Window::dispatch_event`. A Titanium button's handler ran and its label updated (0 → 1 → 2). Keystrokes go through `Window::dispatch_keystroke`. |
| A semantic tree without custom instrumentation | **Better than planned.** GPUI Kit's `test_support` registry supplies role, label, states and bounds, so Titanium only calls `.test_support()`. |
| Registry overhead ≤ 5% frame time | **Not measured yet.** Measure it with the 125k-row DataTable spike. |
| Offscreen capture for T3 (`VisualTestAppContext`) | **Not needed so far.** T3 can render stories through the probe in a real window. Revisit if CI needs headless runs. |

First launch to first frame of a story in a debug build: about 530–680 ms.
