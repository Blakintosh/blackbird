# gpui-pre-windows 0.3.9, patched

Unmodified except `src/directx_devices.rs` `get_adapter`: when the process was started with `--software-render`, the
renderer uses DXGI's WARP software adapter (BB-BOOT-07, the C# app's flag of the same name). Without the flag the
adapters are tried in order, as upstream does; WARP is the last one Windows lists, so a machine with no working GPU
already falls back to it.

To update: copy the new upstream crate over this folder (removing `.cargo_vcs_info.json`, `.cargo-ok` and
`Cargo.lock`) and reapply the block marked "Blackbird patch".
