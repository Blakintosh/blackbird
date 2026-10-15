# Architecture

How the Rust Blackbird is put together so it stays fast, keeps working when things around it fail, and makes every
state and flow visible. Apex follows the same design.

It replaces the C# app's shape:
- a 5,000-line view model;
- a 3,000-line code-behind driving workflows;
- six hand-rolled staleness counters;
- IO on the UI thread;
- a static service locator.

The phases are in [plan.md](plan.md), the crate layout under "Workspace" there, and the enforcement in
[rules.md](rules.md).

## The shape in one picture

```
        input (keys, clicks, commands)          OS / tools / Steam / disk
                    │                                     ▲
                    ▼                                     │
 ┌──────────────── UI thread (GPUI foreground) ─────────────────────────────┐
 │  View ──dispatch(Command)──► Entity ──update(Event)──► reducer (bb-core)  │
 │   ▲                           │  ▲                       │               │
 │   └──────── render ◄──────────┘  │                (State', Vec<Effect>)  │
 │                                  │                       │               │
 │                          Event (result)            Effect interpreter    │
 └──────────────────────────────────┼───────────────────────┼───────────────┘
                                    │                       ▼
 ┌────────────── background (never the UI thread) ─────────────────────────┐
 │  owned Tasks on the background executor  ·  actors with their own thread │
 │  (scan, hash, parse, read logs, HTTP)       (Steam, settings writer,     │
 │                                              process supervisor)         │
 └──────────────────────────────────────────────────────────────────────────┘
```

Five rules hold everywhere:
1. **Decisions are pure.** A reducer in `bb-core` takes the current state and an event, and returns the next state
   plus a list of effects. No IO, no clock, no randomness.
2. **Effects run elsewhere.** The entity interprets each effect by starting an owned task or sending a message to an
   actor. The result comes back as another event.
3. **The UI thread only reduces and renders.** Anything that can take more than about 1 ms of CPU, or that waits on
   anything, runs in the background.
4. **State is a closed set of enums.** Every state a feature can be in has a name, and states that make no sense can't
   be constructed.
5. **Failure is a state, not an exception.** Every subsystem can be `Unavailable(reason)`, and the UI shows that
   reason.

## State: entities by lifetime, reducers by feature

### Entities

Each piece of long-lived state is one GPUI entity, owned by the app and split by how long it lives:

| Entity | Holds | Lives |
|---|---|---|
| `Shell` | Window, theme, the overlay stack (dialogs, palette, menus) and focus restoration | App |
| `Settings` | The current immutable `Arc<SettingsSnapshot>` and the writer actor's handle | App |
| `Install` | Detection state: `Searching`, `Ready(Install)`, `ToolsMissing(..)`, `NotFound` | App; reset on path change |
| `Projects` | The project catalogue (`Arc<[Project]>`), scan state, filter, groups | Per install |
| `Selection` | `Single(ProjectId)`, `Many(Vec<ProjectId>)` or `None`, plus `locked: Option<Reason>` | Per install |
| `BuildSession` | The batch queue and the current run's state machine | Per build; the entity persists, its state resets |
| `Logs` | One `LogStore` per project, plus the batch view | Lazily loaded per project |
| `GameSession` | `NotRunning`, `Launching`, `Running(pid)`, `Closing` | Per launch |
| `Workshop` | The Steam actor handle, profiles, the publish flow (when open) | Lazy; created on first use |
| `Updater` | The updater state machine (10 states) | App |
| `Tools` | Pinned tools, icon cache, availability | App |

**Dependencies form a DAG.** An entity may read entities below it (`BuildSession` reads `Selection`, `Projects` and
`Settings`). It never holds a strong handle to one above it. Upward communication is by `EventEmitter` events that the
parent subscribes to. The DAG is written down in `blackbird/src/app.rs` where the entities are created, so a cycle has
nowhere to hide.

### Reducers

Each feature has a module in `bb-core` with three things:

