# Rules and lints

Five layers, from strongest to weakest. Each rule lives in the strongest layer that can express it. Prose in a skill
is the last resort, not the first.

| Layer | Strength | Catches |
|---|---|---|
| 1. Types | Doesn't compile | Styling outside Titanium, missing labels, disabled without a reason, two primary buttons, raw spinners |
| 2. Dependency graph (`cargo-deny`) | CI fails | App reaching gpui-kit, core reaching IO or GPUI, layering breaks, licences |
| 3. Clippy (tiered `clippy.toml` + workspace lints) | CI fails | Raw GPUI constructors and colours, IO in the UI crate, `unwrap`, prints, blocking |
| 4. `xtask lint` (syn) | CI fails | Copy rules, IO or `notify` in render, file-size budgets, story/doc/parity coverage, escape-hatch hygiene |
| 5. Tests as rules | CI fails | Token contrast, theme completeness, command homes, AccessKit names, snapshots, perf budgets |

All five run in `cargo xtask check` (fast subset) and `cargo xtask ci` (everything). Every rule ID below has a
deliberately broken fixture under `xtask/tests/fixtures/<ID>/` that must trip it, so a rule can't silently stop working.

## 1. Types

- **Titanium returns opaque types.** `vstack()` returns `titanium::Stack`, not `gpui::Div`. It has
  `.gap(Space)`/`.pad(Space)`/`.child(..)` and doesn't implement `gpui::Styled`. Wrapped GPUI Kit components are
  newtypes, so `Button::new(..).bg(..)` doesn't exist.
- **Meaning is required.** `IconButton::new(id, icon, label)`, `Dialog::new(id, title)`,
  `Field::new(label)`, `EmptyState::new(title)`.
- **States carry reasons.** `.disabled(reason)` takes text. There's no boolean overload.
- **Typestate dialogs.** `Dialog<NoPrimary>` → `.primary(Verb, ..)` → `Dialog<HasPrimary>`, and only
  `Dialog<HasPrimary>` (or an explicitly informational `Dialog::message`) implements `IntoElement`.
- **`Verb`** is a newtype. `Verb::new` debug-panics on a deny-list ("OK", "Yes", "No", "Submit", "Confirm", "Done"),
  and TI-COPY-02 checks the same list on literals at lint time.
- **Commands are an enum.** `Command::Build`, never a string key. Menus, the palette and keybindings are generated
  from `CommandSpec`.
- **Collections:** `List::fixed(items)` debug-asserts `len() <= 100`. Larger collections need `VirtualList`,
  `GroupedList` or `DataTable`, which take a row count and a row builder rather than a `Vec` of elements.

## 2. Dependency graph: `deny.toml`

See [config/deny.toml](config/deny.toml). The layering uses cargo-deny's `wrappers`: a banned crate may only be a
direct dependency of the listed crates.

| Crate | Only directly usable by |
|---|---|
| `gpui-kit` (and its sub-crates) | `titanium`, `titanium-story`, `chase` |
| `gpui-pre` | `titanium`, `titanium-story`, `chase`, `blackbird` |
| `steamworks`, `windows`, `winreg` | `bb-services`, `winx`, `bo3` |
| `bb-services` | `blackbird` |

`bb-core` has no IO dependencies at all, so the graph enforces its purity.

Licences allowed: MIT, Apache-2.0, BSD-2/3, ISC, Zlib, Unicode-3.0, OFL-1.1 (fonts), MPL-2.0 (file-level). GPL and
AGPL are denied. That rules out Zed's `editor` crate, which is GPL; we use GPUI Kit's Apache-2.0 editor or our own.

## 3. Clippy

Verified on clippy 1.95 against gpui-pre 0.3.9 (probe in the study scratchpad):
- `disallowed-methods` catches GPUI free functions (`gpui::div`, `gpui::rgb`, `gpui::px`, …) and both hand-written
  and macro-generated `Styled` methods (`gpui::Styled::bg`, `gpui::Styled::p_4`, `gpui::Styled::rounded_md`), plus
  `.style()` field writes.
- It does not catch implicit `From<f32>` → `Pixels` conversions inside generic calls. That's another reason app code
  must not reach any GPUI API that takes `impl Into<Pixels>`, and layer 1 guarantees it can't.

