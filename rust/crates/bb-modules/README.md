# Blackbird modules

Blackbird reads installed components for the selected tools root from the BO3ModTools registry and receipts under local app data. A validated receipt takes precedence. Project info → Modules edits project settings. Removing a component leaves those settings in place.

## Release catalogue

Set `BO3MT_MODULE_CATALOGUE` to an absolute JSON file path or HTTPS URL. Without that variable Blackbird looks for `%LOCALAPPDATA%\BO3ModTools\catalogue.json`. Only use a trusted index. Its SHA-256 values verify ZIP contents and do not authenticate the index itself.

The top-level object contains a `releases` array. Each entry has three fields.

| Field | Value |
| --- | --- |
| `manifest` | Complete packed `bo3mt.components/1` JSON object, including version, file sizes and hashes |
| `url` | Absolute path or HTTPS URL of the release ZIP |
| `sha256` | 64 hexadecimal digits for the complete ZIP |

Use one version per component. The archive must contain the matching manifest at its root. Browsing reads metadata and local facts. Install, Update and Repair download the selected releases and verify their hashes before applying a fresh resolution. Uninstall uses local receipts. An unavailable catalogue leaves installed modules accessible.

## Coordination

Blackbird takes an exclusive file lock on `%LOCALAPPDATA%\BO3ModTools\setup.lock` across engine recovery, resolution and apply. The lock covers all installations because the engine journal is shared. Standalone setup must take the same lock before using the engine for full exclusion. The current setup checkout does not yet do this. Avoid concurrent setup operations.

## Verification

Run `cargo test --workspace` from the Blackbird Rust workspace. The installer crates and real-manifest tests use sibling checkouts of gscode-installer, bo3-devruntime, weapon-tech, bo3-engine-fixes and bo3-render-improvements. Lifecycle tests use a temporary tools folder and local ZIPs.
