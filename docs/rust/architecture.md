# Architecture

How the Rust Blackbird is put together, so a change goes in the right place. The checks that hold it in shape are in
[rules.md](rules.md), what it must keep doing is in [parity.md](parity.md), and measurements are in [perf.md](perf.md).

## Layers

A crate may only use the ones below it.

| Layer | Crates | Holds |
|---|---|---|
| App | `blackbird` | GPUI entities and views. Composes Titanium (from titanium-kit) and nothing else. No disk, processes, network or clock. |
| Effects | `bb-services`, `bb-fsops`, `bb-updates`, `bb-modules`, `bb-packages`, `bb-workshop` | Everything that touches the machine. Functions block, so the app calls them off the UI thread. |
| Knowledge | `bo3` | Installs, Steam libraries, languages, projects and the Setup Doctor's checks. Shared with Apex. |
| Rules | `bb-core`, `bb-settings`, `bb-export2rust` | Pure decisions: arguments, plans, parsing, state machines, the settings model. |

`titanium` (design system), `chase` (harness) and `winx` (Win32 helpers) live in titanium-kit. The module manifest
and install engine (`gsi-*`) live in bo3mt-installer. Both are pinned by revision in `rust/Cargo.toml`.

| Effect crate | Owns |
|---|---|
| `bb-services` | Processes (job objects, output, progress pipe), settings and log files, build inputs, tool probes, the Mod Tools lease |
| `bb-fsops` | New, Rename, Duplicate, Delete, Clean XPaks, Analyze; atomic file writes |
| `bb-updates` | Blackbird's own update, Mod Tools components, the installed-component registry |
| `bb-modules` | Which modules are installed and what each adds to a project's build |
| `bb-packages` | Asset packages: plan, install, remove |
| `bb-workshop` | Publishing: `workshop.json`, preflight, the publish flow, Steam on its own thread |

## How a flow works

Long jobs (a build, the updater, components, publishing) are reducers: `(state, event) → (state, effects)`, with no IO.

1. The entity in `blackbird` passes an event to the reducer and keeps the new state.
2. It runs each effect as an owned `Task`, on the background executor.
3. The effect's result comes back as another event, carrying the id of the run it belongs to. The reducer ignores a
   result for a run that is over.

So a rule is tested as a table of events with no process or window, and an entity holds no rules. An `if` about what
an exit code means belongs in the reducer.

Smaller jobs (open a dialog, load a list) skip the reducer: an owned `Task` on the entity reads in the background and
writes its result to a field.

## Threads

- **The UI thread reduces and renders.** Anything that waits on disk, a process or the network goes through
  `guard::GuardedSpawn::guarded_spawn`, which also keeps a panic in background work from ending the app.
- **An entity owns its tasks.** Replacing the field cancels the stale one, so there are no generation counters.
- **Things that need order have one owner.** Settings are written by `SettingsWriter`, log files by the write queue
  in `bb-services::writes`, and Steam runs on its actor's thread.
- **Process output is bounded.** A full channel slows the tool down; it never grows memory. The app gets whole batches
  of parsed lines.
- **Processes belong to a job object,** so Cancel ends the tool and its children, and nothing outlives a crash. The
  game is started outside the job: closing Blackbird leaves it running.

## The Mod Tools are shared

Builds, uploads, module changes and package installs all write to one Black Ops III install, and another Blackbird or
the GSCode installer may be doing the same. Each takes the lease (`bb-services::lease`) from planning to the end. A
build's plan carries what it was planned from, and planning is repeated if that changed while the lease was awaited.

## Toolchains and modules

- **Compilers and linkers** are choices in settings: the stock tools, Crucible for the map compile, Dragon for the
  link. A probe says whether each is installed and what it can do (`crucible_probe`, `dragon_probe`), and the plan
  asks for a feature only when the probe reports it.
- **A module** is a manifest with rules. `bb-modules` evaluates them for a project (kind, settings, build context) and
  returns what to add: environment variables, a pre-launch action, or runtime DLLs for Dragon to link. Blackbird knows
  no module by name. A new one needs a manifest, not a code change.
- **Runtime modules** are handed to Dragon as the complete set wanted for the project (`bo3mt.link-modules/1`), so
  turning one off removes its files. Dragon records what it deployed in `linker.lock`, and Publish refuses a build
  that still holds development files.

## Commands

Every user intent is a `Command`. Its `Spec` holds the label, keywords and shortcut, and `Workbench::blocked` says why
it can't run now. Menus, the palette, shortcuts and buttons all read the same two, so they can't disagree.

## Where a new feature goes

1. The rule, with its tests, in `bb-core` (or the effect crate that owns the subject, when the rule only makes sense
   there).
2. The effect in the crate from the table above.
3. An entity and view in `blackbird`, using Titanium. If Titanium lacks a part, add it to titanium-kit.
4. A Chase scenario if it adds a flow a person clicks through.
