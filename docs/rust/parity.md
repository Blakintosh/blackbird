# Parity checklist

Every behaviour of the C# Blackbird that the Rust version must keep. A row is done when a test whose name contains
its ID in snake case passes (`bb_build_07_…`), and its story exists if it has a screen state. `xtask lint` (TI-PAR-01)
checks this. **Source** points at the C# code that defines the behaviour today. Paths are under `Blackbird/`, and
`MWVM` is `ViewModels/MainWindowViewModel.cs`.

Status: ☐ not started · ◐ in progress · ☑ done (tested). Tier tells you where the test lives: T1 core, T2 view,
T3 story, T5 manual smoke.

## Boot and process

| ID | Behaviour | Source | Tier | Status |
|---|---|---|---|---|
| BB-BOOT-01 | `SetDefaultDllDirectories(System32 \| UserDirs)` before anything loads. Native deps never resolve from `<BO3>\bin` (DXVK `dxgi.dll`/`d3d11.dll`). | `Program.cs` | T1 + T5 | ☐ |
| BB-BOOT-02 | Finish a previous update: delete `.old` files first thing | `Services/Updater.cs` | T1 | ☐ |
| BB-BOOT-03 | Single instance via the `Local\Blackbird.SingleInstance` mutex. A second launch restores and focuses the first window, then exits. | `Program.cs` | T5 | ☐ |
| BB-BOOT-04 | Crash handling: unhandled → `crash.log` plus one native message box. A UI-thread error shows "That didn't work" and keeps running. | `App.axaml.cs` | T1 | ☐ |
| BB-BOOT-05 | Migrate `%APPDATA%\Typhoon` → `%APPDATA%\Blackbird` without overwriting. Skipped when `BLACKBIRD_DATA_DIR` is set. | `App.axaml.cs` | T1 | ☐ |
| BB-BOOT-06 | Mica only once Windows grants it; otherwise a solid tint | `App.axaml.cs` | T5 | ☐ |
| BB-BOOT-07 | `--software-render` fallback (GPUI equivalent: WARP adapter) | `Program.cs` | T5 | ☐ |
| BB-BOOT-08 | Update check at most once a day, after the first frame | `Updater.cs`, `MWVM` | T1 | ☐ |
| BB-BOOT-09 | Exit: synchronous settings flush, drain the log-write queue for up to 2 s, Steam shutdown, then install on close or relaunch | `App.axaml.cs` | T1 | ☐ |

## Settings

| ID | Behaviour | Source | Tier | Status |
|---|---|---|---|---|
| BB-SET-01 | `settings.json` schema: window bounds, paths, last project, recents (8), palette recents (8), collapsed groups, cached projects, per-project settings, tool shortcuts, theme, `UseBbLinker` (default true), `LastUpdateCheckUtc` | `Services/JsonSettingsService.cs` | T1 golden | ☐ |
| BB-SET-02 | Per-project settings: display name, category, favourite, notes, launch config index, dvars per config, build language, step toggles and modes, presets, build mode, checked zones, run options, `QuickLaunchMap`, `LaunchOnline`, last build status/counts/time/duration, `LastPublishPrepTimestamp` | `Models/ProjectSettings.cs` | T1 golden | ☐ |
| BB-SET-03 | Atomic write: temp file, flush, replace, keep `.bak` | `JsonSettingsService.cs` | T1 | ☐ |
| BB-SET-04 | Debounced 400 ms. The snapshot is taken on change and written in the background, ordered by sequence. | same | T1 | ☐ |
| BB-SET-05 | Corrupt file → `.corrupt-<ts>`, restore `.bak`. Locked file → writes blocked for the session, `LoadError` shown. | same | T1 + T3 | ☐ |
| BB-SET-06 | Name-only keys migrate to `type:name` | `MWVM.MigrateNameOnlyProjectKeys` | T1 | ☐ |
| BB-SET-07 | First Rust run reads the C# `settings.json` (v1) and migrates its stringly fields to enums (v2) without data loss | new | T1 golden | ☐ |
| BB-SET-08 | Data files: `logs/<key>_last.log`, `icons/<sha16>.png`, `gdtdb-state.txt`, `link-stamps/*.stamp`, `updates.log` | `AppPaths.cs` | T1 | ☐ |