Gotchas that shape the setup:
- **Globs don't work.** Every method needs its own entry. `cargo xtask gen-clippy` writes the full `Styled` list by
  reading `gpui-pre-macros/src/styles.rs` and `styled.rs` for the pinned version. Rerun it on every GPUI bump. A stale
  entry shows up as "does not refer to a reachable function", which `-D warnings` turns into a failure.
- **`clippy.toml` files don't merge.** Clippy uses the nearest one to each crate. So the three tier files are all
  generated from one source: `xtask/clippy/base.toml` plus a per-tier additions file. Never edit them by hand.
- **The lints are warnings by default.** `[workspace.lints.clippy]` sets `disallowed_methods = "deny"` and
  `disallowed_types = "deny"`, and every crate has `[lints] workspace = true`.
- **`disallowed-types` misses inferred types,** so it's a second layer only. The real ban is on the constructors.

### Tiers

| Tier | File | Applies to | Adds to base |
|---|---|---|---|
| UI app (strictest) | `rust/clippy.toml` | `blackbird` | Every GPUI element constructor, colour and length function, and `Styled`/`StyledExt` method. `std::fs`, `std::process`, `std::net`, `std::thread::sleep`. `Instant::now` (use the `Clock` service). |
| Core (pure) | `crates/bb-core/clippy.toml` | `bb-core` | `std::fs`, `std::process`, `std::net`, `std::thread`, `std::env`, `SystemTime::now`, `Instant::now` |
| Platform | `crates/{bb-services,winx,bo3,updater}/clippy.toml` | effects crates | `std::thread::sleep` (use timers/waits), blocking HTTP outside `spawn_blocking` |
| Design system | titanium-kit's crates | `titanium`, `titanium-story`, `chase`, `winx` | Linted in titanium-kit, which Blackbird depends on. |

The base set, everywhere:
- `unwrap_used`, `expect_used` (allowed in tests)
- `panic` (allowed with `// invariant: …`), `todo`, `unimplemented`, `dbg_macro`
- `print_stdout`, `print_stderr` (use `tracing`)
- `await_holding_lock`, `large_futures`, `mem_forget`, `rc_buffer`
- `string_lit_as_bytes`, `needless_collect`
- `unsafe_code` denied except in `winx` and the viewport module in `titanium`, where every `unsafe` block needs a
  `// SAFETY:` comment (`undocumented_unsafe_blocks`)

Drop-in files: [config/clippy.app.toml](config/clippy.app.toml), [config/clippy.core.toml](config/clippy.core.toml),
[config/clippy.titanium.toml](config/clippy.titanium.toml),
[config/workspace-lints.toml](config/workspace-lints.toml).

## 4. `xtask lint`

A syn-based checker in `xtask/src/lint/`. One file per rule, each under 150 lines. Findings print as
`path:line RULE-ID message → fix` so agents can act on them directly.

