# Checks

`cargo xtask check` runs everything below, cheapest first, and carries on past a failure so one run shows all of it.
Run it before a commit. `cargo xtask check clippy test` runs just those steps. CI runs `cargo xtask check --no-windows`:
all but `scenarios`, which opens real windows.

| Step | Proves |
|---|---|
| `fmt` | rustfmt, with `rustfmt.toml` |
| `copy` | titanium-lint's rules over the source: copy, rendering, escape hatches. `cargo run -p titanium-lint -- explain <ID>` in titanium-kit says what one wants. |
| `tiers` | Each crate's generated `clippy.toml` matches the kit's tiers and `titanium-lint.toml` |
| `layers` | Every crate has a tier, and depends only on what its tier may use |
| `deny` | Licences, sources, advisories, and who may use the few crates `deny.toml` guards. Skipped locally without cargo-deny. |
| `clippy` | The workspace lints and the tiers, with warnings as errors |
| `lints-fire` | The app tier still catches a deliberately broken crate, so a GPUI bump can't switch a rule off |
| `test` | Every unit and integration test |
| `scenarios` | The real app against a fake install, through its real input path (`rust/scenarios`) |

## Tiers

Clippy reads the nearest `clippy.toml` and doesn't merge them, so the files are generated. Don't edit them: change
`titanium-lint.toml` or the kit's tier sources, then run `titanium-lint gen-clippy`.

| Tier | Crates | Bans on top of the base |
|---|---|---|
| app | `blackbird` | Raw GPUI elements, colours, lengths and styling; disk, processes, network, sleeping, the clock |
| core | `bb-core`, `bb-settings`, `bb-export2rust` | All IO, threads, the environment and clocks |
| platform | the effect crates, `bo3` | Sleeping |
| base | `xtask` | — |

A core crate depends only on core crates, and a platform crate on core and platform ones. GPUI and Titanium are the
app's alone. A new crate needs an entry in `titanium-lint.toml` before `layers` passes.

Everywhere: no `unwrap`, `expect` or `panic!` outside tests, no prints, no `unsafe` without a `SAFETY:` comment.

## Which test to write

| You changed | Test it with |
|---|---|
| A rule: arguments, parsing, a state machine | A unit test beside it, named after its parity ID if it has one |
| What happens on disk or to a process | A test in the effect crate over a temporary folder |
| What a person clicks through | A scenario in `rust/scenarios` |
| How something looks | `shot` in a throwaway scenario, and look at it |

A test must fail when the behaviour breaks and only then. Don't test that a constant has its value, that a struct holds
what was put in it, or anything a type already guarantees. Don't sleep, and don't assert on wall-clock time: wait for the
thing itself.