## Install detection and setup

| ID | Behaviour | Source | Tier | Status |
|---|---|---|---|---|
| BB-INST-01 | Lookup order: saved setting → `TA_GAME_PATH`/`TA_TOOLS_PATH` → exe in `<BO3>\bin` → Steam libraries | `Services/FileSystemService.cs` | T1 golden | ☐ |
| BB-INST-02 | Steam libraries from HKCU `Software\Valve\Steam` plus `libraryfolders.vdf`, `appmanifest_311210`/`455130` `installdir`. **One** registry lookup (the C# code has two that disagree). | same, `MWVM` | T1 golden | ☐ |
| BB-INST-03 | Valid game folder = `BlackOps3.exe`. Valid tools = `bin\linker_modtools.exe` + `radiant_modtools.exe`. | same | T1 | ☐ |
| BB-INST-04 | Game language from appmanifest `UserConfig.language`, Steam → BO3 map (latam→spanish, tchinese→traditionalchinese, …) | same | T1 golden | ☐ |
| BB-INST-05 | Setup Doctor's 12 checks (usermaps, mods and Export2Rust optional) | `ViewModels/SetupDoctorViewModel.cs` | T1 + T3 | ☐ |
| BB-INST-06 | First Run states Searching (indicator after 150 ms), Ready, ToolsMissing, NotFound. Stale results dropped. | `ViewModels/FirstRunViewModel.cs` | T2 + T3 | ☐ |

## Projects

| ID | Behaviour | Source | Tier | Status |
|---|---|---|---|---|
| BB-PROJ-01 | Map = `usermaps\<n>\zone_source\<n>.zone`. Mod = `mods\<n>\zone_source\{core,mp,cp,zm}_mod.zone` (at least one). | `FileSystemService.ScanMaps/ScanMods` | T1 golden | ☐ |
| BB-PROJ-02 | The cached list paints first; a background rescan replaces it | `MWVM` | T2 + perf | ☐ |
| BB-PROJ-03 | ~~Folder sizes~~ Dropped: the project tree doesn't show size (decision 15 Oct 2026). Remove the size walk and its cache. | `MWVM` | — | dropped |
| BB-PROJ-04 | Published = any profile or `workshop.json` with a non-zero publisher ID | `MWVM` | T1 | ☐ |
| BB-PROJ-05 | Filters: All, Recent, Favorites, ZM maps (`zm_`), MP maps, Mods, Published, Unpublished, custom categories | `MWVM` | T1 | ☐ |
| BB-PROJ-06 | Grouping Maps, Mods, then the rest A–Z. Favourites first, then display name. Searching expands folded groups. | `MWVM` | T1 + T3 | ☐ |
| BB-PROJ-07 | Search over name, display name, category, published label and notes. 150 ms debounce. Enter picks exact, then prefix, then first. | `MWVM` | T1 + T2 | ☐ |
| BB-PROJ-08 | The project can't be switched during a build. The tree says why. | `MWVM` | T2 | ☐ |
| BB-PROJ-09 | Layout change (CLAUDE.md "Where things go"): the project tree replaces the picker popover. Columns show Workshop state and last result. Folder sizes are no longer shown anywhere, so BB-PROJ-03 is dropped. Mod zone checkboxes replace the "Zones N of M" menu and write the same `checked zones` setting. | new | T2 + T3 | ☐ |

## Build

| ID | Behaviour | Source | Tier | Status |
|---|---|---|---|---|
| BB-BUILD-01 | Compile: `cod2map64 -platform pc [-onlyents \| -navmesh -navvolume] -loadFrom <map_source\zm\x.map> <share\raw\maps\zm\x.d3dbsp>` | `MWVM.BuildCommandList` | T1 golden | ☐ |
| BB-BUILD-02 | Light: `radiant_modtools -ledSilent +low\|+medium\|+high +localprobes +forceclean +recompute <map>` | same | T1 golden | ☐ |
| BB-BUILD-03 | Link: `linker_modtools`. Mods link each ticked zone with `-fs_game <mod>`. | `MWVM.AddLinkCommands` | T1 golden | ☐ |
| BB-BUILD-04 | Languages: one `-language` per language, or all 12. "Default" = game language for Dev, all for Ship. | same | T1 golden | ☐ |
| BB-BUILD-05 | A normal link splits into a main `-skiploc` run plus a `-spawnedchild -localized` run per language. Publish prep uses one combined run. | same | T1 golden | ☐ |
| BB-BUILD-06 | `gdtdb /update` first, gated by SHA-256 over GDT and deffile inputs plus the `gdt.db`/WAL fingerprint | `Services/GdtDbGate` | T1 | ☐ |
| BB-BUILD-07 | `LinkStamp` skips an unchanged link and replays the last output | `Services/LinkStamp` | T1 | ☐ |
| BB-BUILD-08 | bb-linker: `BLACKBIRD_BB_LINKER` or `bb-linker\bb-linker.exe`; toggled in Tools; `BBL_REAL_BUILD=1` | `Services/BbLinker.cs` | T1 | ☐ |
| BB-BUILD-09 | bb-linker exit `0x0BB10001`/`0x0BB10002` → insert the stock linker as the next step | `BuildService.cs` | T1 | ☐ |
| BB-BUILD-10 | `-progress \\.\pipe\blackbird-link-…` JSON lines (`run`, `zone`, `progress`, `end`). Only passed if supported; capability cached by exe stamp (C# spawns the exe every time). | `BuildService.cs`, `BbLinker.cs` | T1 | ☐ |
| BB-BUILD-11 | Output flushed every 150 ms. Pipes drain for up to 1.5 s after exit. | `BuildService.cs` | T1 | ☐ |
| BB-BUILD-12 | Cancel kills the whole process tree (job object) | same | T1 | ☐ |
| BB-BUILD-13 | Outcome rules: non-zero exit after a final `done: XmY.Zs` line = completed with errors; exit 0 with any `^1` line = completed with errors | same | T1 golden | ☐ |
| BB-BUILD-14 | Modes Build, Build & run, Build & run (ignore errors). Errors block the run unless ignoring. No steps ticked + Build & run = just run. | `MWVM` | T1 | ☐ |
| BB-BUILD-15 | The result is saved against the project the build started on, even if the user switched after | `MWVM` | T1 | ☐ |
| BB-BUILD-16 | Presets: named step sets, plus "All steps" and "Custom" | `MWVM` | T1 + T3 | ☐ |
| BB-BUILD-17 | Status line shows bb-linker progress: percent, stage, asset counts, zone and language, ETA, elapsed | `MWVM` | T3 | ☐ |
| BB-BUILD-18 | Umbra patch: map links only. Poll up to 15 s, verify the signature at RVA `0x355968`, patch `Sleep(1000)` → `Sleep(1)` in memory, never on disk. | `Services/LinkerUmbraPatch.cs` | T5 | ☐ |

## Batch builds

New in the Rust port. This restores parity with the official launcher, which builds every checked map and mod zone in
turn (`mlMainWindow::OnEditBuild`, `SearchCheckedItems`). Blackbird uses standard multi-select instead of checkboxes on
projects, because zone checkboxes already mean "which zones of this mod".

| ID | Behaviour | Source | Tier | Status |
|---|---|---|---|---|
| BB-BATCH-01 | Ctrl-click toggles a project in the selection. Shift-click and Shift+↑↓ extend a range, Ctrl+A selects every visible project. Plain click or arrows go back to a single project. Group headers and zone rows are never selected. | new; official `OnEditBuild` | T2 | ☐ |
| BB-BATCH-02 | With one project selected, everything behaves as before. With N > 1, the steps column turns into a read-only summary: one line per project with the steps it will run from its own saved settings (steps, modes, preset, ticked zones, language). The column says "Each project builds with its own saved steps. Select one project to change them." | new | T2 + T3 | ☐ |
| BB-BATCH-03 | The Build button reads "Build N projects". All three modes stay available. Build & run (and ignoring errors) builds the whole batch, then runs the current run target (BB-GAME-08). Without "ignoring errors", the run happens only if every project in the batch built without errors. | new | T1 + T2 | ☐ |
| BB-BATCH-04 | Run stays enabled with a multi-selection. Its split menu lists the run targets the selection allows (BB-GAME-08), and the main half runs the checked one. Launch config applies to whichever target runs. | new | T2 + T3 | ☐ |
| BB-BATCH-05 | Projects build in tree order, one after another, each through its own `BuildPlan`. The gdtdb gate and link stamps apply per project. A project that ends with errors or fails doesn't stop the batch. Cancel stops the current project and marks the rest "Not built". | new | T1 | ☐ |
| BB-BATCH-06 | Each project's result and log are saved against that project (BB-BUILD-15 per item). The tree's "Last build" cell updates as each one finishes, and queued projects show "Queued". | new | T1 + T2 | ☐ |
| BB-BATCH-07 | The batch log shows one section per project, with a header line "1 of 3 · zm_castle_redux". Error and warning chips and Find work across the whole batch. Selecting a single project afterwards shows only its own saved log. | new | T2 + T3 | ☐ |
| BB-BATCH-08 | The status line reads "Building 2 of 3 · zm_cascade · …" with that project's bb-linker progress. When the batch ends, it summarises: "Built 3 projects · 2 succeeded · 1 with errors". | new | T3 | ☐ |
| BB-BATCH-09 | The selection is locked during a batch, extending BB-PROJ-08, and the tree says why. The selection itself is saved in settings and restored on launch. | new | T2 | ☐ |

## Log

| ID | Behaviour | Source | Tier | Status |
|---|---|---|---|---|
| BB-LOG-01 | `^0`–`^9` stripped. `^1`–`^7` → colours 1–7. `^0`, `^8`, `^9` reset. | `Models/BuildLogCodes.cs` | T1 golden | ☐ |
| BB-LOG-02 | Error = line contains `^1`. Warning = `^3` and no `^1`. | same | T1 | ☐ |
| BB-LOG-03 | Constant cost per append. Partial lines held back. | `ViewModels/BuildLog.cs` | T1 + perf slope | ☐ |
| BB-LOG-04 | Error and warning chips toggle filters | `Views/ColoredLogView` | T2 | ☐ |
| BB-LOG-05 | Find: 150 ms debounce, "N of M lines". Esc resets find and filters. Ctrl+F only focuses. | same | T2 | ☐ |
| BB-LOG-06 | Follows the tail only while scrolled to the bottom | same | T2 | ☐ |
| BB-LOG-07 | Copy log, errors or warnings; Export (save picker); Clear (confirm, deletes the file and the stored result) | same | T2 | ☐ |
| BB-LOG-08 | Per-project saved log loads off the UI thread; switching shows it within 50 ms | `MWVM` | perf | ☐ |

## Game

| ID | Behaviour | Source | Tier | Status |
|---|---|---|---|---|
| BB-GAME-01 | Offline: `BlackOps3.exe [dvars] +set fs_game X [+devmap X] [run options]`, cwd = game folder | `MWVM.LaunchGameCommand` | T1 golden | ☐ |
| BB-GAME-02 | Online: `steam.exe -applaunch 311210 …`, then find the game process (by start time, within 90 s). C# polls; Rust waits on process creation. | `MWVM.TrackSteamLaunchAsync` | T1 | ☐ |
| BB-GAME-03 | Close kills the tree. Close pressed before Steam started the game kills it when it appears. | same | T1 | ☐ |
| BB-GAME-04 | A mod's run map must exist: built-in, usermaps folder, or `zone\<n>.ff`. A missing map shows a warning on the Run half. | `RunMaps` | T1 + T3 | ☐ |
| BB-GAME-05 | Run options use quote-aware splitting | `MWVM` | T1 | ☐ |
| BB-GAME-06 | Dvars: Dev/Ship presets from the embedded zip catalogue. False bools and int 0 omitted. `isCmd` → `+name value`. | `Data/*.zip`, `Dvar.cs` | T1 golden | ☐ |
| BB-GAME-07 | Mod Run carries its map, picked from a searchable map picker | recent commits | T2 + T3 | ☐ |
| BB-GAME-08 | Run targets, built from the selection: **a map on its own**; **a map with a mod** (`+set fs_game <mod> +devmap <map>`, e.g. `+set fs_game castle_weapons +devmap zm_castle_redux`); or **a mod on its saved run map** (BB-GAME-07). One map selected: the map alone is the default, and the menu offers it with each selected mod. One mod selected: the existing run-map picker. Several selected: every map, every map × mod pair, and every mod on its run map, grouped as "Map with a mod", "Map only" and "Mod on its run map". The checked target is saved per selection and becomes the default next time. A target whose map is missing is listed with the warning and can't be run. | new (user request 16 Oct 2026) | T1 golden + T2 + T3 | ☐ |

## Project operations

| ID | Behaviour | Source | Tier | Status |
|---|---|---|---|---|
| BB-OPS-01 | New map from `rex\templates\<T>\usermaps\template`: replace whole-word `template`, regenerate `guid`s, keep encoding, refuse to overwrite, roll back on failure | `Services/TemplateService.cs` | T1 golden | ☐ |
| BB-OPS-02 | New mod: chosen zones, with a fallback zone header when the template is missing | same | T1 | ☐ |
| BB-OPS-03 | Name rules: `^[a-z][a-z0-9_]*$`, ≤ 64, maps need `zm_`/`mp_` per template, reserved built-ins, unique | `Models/ProjectNameRules.cs` | T1 property | ☐ |
| BB-OPS-04 | Rename: token replacement in text-like files and names (case-only via a temp name), moves `map_source\<pfx>\<n>.map` after a conflict check, keeps Workshop identity, updates profiles, reports partial renames | `MWVM` ~2152–2660 | T1 golden | ☐ |
| BB-OPS-05 | Duplicate: skips `.xpak`, `.log`, the profiles file and `workshop_media`; resets Workshop identity | same | T1 golden | ☐ |
| BB-OPS-06 | Delete and Clean XPaks → Recycle Bin, no confirmation. A declined permanent-delete warning = nothing deleted. | `RecycleBin` | T5 | ☐ |
| BB-OPS-07 | Analyze: zone includes, script/asset refs, `#using`, map source, generated XPaks, duplicate GDT assets (legacy and JSON); clean identical later duplicates via the Recycle Bin, keeping line endings; open in VS Code `--goto` | `Services/ProjectAnalysisService.cs` | T1 golden + T3 | ☐ |
| BB-OPS-08 | Export2Rust: modeless, single instance, job queue, drag-drop, stop | `Views/Export2Rust*` | T2 + T3 | ☐ |
| BB-OPS-09 | One text-extension list and one safe-filename function (the C# code has two of each) | `TemplateService`, `MWVM` | T1 | ☐ |

## Workshop

| ID | Behaviour | Source | Tier | Status |
|---|---|---|---|---|
| BB-WS-01 | Steam starts lazily as app 455130 from `bin\steam\steam_api64.dll` | `Services/SteamWorkshopService.cs` | T5 | ☐ |
| BB-WS-02 | Create item keyed by `projectKey\|profileId`, survives a timeout, and a retry reuses the item | same | T1 (FakeSteam) | ☐ |
| BB-WS-03 | Update sets all fields, replaces only image previews (keeps videos), 30-minute timeout, progress by stage | same | T1 + T5 | ☐ |
| BB-WS-04 | Pull from Workshop: images over HTTP, no overwrite, identical files reused. Sync diff when the dialog opens. | `MainWindow.axaml.cs` 1839–2730 | T1 + T3 | ☐ |
| BB-WS-05 | Profiles ("Workshop versions") in `workshop.profiles.json` + `workshop_media` beside `zone`; legacy copies in `zone` migrated | `Services/WorkshopFiles.cs` | T1 golden | ☐ |
| BB-WS-06 | `PrepareZoneForUpload` moves Blackbird's files out of `zone`. Corrupt JSON blocks every write. | same | T1 | ☐ |
| BB-WS-07 | Preflight: Setup, Steam, Workshop files, Publish folder, Published output, Prepare for publish, Ship language, XPak cleanup, Thumbnail, Title, Description, Changelog (UTF-8 byte limits), Gallery, Map zone source, Map source, SZC, Mod zones, Selected zones | `Services/PublishPreflightBuilder.cs` | T1 golden + T3 | ☐ |
| BB-WS-08 | BBCode toolbar (Ctrl+B/I/U) with live preview | `Views/Publish*` | T2 + T3 | ☐ |
| BB-WS-09 | Closing during an upload asks first | `MainWindow.axaml.cs` | T2 | ☐ |

## Updater, tools, shortcuts, palette

| ID | Behaviour | Source | Tier | Status |
|---|---|---|---|---|
| BB-UPD-01 | Latest release of `Blakintosh/blackbird`, SHA-256 digest verified, `.new`/`.old` swap with rollback | `Services/Updater.cs` (shared with Apex) | T1 | ☐ |
| BB-UPD-02 | Self-update only when the exe is in a BO3 `bin` | same | T1 | ☐ |
| BB-UPD-03 | States Idle, Checking, UpToDate, CheckFailed, Downloading, DownloadFailed, Ready, InstallOnClose, Installed, InstallFailed (each with a story) | same | T3 | ☐ |
| BB-UPD-04 | `GSCODE_UPDATE_FEED` test feed | same | T1 | ☐ |
| BB-TOOL-01 | Asset Editor, Radiant (opens the map's `.map`), Apex when present; icons extracted and cached as PNG | `Services/IconExtractorService.cs` | T1 + T3 | ☐ |
| BB-TOOL-02 | Custom tools: "+" picker or drop an `.exe` on the title bar; right-click Rename, Arguments, Remove | `MainWindow.axaml.cs` | T2 + T3 | ☐ |
| BB-TOOL-03 | GSCode Library and BO3 Source Explorer links; VS Code found via PATH + PATHEXT | `MWVM` | T1 | ☐ |
| BB-TOOL-04 | The Setup Doctor chip shows only for tool problems; the empty state owns broken paths | `MWVM` | T3 | ☐ |
| BB-THEME-01 | Themes: Match Windows (Graphite when dark, Light when light), Graphite, Slate, Midnight, Light, from File > Theme. Midnight is new in the port. The C# value `Graphite` maps to the softer Graphite; nobody is migrated to Midnight. | `Services/AppTheme.cs` | T1 + T3 | ☐ |
| BB-KEY-01 | F5 run or build & run (per mode), Ctrl+B build, Ctrl+N new, Ctrl+P focus the project tree's search, Ctrl+K / Ctrl+Shift+P palette, Ctrl+F find, Ctrl+Shift+A Asset Editor, Ctrl+Shift+R Radiant, Ctrl+Shift+U Publish | `MainWindow.OnWindowKeyDown` | T2 | ☐ |
| BB-PAL-01 | About 60 actions plus every project. Scoring: exact, prefix, word start, substring, in order. Detail and keywords match at word starts. | `CommandPaletteDialogViewModel.cs` | T1 golden | ☐ |
| BB-PAL-02 | Only runnable actions listed; only actions that ran are recorded as recents | same | T1 + T2 | ☐ |

## Screen states (each needs a story)

Main: no install · finding projects · choose a project · no maps or mods · idle (map) · idle (mod) · building
(indeterminate) · building (bb-linker %) · completed · completed with errors · failed · cancelled · game running ·
log filtered · log find no match.
Project tree: grouped with columns · search active (groups expanded) · filtered · mod expanded with zone checkboxes ·
switching blocked during build (with the reason) · context menu.
Build controls: Build split menu open (mode checked) · Run split for mods with the run-map picker (with a missing map).
Batch: three projects selected (summary column, Run menu with targets) · batch building 2 of 3 · batch finished with mixed results.
Dialogs: First Run ×4 · Setup Doctor · New map or mod (valid, invalid, busy, error) · Rename · Duplicate ·
Project info · Launch config · Analysis (results, cleaning) · Export2Rust (empty, queue, running) · Updates ×10 ·
Message · Confirm · Publish (draft, preflight blocked, uploading, success, corrupt JSON, pull confirm).
Title bar: drop-to-pin overlay · update chip · Setup Doctor chip.

## Afterwards (not part of parity)

Ideas that come up during the port go here and wait until after cutover.