| ID | Rule | Why |
|---|---|---|
| TI-COPY-01 | String literals passed to Titanium label APIs (`::new` on label-taking components, `.label`, `.hint`, `.tooltip`, `.title`, `.subtitle`, `Verb::new`, `EmptyState`, `ErrorState`) use sentence case. Proper nouns come from `xtask/lint/proper_nouns.txt` (Black Ops III, Workshop, Steam, Radiant, Mod Tools, Setup Doctor, Asset Editor, GSCode, VS Code, Export2Rust, …). | `blackbird-craft` copy rules |
| TI-COPY-02 | No `...` (use `…`), no `!` at the end, no "Oops", no "OK"/"Yes"/"No"/"Submit" as button verbs | Same |
| TI-COPY-03 | An ellipsis appears only on commands whose `CommandSpec` opens a dialog or picker (`opens: Dialog`) and on in-progress status text | Same |
| TI-REN-01 | No IO, locks or blocking inside `fn render` (`impl Render`/`RenderOnce`): `.lock()`, `.read()` on `RwLock`, `block_on`, `.wait()`, `std::fs`, `std::process`, any `bb_services` call that isn't a `spawn` | 16 ms budget |
| TI-REN-02 | No `cx.notify()` or entity `update` inside `render` | Render loops |
| TI-REN-03 | No `.sort*`, `.collect::<Vec<_>>()` over entity data, or `format!` inside iterator closures in `render`. Derive the data on the entity. | Per-frame allocation |
| TI-TASK-01 | `.detach()` on a `Task` in `blackbird` needs a `// detach: <reason>` comment. The default is an owned task stored on the entity, so replacing it cancels the stale one. | Stale-result bugs and leaks |
| TI-TASK-02 | No manual generation counters (`*_version`, `*_generation` fields compared against captured copies) | One cancellation primitive |
| TI-ARCH-01 | Workspace files ≤ 600 lines; `blackbird` screen files ≤ 400; `chase` probe ≤ 1,200 LOC and CLI ≤ 800 in total | No god objects, no second Shots |
| TI-ARCH-02 | `blackbird` must not `impl gpui::Element`, `impl Styled` or `impl RenderOnce` for types outside `src/stories.rs` | Custom drawing belongs in Titanium |
| TI-ARCH-03 | `#[allow(clippy::disallowed_*)]` and `#[allow(…)]` on rules in this file need a `// allow: <reason>` on the line above, and are forbidden outside `titanium`, `chase` and `winx`, build scripts, and the one-wrapper files listed under `[[lint.escape]]` in `rust/titanium-lint.toml` (each with its reason, such as `guard.rs`) | Escape hatches stay visible |
| TI-ARCH-04 | `Width::Wide`, absolute overlay positioning and `Motion::Custom` are only used in allowlisted files (`xtask/lint/exceptions.toml`, which needs a reason per entry) | Exceptions are documented |
| TI-ARCH-06 | `blackbird/src/**/entity.rs` contains no `match` on domain error variants or exit codes. Rules belong in `bb-core` reducers. | Entities are thin interpreters (architecture.md) |
| TI-ARCH-07 | `std::process::Command::new` only in `bb-services/src/process/supervisor.rs` | Every child process is in a job object |
| TI-ARCH-08 | Only `bb-services/src/workshop/steam_actor.rs` names `steamworks` | Steam stays on its own thread |
| TI-ARCH-09 | `blackbird` subscribes to or observes only entities created earlier in `app.rs` | No cycles between entities |
| TI-ARCH-10 | No `_` arm in a `match` on a state enum inside a view | Every state is drawn |
| TI-DOC-01 | Every public Titanium component has rustdoc with `# Use when`, `# Don't use when` and `# Example`, and a `stories()` fn | Agents choose components from the docs |
| TI-STORY-01 | Every screen state listed in parity.md has a story, and every story has baselines in all four themes | Coverage without scenarios |
| TI-PAR-01 | Every parity row marked done names at least one test containing its ID in snake case | Parity is proven, not claimed |
| TI-TOK-01 | Token JSON: schema-valid, every token defined in every theme, no colour outside the theme files | Theme completeness |

## 5. Tests as rules

| Test | Fails when |
|---|---|
| `titanium/tests/contrast.rs` | Any `Fg` × `Surface` or `OnIntent` × `Intent` pair falls below its APCA floor in any theme |
| `titanium/tests/stories_a11y.rs` | A story renders an interactive node without an AccessKit role or name |
| `blackbird/tests/commands.rs` | A command has no home, two homes, a shortcut clash, or a palette label that differs from its menu label |
| `blackbird/tests/keyboard.rs` | Standard shortcuts change meaning (Ctrl+F toggles instead of focusing, Esc doesn't unwind exactly one layer) |
| `xtask shots` | A story's render drifts beyond tolerance from its baseline |
| `xtask perf` | A transcript breaches `budgets.toml` |

## Running

```
cargo xtask check     # fmt, clippy (tiers), deny, lint, T1 for touched crates: the inner loop
cargo xtask verify    # check + T2 + T3 for affected stories: before calling a change done
cargo xtask ci        # everything, all crates, all stories, plus perf smoke on fixtures
cargo xtask gen-clippy  # regenerate tier files after a GPUI bump
```

## Builds

GPUI and the other dependencies are fixed inputs, compiled once into the one build folder every workspace on this
machine shares (`J:\cargo-target`, `[build] build-dir` in `J:\Github\.cargo\config.toml`); `rust/target` keeps only
the final binaries, Chase's fixture and logs. Never set `CARGO_TARGET_DIR` or `--target-dir`, copy target folders, or
make per-agent ones. Don't change dependencies, profiles or `RUSTFLAGS` during
feature work: each recompiles GPUI. Tools ask cargo for the folder (`cargo metadata`) instead of assuming
`rust/target`. While editing, use `cargo check -p <crate>`, then build or test once when the change is finished: a build
relinks the program and writes several times more to the SSD. Dev builds carry no debug info (the shared config turns it
off). The full rules are in Apex's `docs/rust/testing.md` ("Builds: what never changes").