```rust
// bb-core/src/build/mod.rs
pub enum BuildState {
    Idle { last: Option<BatchOutcome> },
    Running { batch: Batch, current: RunState, started: Instant },
    Cancelling { batch: Batch, started: Instant },
}

pub enum BuildEvent {
    Start { plans: Vec<BuildPlan>, mode: BuildMode, at: Instant },
    StepStarted { run: RunId, step: StepId },
    Output { run: RunId, lines: LineBatch },
    Progress { run: RunId, progress: LinkProgress },          // bb-linker pipe
    StepExited { run: RunId, step: StepId, exit: ExitStatus, tail: TailInfo },
    Cancel,
    ProcessesGone { run: RunId },
}

pub enum BuildEffect {
    RunGdtDbGate { run: RunId, inputs: GateInputs },
    SpawnStep { run: RunId, step: StepId, cmd: CommandLine, env: Env, progress_pipe: Option<PipeName> },
    KillRun { run: RunId },
    PersistResult { project: ProjectId, result: BuildResult },
    Launch { target: RunTarget },
}

pub fn reduce(state: &BuildState, event: BuildEvent) -> (BuildState, Vec<BuildEffect>);
```

What this buys:
- **Clear states.** The UI matches on `BuildState` and the compiler insists every state is drawn. The status line,
  the Build button's verb and the tree's "Building 41%" cell all derive from the same value, so they can never
  disagree. This is the "state is shown once" rule from `blackbird-craft`.
- **Testable flows.** Every rule in parity.md's Build and Batch sections becomes a table of
  `(state, event) → (state, effects)` cases in T1, with no processes and no window. Examples: bb-linker exit codes
  inserting the stock linker, "completed with errors" when the last line was `done: …`, errors blocking the run, a
  batch continuing past a failed project, Cancel marking the rest "Not built".
- **No stale results.** Every event that comes back from a task carries the id of the run or scan it belongs to
  (`RunId`, `ScanId`). The reducer ignores events for anything that isn't current. Together with cancel-on-replace
  (below), a stale result can't overwrite a newer one, and nobody writes a generation counter again.

### The entity: a thin interpreter

```rust
// blackbird/src/build/entity.rs (sketch; exact GPUI signatures checked in Phase 0)
impl BuildSession {
    pub fn handle(&mut self, event: BuildEvent, cx: &mut Context<Self>) {
        let (next, effects) = build::reduce(&self.state, event);
        self.state = next;
        for effect in effects { self.run(effect, cx); }
        cx.emit(BuildChanged);          // parents (Projects, StatusBar) react through subscriptions
        cx.notify();                    // one re-render, coalesced by GPUI per frame
    }

    fn run(&mut self, effect: BuildEffect, cx: &mut Context<Self>) {
        match effect {
            BuildEffect::SpawnStep { run, step, cmd, env, progress_pipe } => {
                let sup = self.services.processes.clone();
                self.tasks.replace(TaskKey::Step(run), cx.spawn(async move |this, cx| {
                    let mut child = sup.spawn(run, cmd, env, progress_pipe).await?;   // into the run's job object
                    while let Some(batch) = child.next_batch().await {                // already coalesced
                        this.update(cx, |this, cx| this.handle(batch.into_event(run), cx))?;
                    }
                    let exit = child.wait().await;
                    this.update(cx, |this, cx| this.handle(BuildEvent::StepExited { run, step, exit: exit.status, tail: exit.tail }, cx))
                }));
            }
            BuildEffect::KillRun { run } => self.services.processes.kill(run),     // terminates the job object
            // …
        }
    }
}
```

The entity contains no rules. If you're writing an `if` about build semantics in `blackbird/`, it belongs in the
reducer instead.

## Concurrency: keeping the UI thread free

### Three kinds of work

| Kind | Examples | Runs on | How results return |
|---|---|---|---|
| **Async jobs** | Scanning projects, hashing GDTs for the gdtdb gate, reading a saved log, VDF/ACF parsing, HTTP, icon extraction, Find over a large log | GPUI background executor via an owned `Task` (`cx.background_spawn`, or `cx.spawn` with the CPU-heavy part awaited from `background_spawn`) | `this.update(cx, …)` with an event. If the entity is gone, the `WeakEntity` update fails and the result is dropped. |
| **Blocking calls** | Win32 calls that can block (`SHFileOperationW` on an STA thread, `ReadProcessMemory` polling for the Umbra patch), file dialogs | `smol::unblock` or a dedicated short-lived thread wrapped in a future | The same as above |
| **Actors** | Steam (the SDK isn't thread-safe and needs a callback pump), the settings writer (ordered, atomic, debounced), the process supervisor (job objects, pipe readers) | One owned thread each, driven by a command channel; replies come back on oneshot channels or event streams | Awaited inside an owned task |

### Ownership and cancellation

- **`TaskSlot<K>`.** An entity stores its running work keyed by purpose (`TaskKey::Scan`, `TaskKey::Step(run)`,
  `TaskKey::LoadLog(project)`). `replace` drops the previous task, and dropping a GPUI `Task` cancels it. So "start a
  new scan" can't race the old one, and closing a dialog cancels its work. `.detach()` needs a written reason
  (TI-TASK-01).
- **Processes are cancelled by the supervisor, not by dropping a future.** Each build run gets a Windows job object
  with `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`:
  - Cancelling a run terminates the whole job, so cod2map, the linker and their children all go together.
  - If Blackbird itself crashes, Windows closes the handle and kills everything, so a crash never leaves an orphaned
    linker holding files.
  - The game launches in its own job without kill-on-close, because closing Blackbird must not close the game.
- **Cooperative cancellation for CPU work.** Long loops (hashing, Find) check a cancellation flag every chunk, and the
  task slot sets it on replace.

### Backpressure: process output without flooding the UI

The linker can print tens of thousands of lines. The pipeline:

```
pipe reader thread ─► bounded channel (lines) ─► batcher task ─► one Output event per batch
```

The batcher uses Zed's terminal pattern (`crates/terminal/src/terminal.rs`):
1. The first line after a quiet period goes through immediately, for latency.
2. Further lines are collected with `select_biased!` against a short `background_executor().timer(…)`. Zed uses
   4 ms; we start at 16 ms.
3. A batch closes at a cap (Zed: 100 events; ours: 2,000 lines).
4. The whole batch is applied in one entity update, followed by `yield_now().await`.

Zed's channel is unbounded and carries a TODO to bound it, so ours is bounded from the start.

- The reader decodes, splits lines (holding back a partial line) and parses `^N` codes, all off the UI thread.
- The UI receives at most one `Output` event per frame, carrying already-parsed lines. `LogStore::append` is
  O(lines in the batch): it appends bytes, line offsets and colour runs, and updates the error/warn counts. The view's
  `uniform_list` re-renders only the visible rows.
- If the UI falls behind, the bounded channel slows the reader rather than growing memory without limit. The pipe's
  own buffer absorbs the rest.

### What may run on the UI thread

Only the reducer, effect dispatch (which only starts tasks or sends messages), and `render`. Each reducer call should
take microseconds. The probe's watchdog flags any UI-thread hold over 50 ms in debug builds with the span that caused
it, and `chase perf` turns that into a budget failure.

### No shared mutable state with the UI

- There are no `Mutex` or `RwLock` types in `blackbird` (clippy bans them there).
- Data crosses threads by message.
- Large read-mostly data is shared as immutable `Arc` snapshots: the project catalogue, the settings snapshot, the
  dvar catalogue. A rescan builds a new `Arc<[Project]>` in the background and swaps it in with one event. Views clone
  the `Arc`, never the data.

## Flows: every multi-step job is an explicit state machine

Long or multi-step jobs are spelled out as states, so none of them is a chain of callbacks:

| Flow | States |
|---|---|
| First Run | `Searching` (indicator after 150 ms) → `Ready` / `ToolsMissing` / `NotFound` → `Confirmed` |
| Scan | `Cached(snapshot)` → `Rescanning(snapshot)` → `Fresh(snapshot)` or `Failed(snapshot, error)` (the cached list stays visible) |
| Build run | `Gate` → `Step(i)` … → `Finished(outcome)`. bb-linker fallback is a transition that inserts the stock linker as the next step. Cancel goes through `Cancelling` → `Finished(Cancelled)`. |
| Batch | `Queued(plans)` → `Running(i, run)` → … → `Done(results)`. Each project's result is persisted as it finishes. Then an optional `Launch(target)`, gated by the mode's error rule. |
| Game | `NotRunning` → `Launching` (Steam: waiting up to 90 s for process creation) → `Running(pid)` → `Closing` → `NotRunning`. Close pressed during `Launching` sets `close_on_appear`. |
| Publish | `Preflight(checks)` → `Ready` → `CreatingItem` → `Uploading(stage, %)` → `Published(item)`. Any step can go to `Failed(step, error, retryable)`, and a retry resumes from the failed step, reusing the created item (BB-WS-02). |
| Rename / Duplicate / New | `Editing(form)` → `Validating` → `Working` → `Done` or `Failed(error)` with the form kept. A partial rename is its own outcome, `Partial(what_moved, what_didnt)`. |
| Updater | The 10 states in parity.md (BB-UPD-03) |

### Dialogs: `Submission<T, E>`

Every dialog that does work uses one generic helper:

```rust
pub enum Submission<T, E> { Editing, Submitting, Failed(E), Done(T) }
```

`Dialog` reads it:
- `Submitting`: busy primary button, locked inputs.
- `Failed`: the error inline in the footer, inputs intact, the dialog stays open.
- `Done`: the dialog closes.

That turns the `blackbird-craft` rule "work happens inside the dialog; on failure it stays open with the user's input
intact" into a property of the type, so it no longer depends on discipline.

### Commands: one way in

Every user intent is a `Command` enum value. Menus, the palette, keybindings and buttons all go through
`dispatch(Command)`.

`CommandSpec` declares for each command:
- its label and keywords;
- its shortcut;
- its single visible home;
- whether it opens a dialog (which is what gets the `…`);
- `can_run(&AppSnapshot) -> Result<(), Reason>`.

The `Reason` becomes the disabled tooltip everywhere the command appears.

The palette lists only commands whose `can_run` is `Ok`. Recents record only commands that actually ran.

## Errors and fault tolerance

### Error types

| Layer | Type | Notes |
|---|---|---|
| `bb-core` | Typed enums (`NameError::MissingPrefix { expected: "zm_" }`) | Rule failures are data, and their messages are written for users |
| `bb-services` | `thiserror` enums per service, each with `#[source]` | Carry the path, command or Steam result. No stringly errors. |
| Presentation | `UserError { what: String, fix: Option<Command>, detail: Option<String> }` | Built by a `present()` function per error type in `bb-core`, so the copy is tested. `ErrorState` and dialogs render it: one sentence, one fix, and the detail collapsed and copyable. |

`unwrap`, `expect` and `panic!` are denied outside tests. Invariants use `debug_assert!`, plus an error path in release.

### Containing what goes wrong

- **Panics in background tasks.** The task runner wraps futures in `catch_unwind`. A panic becomes a
  `TaskFailed { key, message }` event. The owning entity moves to its failed state ("That didn't work", with copyable
  detail), the panic and its backtrace go to the log, and the app keeps running.
- **Panics on the UI thread.** A panic hook writes `crash.log` with the backtrace, the last 200 log lines and the
  current state names of every entity, then shows the one native message box (BB-BOOT-04).
- **External tools.** Exit-code semantics live in the reducer. Pipes drain for up to 1.5 s after exit, because tools
  leak handles. A step that produces no output and doesn't exit is never killed automatically, since lighting can take
  hours, but Cancel always works.
- **Steam.** If `SteamAPI_Init` fails or `steam_api64.dll` is missing, the Workshop entity becomes
  `Unavailable(reason)`. Publish, Open page and the Workshop column show that reason, and nothing else is affected.
  Steam callbacks never run on the UI thread.
- **Disk.** Settings and Workshop JSON are written only by their actor:
  - Each write is atomic: temp file, flush, replace, with a `.bak` kept.
  - Writes happen in sequence order.
  - A corrupt file is quarantined and the `.bak` restored.
  - A locked file blocks writes for the session with a visible reason.

  Schemas carry a version, and migrations are pure functions with golden tests (BB-SET-07).
- **Missing or changed install.** `notify` watches `usermaps`, `mods` and the tools `bin`, debounced to 300 ms. A
  change triggers an incremental rescan of the affected project only, and a deleted install moves `Install` back to
  `NotFound`, which shows the empty state. Watcher failure falls back to rescanning on window focus.

### Degraded, not dead

Every subsystem can report `Unavailable(Reason)`: Install, Workshop, Updater, bb-linker, Tools, the file watcher. The
command catalogue reads those states, so a degraded subsystem disables exactly the commands that depend on it, each
with its reason, and the rest of the app keeps working. Nothing fails silently, and no subsystem's failure takes down
another's.

## Performance by construction

| Concern | Design |
|---|---|
| Startup ≤ 500 ms to the project list | `main` loads the settings snapshot synchronously (one small file, under 5 ms) → opens the window → first frame paints the **cached** catalogue and the selected project's last result. Then, in order, as owned tasks: validate install, rescan, load the selected log, extract icons, check for updates (after the first frame, at most once a day). Steam, the dvar catalogue and the Workshop profiles load on first use. |
| Project switch ≤ 50 ms | The log is read off-thread straight into a `LogStore` (parse included) and swapped in with one event. The last five projects' stores stay cached (LRU). |
| Keystroke ≤ 16 ms | Filter and search run against the in-memory catalogue (hundreds of items, microseconds). Find over large logs runs in the background with a 150 ms debounce, and results arrive as match ranges. |
| Log streaming at constant cost | The append-only `LogStore` plus the 33 ms batcher. Colour runs and flags are parsed once per line, off-thread. |
| No wasted work | Content-addressed caches keyed by stamps: the gdtdb gate (SHA-256 of inputs), link stamps, icons (by exe hash), bb-linker capability (by exe stamp; never spawn it just to read usage text). |
| Render cost | Views read entity state, and derived strings (the status line, counts) are computed in the reducer when state changes, not in `render`. `Entity::cached` wraps static regions such as the toolbar. Collections over 100 items are always virtualised. |
| Memory | Project ids are `ProjectId(u32)` with interned names. Large text is shared `Arc<str>`/`SharedString`. Log stores are bounded by the LRU, and the batch log references per-project stores rather than copying them. |

Every budget lives in `budgets.toml` and is measured by `chase perf`. A design that can't meet its budget on paper
doesn't get built.

## Modularity: where a new feature goes

Each feature is a vertical slice with the same name in every layer it touches:

```
bb-core/src/<feature>/      state + events + effects + reduce() + present()   (pure; T1 tables)
bb-services/src/<feature>/  the adapters its effects need, behind traits       (T1 with fakes)
blackbird/src/<feature>/    entity (interpreter) + views + commands + stories  (T2, T3)
```

- **Ports and adapters.** The traits for effects (`ProcessSupervisor`, `Fs`, `SteamApi`, `Clock`, `Http`,
  `RecycleBin`) live in `bb-core::ports`, so a flow can be tested end to end against fakes. Real adapters are in
  `bb-services` and `winx`.
- **Composition root.** `blackbird/src/main.rs` builds `Services` once, either real or fixture (for stories, T2 and
  `chase launch --fixture`). Nothing else constructs a service.
- **Shared with Apex.** `titanium`, `chase`, `bo3`, `winx` and `updater` carry no Blackbird knowledge. The patterns
  here (reducer and effects, `TaskSlot`, actors, `Submission`, `Command`/`CommandSpec`, `Unavailable(Reason)`) move
  into a small shared `kit` crate once both apps use them. That happens in Phase 6, not before; until then they live
  in Blackbird.
- **Adding a feature:** add the parity row (or the "Afterwards" entry), then the reducer and its T1 table, then the
  effects and adapters, then the entity, then the views and stories. If a feature needs a new kind of effect, the
  trait goes in `ports` first.

## Enforcement

| Rule | Mechanism |
|---|---|
| Reducers are pure | `bb-core`'s clippy tier bans IO, clocks, threads and the environment |
| No rules in entities | Review, plus TI-ARCH-06: `blackbird/src/**/entity.rs` may not contain `match` on domain error variants or exit codes. Those belong to the reducer. |
| Processes only through the supervisor | `std::process::Command::new` is banned in `bb-services` except in `process/supervisor.rs` (TI-ARCH-07) |
| Steam only through its actor | `steamworks` is a direct dependency of `bb-services` only (`deny.toml`), and only `workshop/steam_actor.rs` names it (TI-ARCH-08) |
| No locks in the UI | `disallowed-types` for `Mutex`/`RwLock` in `blackbird` |
| Owned tasks | TI-TASK-01, `let_underscore_future` |
| No cycles between entities | TI-ARCH-09: `blackbird` may only `subscribe`/`observe` an entity created earlier in `app.rs` |
| Every state drawn | Exhaustive `match` (no `_` arm) on state enums in views (TI-ARCH-10) |
| Flows tested | TI-PAR-01 links each parity row to a test, and every reducer has a table test file |

## GPUI practice, checked against Zed and gpui-pre 0.3.9

These come from reading Zed's `main` branch, GPUI 0.3.9's source and GPUI Kit. Each states what we do and where the
evidence is.

### Verified API facts this design relies on

| Fact | Evidence |
|---|---|
| Dropping a `Task` cancels it immediately. `Task` is `#[must_use]`, and `.detach()` keeps it running. A worker already inside a blocking call finishes that call. | `gpui-pre-scheduler/src/executor.rs:399` |
| `cx.spawn(async move \|this, cx\| …)` passes `this: WeakEntity<T>` and `cx: &mut AsyncApp`. `this.update(cx, …)` returns `anyhow::Result<R>`, so a dead entity is an `Err`, not a panic. | `app/context.rs:230`, `entity_map.rs:803` |
| `Entity<T>::update` with an `AsyncApp` returns `R` directly and **panics if the app is gone**. In tasks, always update through `WeakEntity`. | `async_context.rs:15-66` |
| Window work in tasks uses `cx.spawn_in(window, …)` and `this.update_in(cx, \|this, window, cx\| …)`, which is fallible. | `context.rs:690` |
| `cx.background_spawn(fut)` (an `AppContext` method) runs `Send` futures off the UI thread. | `gpui.rs:287` |
| `emit` is queued and flushed after the outermost update finishes, so a listener never re-enters its emitter. | Effect queue in `app.rs` |
| `Entity::cached(style)` replays a clean subtree. The style must give it a definite size, and only `cx.notify()` on that entity invalidates it. A changed Global or a re-rendering parent does **not**. | `view.rs:46,250`; GPUI Kit `docs/view-cache.md` |
| `FocusHandle::focus` and `Window::focus` take `cx` in 0.3.9. | `window.rs:612,2406` |

### Practices we adopt

- **Strong references point down, weak references point up** (Zed's `Workspace` → `Pane` → `WeakEntity<Workspace>`).
  Combined with TI-ARCH-09, this is how we avoid entity cycles and leaks. Never move a strong handle to the owning
  entity into its own long-running task.
- **Keep `Subscription`s in an `_subscriptions: Vec<Subscription>` field.** Dropping one unsubscribes. `.detach()` is
  only for listeners that live as long as the emitter.
- **`observe` for "something changed, re-read it"; `subscribe` for typed intent.** For example, `Projects` observes
  `Settings`, and `Shell` subscribes to `BuildSession`'s `BuildFinished`.
- **Avoiding re-entrancy panics.** Updating an entity that's already being updated panics ("cannot update … while it
  is already being updated"). Reducers never touch other entities, effects only start tasks or send messages, and
  anything that must touch another entity right after an update goes through `cx.defer`.
- **Debounce by replacing a `Task` field that awaits `background_executor().timer(d)`.** This is Zed's pattern
  (diagnostics 50 ms, workspace serialisation 200 ms) and exactly our `TaskSlot`. Timers can fire late, so never use
  one as a clock.
- **Commands are GPUI actions.** Each `Command` is declared with `actions!` (or `#[derive(Action)]` when it carries
  data) and bound through key contexts. The palette follows Zed's `command_palette`: it reads the actions available
  in the focused context, filters them by our `can_run`, takes the shortcut from `KeyBinding::for_action_in`, and
  fuzzy-matches with `background_spawn`, with recents first. `CommandSpec` adds the home, the dialog flag and the
  reason on top.
- **Errors at the edges.** Inside `blackbird`, task results use `anyhow` with Zed's `ResultExt` idioms (`log_err`,
  `detach_and_log_err`). Never `let _ =` a `Result`, which Zed's `.rules` forbid. User-facing failures become
  `UserError` and go to `ErrorState` or a toast (Zed: `show_error`/`show_toast`), never only into the log.
- **Crash reports out of process.** Following Zed's `crates/crashes`, a panic hook writes `crash.log`, and
  `crash-handler` + `minidumper` produce a minidump from a helper process (Blackbird relaunched with
  `--crash-handler`). That's how BB-BOOT-04 gets a dump even when the main process is too broken to write one. The
  UI-thread watchdog uses GPUI's own `App::start_hang_monitor`.
- **Settings as a Global.** The settings snapshot lives in a `Global`, and views that depend on it use
  `cx.observe_global`. The writer stays an actor, because Zed's `SettingsStore` model is for reading settings, while
  our atomic, ordered writes need a single owner.
- **Rendering hygiene:**
  - Never create entities or spawn tasks inside `render`; that creates a new identity every frame.
  - `uniform_list` rows take stable ids from the data (`("project", id)`).
  - `cx.notify()` only when visible output changes.
  - Two views keyed on the same entity must never be siblings.
  - Wrap only fixed-size, rarely changing regions in `cached` (toolbar, title bar).
- **Testing (T2):**
  - `#[gpui::test]` with seeds (and `iterations` for flows that race).
  - `run_until_parked()` after every action.
  - `advance_clock(DEBOUNCE)` instead of real waits.
  - `forbid_parking()` in tests that must not wait on IO.
  - Leak checks with `WeakEntity::assert_released()` and `GPUI_LEAK_DETECTION=1` on dialog open/close and project
    switch.
- **Profiling.** `tracing` spans on every command and task (Zed uses Tracy via `ztracing`, and `samply` for sampling).
  `chase perf` reads our spans, and Tracy is the deeper tool when a budget breaks.
- **Version discipline.** Pin `gpui-pre` to exactly the version GPUI Kit pins (`=0.3.9` today) and bump them together.
  Recent breaks all landed in 0.3.x (entity `update` lost its `Result`, `focus` gained `cx`, the `View` trait, the
  `gpui_platform::application()` entry point), so one upgrade PR per bump, with the story snapshots as the safety
  net.

## What this deliberately doesn't do

- **No global store.** A single Redux-style app state would make every change re-render everything and tie unrelated
  features together. Entities by lifetime give the same clarity with GPUI's fine-grained updates.
- **No tokio by default.** GPUI's executors plus `smol` and `async-process` cover async IO. That's verified:
  gpui-pre has no runtime of its own, and smol brings its own reactor. Zed does the same, wrapping
  `smol::process::Command` with `CREATE_NO_WINDOW`. One runtime is easier to reason about than two. For HTTP, use
  `ureq` inside `smol::unblock`. If a crate ever forces tokio, use Zed's bridge (`gpui_tokio::init`, which starts a
  2-worker runtime, with `Tokio::spawn` returning a GPUI `Task` that aborts on drop) rather than adding a second
  executor by hand.
- **No plugin system** and no dynamic loading. Tools are pinned executables, which is all the "extensibility" the
  launcher needs.
- **No resumable builds.** A crashed build isn't resumed. Results persist as each project finishes, so a batch that
  dies halfway still records what completed.
