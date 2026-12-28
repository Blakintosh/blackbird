# Parity checklist

Every behaviour of the C# Blackbird that the Rust version must keep. **Parity source: `main` (Blackbird 1.0.0) plus the run-map feature from `feat/run-into-map` (f2f7e07).** A row is done when a test proves it; tests carry the ID in snake case
(`bb_build_07_…`). **Source** points at the C# code that defines the behaviour. Paths are under `Blackbird/`, and
`MWVM` is `ViewModels/MainWindowViewModel.cs`.

Status: ☐ not started · ◐ in progress · ☑ done (tested). Tier tells you where the test lives: T1 core, T2 view,
T3 story, T5 manual smoke.

## Boot and process

| ID | Behaviour | Source | Tier | Status |
|---|---|---|---|---|
| BB-BOOT-01 | `SetDefaultDllDirectories(System32 \| UserDirs)` before anything loads. Native deps never resolve from `<BO3>\bin` (DXVK `dxgi.dll`/`d3d11.dll`). | `Program.cs` | T1 + T5 | ☑ |
| BB-BOOT-02 | Finish a previous update: delete `.old` files first thing | `Services/Updater.cs` | T1 | ☑ |
| BB-BOOT-03 | Single instance via the `Local\Blackbird.SingleInstance` mutex. A second launch restores and focuses the first window, then exits. | `Program.cs` | T5 | ☑ |
| BB-BOOT-04 | Crash handling: unhandled → `crash.log` plus one native message box. A UI-thread error shows "That didn't work" and keeps running. | `App.axaml.cs` | T1 | ☑ |
| BB-BOOT-05 | Migrate `%APPDATA%\Typhoon` → `%APPDATA%\Blackbird` without overwriting. Skipped when `BLACKBIRD_DATA_DIR` is set. | `App.axaml.cs` | T1 | ☑ |
| BB-BOOT-06 | Mica only once Windows grants it; otherwise a solid tint | `App.axaml.cs` | T5 | ☑ |
| BB-BOOT-07 | ~~`--software-render` fallback~~ Dropped: DXVK's `dxgi.dll`/`d3d11.dll` crash is prevented at the root by BB-BOOT-01, and GPUI already falls back to Windows' WARP software renderer when no GPU adapter works. Keeping the flag meant vendoring GPUI's Windows backend (decision 16 Oct 2026). | `Program.cs` | — | dropped |
| BB-BOOT-08 | Once a day, after the first frame, Blackbird's updater and the components check run together. Both are gated by `LastUpdateCheckUtc`; components are also gated by `CheckComponentUpdates`. | `App.axaml.cs:92-103` | T1 | ☑ |
| BB-BOOT-09 | Exit: the last edit of every Workshop draft, closed ones waiting for Steam included, is saved first, and if that fails or takes over 5 s Blackbird asks before quitting. Synchronous settings flush, drain the log-write queue for up to 2 s, Steam shutdown, then install on close or relaunch | `App.axaml.cs` | T1 | ☑ |

## Settings

| ID | Behaviour | Source | Tier | Status |
|---|---|---|---|---|
| BB-SET-01 | `settings.json` schema (PascalCase keys, no naming policy): window bounds, paths, last project and type, recents (8), palette recents (8), collapsed groups, cached projects, per-project settings, tool shortcuts, theme, `UseDragon` (default true; missing or null reads true), `LastUpdateCheckUtc`, `CheckComponentUpdates` (default true). The Rust reader also maps the branch-era `UseBbLinker` to `UseDragon` (C# drops it). | `Services/JsonSettingsService.cs:42-44,165-167,255-276` | T1 golden | ☑ |
| BB-SET-02 | Per-project settings: display name, category, favourite, notes, launch config index, dvars per config, build language, step toggles and modes, presets, build mode, checked zones, run options, `QuickLaunchMap`, `LaunchOnline`, last build status/counts/time/duration, `LastPublishPrepTimestamp` | `Models/ProjectSettings.cs` | T1 golden | ☑ |
| BB-SET-03 | Atomic write: temp file, flush, replace, keep `.bak` | `JsonSettingsService.cs` | T1 | ☑ |
| BB-SET-04 | Debounced 400 ms. The snapshot is taken on change and written in the background, ordered by sequence. | same | T1 | ☑ |
| BB-SET-05 | Corrupt file → `.corrupt-<ts>`, restore `.bak`. Locked file → writes blocked for the session, `LoadError` shown. | same | T1 + T3 | ☑ |
| BB-SET-06 | Name-only keys migrate to `type:name` | `MWVM.MigrateNameOnlyProjectKeys` | T1 | ☑ |
| BB-SET-07 | First Rust run reads the C# `settings.json` (v1) and migrates its stringly fields to enums (v2) without data loss | new | T1 golden | ☑ |
| BB-SET-08 | Data files: `logs/<key>_last.log`, `icons/<sha16>.png`, `gdtdb-state.txt`, `updates.log`, `crash.log`. Outside the data folder: the component registry `blackbird.json` (BB-COMP-01/02). | `AppPaths.cs` | T1 | ☑ |
| BB-SET-09 | The window reopens at its saved size and position, and maximized if it closed maximized. The position is only restored where the title bar can still be grabbed (a monitor since unplugged centres it instead). Size and position are saved only while the window is normal, not maximized. The minimum size is 880 × 520. Rust keeps the position in logical pixels where C# kept physical ones, so on a scaled display a position saved by the C# app reopens near, not exactly at, its old place (the grab check still applies). | `MainWindow.axaml.cs:244-275` | T1 + scenario | ☑ |

## Install detection and setup

| ID | Behaviour | Source | Tier | Status |
|---|---|---|---|---|
| BB-INST-01 | Lookup order: saved setting → `TA_GAME_PATH`/`TA_TOOLS_PATH` → exe in `<BO3>\bin` → Steam libraries | `Services/FileSystemService.cs` | T1 golden | ☑ |
| BB-INST-02 | Steam libraries from HKCU `Software\Valve\Steam` plus `libraryfolders.vdf`, `appmanifest_311210`/`455130` `installdir`. **One** registry lookup (the C# code has two that disagree). | same, `MWVM` | T1 golden | ☑ |
| BB-INST-03 | Valid game folder = `BlackOps3.exe`. Valid tools = `bin\linker_modtools.exe` + `radiant_modtools.exe`. | same | T1 | ☑ |
| BB-INST-04 | Game language from appmanifest `UserConfig.language`, Steam → BO3 map (latam→spanish, tchinese→traditionalchinese, …) | same | T1 golden | ☑ |
| BB-INST-05 | Setup Doctor's 11 checks (usermaps and mods optional; Export2Rust is built in, so not checked) | `ViewModels/SetupDoctorViewModel.cs` | T1 + T3 | ☑ |
| BB-INST-06 | First Run states Searching (indicator after 150 ms), Ready, ToolsMissing, NotFound. Stale results dropped. | `ViewModels/FirstRunViewModel.cs` | T2 + T3 | ☑ |

## Projects

| ID | Behaviour | Source | Tier | Status |
|---|---|---|---|---|
| BB-PROJ-01 | Map = `usermaps\<n>\zone_source\<n>.zone`. Mod = `mods\<n>\zone_source\{core,mp,cp,zm}_mod.zone` (at least one). | `FileSystemService.ScanMaps/ScanMods` | T1 golden | ☑ |
| BB-PROJ-02 | The cached list paints first; a background rescan replaces it | `MWVM` | T2 + perf | ☑ |
| BB-PROJ-03 | ~~Folder sizes~~ Dropped: the project tree doesn't show size (decision 15 Oct 2026). Remove the size walk and its cache. | `MWVM` | — | dropped |
| BB-PROJ-04 | Published = any profile or `workshop.json` with a non-zero publisher ID | `MWVM` | T1 | ☑ |
| BB-PROJ-05 | Filters: All, Recent, Favorites, ZM maps (`zm_`), MP maps, Mods, Published, Unpublished, custom categories | `MWVM` | T1 | ☑ |
| BB-PROJ-06 | Grouping Maps, Mods, then the rest A–Z. Favourites first, then display name. Searching expands folded groups. | `MWVM` | T1 + T3 | ☑ |
| BB-PROJ-07 | Search over name, display name, category, published label and notes. 150 ms debounce. Enter picks exact, then prefix, then first. | `MWVM` | T1 + T2 | ☑ |
| BB-PROJ-08 | The project can't be switched during a build. The tree says why. | `MWVM` | T2 | ☑ |
| BB-PROJ-09 | Layout change (CLAUDE.md "Where things go"): the project tree replaces the picker popover. Columns show Workshop state and last result. Folder sizes are no longer shown anywhere, so BB-PROJ-03 is dropped. Mod zone checkboxes replace the "Zones N of M" menu and write the same `checked zones` setting. | new | T2 + T3 | ☑ |

## Build

| ID | Behaviour | Source | Tier | Status |
|---|---|---|---|---|
| BB-BUILD-01 | Compile: `cod2map64 -platform pc [-onlyents \| -navmesh -navvolume] -loadFrom <map_source\zm\x.map> <share\raw\maps\zm\x.d3dbsp>` | `MWVM.BuildCommandList` | T1 golden | ☑ |
| BB-BUILD-02 | Light: `radiant_modtools -ledSilent +low\|+medium\|+high +localprobes +forceclean +recompute <map>` | same | T1 golden | ☑ |
| BB-BUILD-03 | Link: `linker_modtools`. Mods link each ticked zone with `-fs_game <mod>`. | `MWVM.AddLinkCommands` | T1 golden | ☑ |
| BB-BUILD-04 | Languages: one `-language` per language, or all 12. "Default" = game language for Dev, all for Ship. | same | T1 golden | ☑ |
| BB-BUILD-05 | Every link, Dragon or stock, is one command: `<-language …> [-fs_game m] -modsource <zone>`. No `-skiploc` / `-spawnedchild -localized` split on main. | `MWVM.AddLinkCommands` ~3319-3430 | T1 golden | ☑ |
| BB-BUILD-06 | `gdtdb /update` first, gated by SHA-256 over GDT and deffile inputs plus the `gdt.db`/WAL fingerprint | `Services/GdtDbGate` | T1 | ☑ |
| BB-BUILD-07 | ~~Link stamps~~ Dropped: `LinkStamp.cs` was removed on main (1239fa1); Dragon skips unchanged work itself. | — | — | dropped |
| BB-BUILD-08 | Dragon is found from `BLACKBIRD_DRAGON`, else `<tools>\bin\dragon.exe`. The linker is chosen beside the Link step ("Linker for all projects": Stock linker, Dragon) or from the palette. Dragon is disabled with `MissingReason` when it is missing, and chosen only when installed and `UseDragon` is on. Dragon is looked for again on window activation and before each build. A Dragon step gets `TA_GAME_PATH`, `TA_TOOLS_PATH` (trailing `\`) and `BBL_REAL_BUILD=1`. | `Services/DragonLinker.cs:124-142`, `MWVM.RefreshDragon`, `PlanBuildAsync` | T1 | ☑ |
| BB-CRU-01 | Crucible (`<tools>\bin\hexagon.exe`, or `BLACKBIRD_CRUCIBLE`) can compile maps in place of cod2map64. It is chosen beside the Compile step ("Compiler for all projects") or from the palette, saved as `UseCrucible`, off by default. It is offered only where it is installed or already chosen. | new | T1 + T2 (`crucible.chase`) | ☑ |
| BB-CRU-02 | It answers `--hx-capabilities`. When it lists `progress`, compiles get `--hx-progress <pipe>` and the status line shows its stages. A Crucible that stops says so in the log and how to go back to cod2map64. | new | T1 + T2 (`crucible.chase`) | ☑ |
| BB-BUILD-09 | Dragon exit codes: `0x0BB10001` (unsupported) and `0x0BB10002` (internal) insert the stock linker as the next step, unless the project has a stock-carry marker, in which case the build fails with `CarryFailureMessage`. `0x0BB10003` (stock carry) always fails. `0x0BB10004` (outputs held) is Dragon's own failed build and never falls back. | `DragonLinker.AfterStep:301`, `BuildService.cs:182-203` | T1 | ☑ |
| BB-BUILD-10 | `-progress \\.\pipe\blackbird-link-…` JSON lines (`run`, `zone`, `progress`, `end`), passed only when supported. The usage-text probe is cached per (path, mtime) and `-capabilities` per (path, size, mtime). | `DragonLinker.SupportsAsync:351`, `Probe:235` | T1 | ☑ |
| BB-BUILD-11 | Output flushed every 150 ms. Pipes drain for up to 1.5 s after exit. | `BuildService.cs` | T1 | ☑ |
| BB-BUILD-12 | Cancel kills the whole process tree (job object) | same | T1 | ☑ |
| BB-BUILD-13 | Outcome rules: non-zero exit after a final `done: XmY.Zs` line = completed with errors; exit 0 with any `^1` line = completed with errors | same | T1 golden | ☑ |
| BB-BUILD-14 | "After build": Stop, Run the game, Run the game even with errors. Errors block the run unless ignoring. With no step ticked Build says what to tick and never launches; F5 runs, except when Link is ticked with no zone. While the game is up the button says "Build only", and that build never starts it, whenever the game closes. Unticking Run after build during a build withdraws its launch. While a build runs or is planned, Run's place holds Cancel. | `MWVM` | T1 | ☑ |
| BB-BUILD-15 | The result is saved against the project the build started on, even if the user switched after | `MWVM` | T1 | ☑ |
| BB-BUILD-16 | Presets: named step sets, plus "All steps" and "Custom" | `MWVM` | T1 + T3 | ☑ |
| BB-BUILD-17 | The status line shows Dragon's progress: percent, stage, asset counts, zone and language, ETA, elapsed. | `MWVM` | T3 | ☑ |
| BB-BUILD-18 | ~~Umbra patch~~ Dropped: `LinkerUmbraPatch.cs` was removed on main (1239fa1). | — | — | dropped |
| BB-BUILD-19 | New. A Dragon link ends with its build-info flags (`bb-linker/docs/buildinfo.md`): `-debug -env dev` for the Dev launch config, `-release -env ship` for Ship and Prepare for publish. The stock linker and the stock fallback never get them. | new | T1 | ☑ |

## Batch builds

New in the Rust port. This restores parity with the official launcher, which builds every checked map and mod zone in
turn (`mlMainWindow::OnEditBuild`, `SearchCheckedItems`). Blackbird uses standard multi-select instead of checkboxes on
projects, because zone checkboxes already mean "which zones of this mod".

| ID | Behaviour | Source | Tier | Status |
|---|---|---|---|---|
| BB-BATCH-01 | Ctrl-click toggles a project in the selection. Shift-click and Shift+↑↓ extend a range, Ctrl+A selects every visible project. Plain click or arrows go back to a single project. Group headers and zone rows are never selected. | new; official `OnEditBuild` | T2 | ☑ |
| BB-BATCH-02 | With one project selected, everything behaves as before. With N > 1, the steps column turns into a read-only summary: one line per project with the steps it will run from its own saved settings (steps, modes, preset, ticked zones, language). The column says "Each project builds with its own saved steps. Select one project to change them." | new | T2 + T3 | ☑ |
| BB-BATCH-03 | The Build button counts what will build: "Build 3", "Build 1 & run", and the heading says how many are skipped. Projects it leaves out are listed first with the reason. All three modes stay available. Build & run (and ignoring errors) builds the whole batch, then runs the current run target (BB-GAME-08). Without "ignoring errors", the run happens only if every project in the batch built without errors; when it doesn't, the summary ends "Game not started". A run target that is a mod with Link on and no zone ticked blocks Build & run, not Build. | new | T1 + T2 | ☑ |
| BB-BATCH-04 | Run stays enabled with a multi-selection. Its split menu lists the run targets the selection allows (BB-GAME-08), and the main half runs the checked one. Launch config applies to whichever target runs. | new | T2 + T3 | ☑ |
| BB-BATCH-05 | Projects build in tree order, one after another, each through its own `BuildPlan`. The gdtdb gate and link stamps apply per project. A project that ends with errors or fails doesn't stop the batch. Cancel stops the current project and marks the rest "Not built". | new | T1 | ☑ |
| BB-BATCH-06 | Each project's result and log are saved against that project (BB-BUILD-15 per item). The tree's "Last build" cell updates as each one finishes, and queued projects show "Queued". | new | T1 + T2 | ☑ |
| BB-BATCH-07 | The batch log shows one section per project, with a header line "1 of 3 · zm_castle_redux". Error and warning chips and Find work across the whole batch. Selecting a single project afterwards shows only its own saved log. | new | T2 + T3 | ☑ |
| BB-BATCH-08 | The status line reads "Building 2 of 3 · zm_cascade · …" with that project's Dragon progress. When the batch ends, it summarises: "Built 3 projects · 2 succeeded · 1 with errors". | new | T3 | ☑ |
| BB-BATCH-09 | The selection is locked during a batch, extending BB-PROJ-08, and the tree says why. The selection itself is saved in settings and restored on launch. | new | T2 | ☑ |

## Dragon and stock carry

| ID | Behaviour | Source | Tier | Status |
|---|---|---|---|---|
| BB-DRAG-01 | Every link log names its linker. Dragon: `^4Dragon <ver> (dev build: <path>, <commit[..9]>, built <date>)`, falling back to the exe's write time as `d MMM yyyy HH:mm`. Stock: `[launcher] Linking with the stock linker (linker_modtools.exe).` plus "Dragon is installed, but Tools > Link with Dragon is off." or "Prepare for publish always links with it." | `DragonLinker.Header/StockHeader`, `BuildService.cs:61-65` | T1 golden | ☑ |
| BB-DRAG-02 | Stock-carry marker `<project>\zone_source\<zone>.stockcarry.json` counts when `carried` is a non-empty array or `sound_aliases` > 0; an unreadable marker still counts. Sound-only (no assets, ≥ 1 alias) changes the wording and the hint. | `DragonLinker.StockDependencyOf:73` | T1 | ☑ |
| BB-DRAG-03 | A carry project is never linked silently with the stock linker. With Dragon off or missing, Build asks "Link without Dragon?" (button "Link with stock linker anyway"). Declining sets "Build not started. This map needs Dragon for its stock assets."; accepting links with stock and a `^3` warning header. | `MWVM.PlanBuildAsync` ~2895-2927 | T1 + T3 | ☑ |
| BB-DRAG-04 | Prepare for publish links with the stock linker, unless the project is a carry project and Dragon is in use. | `MWVM.AddLinkCommands` | T1 | ☑ |
| BB-DRAG-05 | `-capabilities` JSON: `version`, `capabilities[]` (`stock-carry`, `stock-sound`), `commit`, `build_date`/`built`, `carry_contract` (expected 1). | `DragonLinker.ReadCapabilities:253` | T1 | ☑ |
| BB-DRAG-06 | Each link outcome (`linker` dragon/stock, `fell_back`, `exit`, `ran`, `time`) is recorded in the component registry. | `ComponentRegistry.RecordBuildAsync` | T1 | ☑ |

## Components and component updates

| ID | Behaviour | Source | Tier | Status |
|---|---|---|---|---|
| BB-COMP-01 | Registry root `%LOCALAPPDATA%\BO3ModTools` (or `<BLACKBIRD_DATA_DIR>\BO3ModTools`). Install hash: FNV-1a 64 over the lower-cased canonical install path (`GetFinalPathNameByHandle`, `\\?\` stripped, `/`→`\`, trailing `\` trimmed), formatted `x16`. | `ComponentRegistry.cs:61-118` | T1 golden | ☑ |
| BB-COMP-02 | `blackbird.json`: `id, version, path, use_dragon, dragon_path, dragon_effective, dragon_version, dragon_dev_build, written_at, last_builds{}` (≤ 100 projects, newest first), written via temp + move, best effort; rewritten on the Dragon toggle and after a component install. | `ComponentRegistry.cs:125-249` | T1 golden | ☑ |
| BB-COMP-03 | Tools > "Components…" (palette `components`) scans off the UI thread and opens a modal: Blackbird, Apex, Dragon, Stock Library, Ultrasound, Radiant integration, each Ready / Attention / Missing with state text, detail and a "Get …" link. A second open while one is opening is ignored. | `ComponentScanner.Scan`, `MainWindow.axaml.cs:1708` | T1 + T3 | ☑ |
| BB-COMP-04 | Detection: Apex `bin\Apex.exe` or an `asseteditor_modtools.exe` whose product name contains "Apex"; Stock Library `bin\stocklib\stocklib.exe` or the registry path, plus `stock.db`; Ultrasound `sound\snd_convert.exe` whose product name contains "Ultrasound" (or registry path, not Treyarch/Activision); Radiant `bin\plugins\RadiantPlugins.dll` + `StockLibrary\StockLibrary.dll`. | `ComponentScanner.cs`, `ComponentUpdates.IsInstalled:379` | T1 | ☑ |
| BB-COMP-05 | "Use directly" banner from `stocklib status --install <BO3> --json` (`verdicts.use_directly.{ok,reason,fix}`, 15 s timeout), else the local rules (missing Dragon, contract mismatch, no carry, no stocklib, no index, switch off, dev build). | `ComponentScanner.cs:54-122` | T1 + T3 | ☑ |
| BB-COMP-06 | Specs. Dragon: `Blakintosh/dragon-releases`, `bin/dragon.exe`, check `-check-update -json`, verify `-capabilities`→`version`, process `dragon`. Stock Library: `Blakintosh/stocklib-releases`, `bin/stocklib/stocklib.exe` + plugin `.dll`/`.ini` (only if `RadiantPlugins.dll` exists; `.ini` kept if present), check/verify `update-check --json`→`current`, processes `stocklib`, `radiant_modtools`. Ultrasound: `Blakintosh/ultrasound`, `sound/snd_convert.exe` + `sound/libFLAC.dll`, check `--check-update --json`, verify `--capabilities`. | `ComponentUpdates.cs:46-78` | T1 golden | ☑ |
| BB-COMP-07 | Check contract: first `{…}` printed (`current, latest, update_available, url, bundle_url, digest (sha256:hex), notes, error`; legacy `.zip` in `url` = bundle). Fallback feed `GSCODE_UPDATE_FEED` (`{id}`) or GitHub latest, asset `<id>-X.Y.Z-win-x64.zip`. No digest, no update. Semver compare. Notes: first 3 lines, Markdown and `#` stripped. Timeouts 20 s CLI, 15 s feed. | `ComponentUpdates.ParseCheck:468`, `FetchRelease`, `Preview` | T1 golden | ☑ |
| BB-COMP-08 | Downloads to `%TEMP%\gscode-updates\<install hash>\<id>\`, https/loopback/file only, SHA-256 must match, zip relative paths only and must contain the exe; a cached download with the right digest is reused. Unlike C#, the install checks the digest again on the locked file it unpacks, and downloads it again when it changed or is gone. | `ComponentUpdates.DownloadAsync:662` | T1 | ☑ |
| BB-COMP-09 | Install: only over the program that was checked (its SHA-256); only spec files written as `.new`; private backup of each replaced file in `…\<id>\backup\`; swap `target→.old`, `.new→target`; delete `updates\<id>.json`; verify the new exe starts and reports the latest version; roll back from the backup on failure. Unlike C#, a journal holds the SHA-256 of each old and new file, so an unfinished install is undone later, and a file changed since is left alone and reported; clean leftovers before each check, holding the tools lease and only for this install. | `ComponentUpdates.Install:905`, `RollBack`, `CleanLeftovers` | T1 | ☑ |
| BB-COMP-10 | Never during a build, Prepare for publish or an upload, or while `dragon`, `stocklib`, `snd_convert` or Radiant runs from this install: phase Waiting, watcher polls every 2 s (6 s while Ready) and installs once free; keeps running after a partial install. | `ComponentUpdates.WatchAsync:818`, `MWVM.ToolsBusyReason:1139` | T1 | ☑ |
| BB-COMP-11 | Title-bar component update chip (separate from Blackbird's own): phases Idle, Checking, Downloading, Ready, Waiting, Installing, Installed, Failed; texts "Downloading…", "<Name> update" / "N component updates", "Update waiting", "Installing…", "Components updated", "Update failed"; flyout with notes and "Release notes" (https only), Install / "Install when free" / "Try again" and Later / "Don't wait" / "Close". Later hides until the next check; closing acknowledges Installed. | `ComponentUpdates.cs:215-280`, `MainWindow.axaml:141-158` | T2 + T3 | ☑ |
| BB-COMP-12 | Help > Updates checkbox "Update Dragon, Stock Library and Ultrasound" bound to `CheckComponentUpdates` (menu stays open). It only affects the automatic check; Check now and palette `check-updates` always include components. | `MainWindow.axaml:102-105`, `MainWindow.axaml.cs:1003-1046` | T2 | ☑ |
| BB-COMP-13 | Components rows show update badges ("X available · you have Y", "Downloading… N%", "Installing…", "Updated to X", error) and a per-row Update when downloaded, Try again when its download failed, off with a reason while it has to wait; Get hidden while an update shows; dialog "Check for updates" with its status line. | `ComponentsDialogViewModel.cs`, `ComponentRow.cs` | T2 + T3 | ☑ |
| BB-COMP-14 | After an install, Dragon is looked for again, `blackbird.json` rewritten, and the detail reads "Blackbird uses the new version from the next build." | `MWVM:1157+` | T1 | ☑ |
| BB-COMP-15 | `BO3MT_UPDATES_MANAGED_BY=blackbird` on every build, link, gdtdb and Export2Rust convert process. | `ManagedUpdates.cs`, `BuildService.cs:86`, `Export2RustDialogViewModel.cs:301` | T1 | ☑ |
| BB-COMP-16 | Component log lines go to `updates.log` as `[yyyy-MM-dd HH:mm:ss] Components: …`. | `ComponentUpdates.Log`, `AppUpdates.cs:24` | T1 | ☑ |

## Run map (f2f7e07)

| ID | Behaviour | Source | Tier | Status |
|---|---|---|---|---|
| BB-RUNMAP-01 | For a mod, Run is a split button; the map half shows "Main menu" or the code name, tooltip "Runs in X (Title). Pick another map." or "Runs at the main menu…"; Run's tooltip "Run the game at the main menu / in X (F5)". | f2f7e07 `MWVM`, `MainWindow.axaml` | T2 + T3 | ☑ |
| BB-RUNMAP-02 | Picker, rebuilt on open: "Main menu" ("Loads the mod, no map"), then **Your maps** in the mod's modes (built: "Built d MMM"; unbuilt: "Not built", disabled, "Build this map once to run it."), then one group per mode ("Zombies", "Multiplayer") of built-ins minus `zm_levelcommon`; sorted by title else code name, case-insensitive; titles from `RunMaps.Titles`. | `RunMapPickerViewModel.cs`, `RunMaps.cs` | T1 golden + T3 | ☑ |
| BB-RUNMAP-03 | Mode inference: `scripts\zm`/`scripts\mp`, `zm_`/`mp_` zone names, or `scripts/zm/` text in the first 64 KB of a zone; none or both means both, Zombies first. Footer "<Mode> maps · type to search every mode" or "Type to search maps". | `RunMaps.ModesOf` | T1 | ☑ |
| BB-RUNMAP-04 | Search on code name or title substring; Main menu when "main menu" contains the query; other modes only while searching ("<Mode> · other mode"); an unlisted `^(zm\|mp)_[a-z0-9_]+$` adds "Use <name>" (enabled if it exists); no matches: "No map matches \"q\". Map names start with zm_ or mp_."; Enter picks the first selectable match, Down enters the list, headers and disabled rows can't be committed. | same + `MainWindow.axaml.cs` | T1 + T2 | ☑ |
| BB-RUNMAP-05 | Stored in `ProjectSettings.QuickLaunchMap` ("" = main menu; maps always ""); a map rename rewrites references; Duplicate copies it; run command `+set fs_game <mod> [+devmap <map>]`. | f2f7e07 `MWVM` | T1 golden | ☑ |
| BB-RUNMAP-06 | `RunMaps.Exists`: built-ins, then `usermaps\<n>`, then `<game>\zone\<n>.ff`; checked on mod switch, pick and rescan. Missing: warning glyph on the map half, Run and Build & run disabled with "<map> wasn't found. Pick another map to run.", never falls back. | f2f7e07 `MWVM` | T1 + T3 | ☑ |
| BB-RUNMAP-07 | Palette "Run in map…" (`run-in-map`, mods only) opens the picker. | f2f7e07 `MainWindow.axaml.cs` | T2 | ☑ |

## Log

| ID | Behaviour | Source | Tier | Status |
|---|---|---|---|---|
| BB-LOG-01 | `^0`–`^9` stripped. `^1`–`^7` → colours 1–7. `^0`, `^8`, `^9` reset. | `Models/BuildLogCodes.cs` | T1 golden | ☑ |
| BB-LOG-02 | Error = line contains `^1`. Warning = `^3` and no `^1`. | same | T1 | ☑ |
| BB-LOG-03 | Constant cost per append. Partial lines held back. | `ViewModels/BuildLog.cs` | T1 + perf slope | ☑ |
| BB-LOG-04 | Error and warning chips toggle filters | `Views/ColoredLogView` | T2 | ☑ |
| BB-LOG-05 | Find: 150 ms debounce, "N of M lines". Matches are marked, and scrolled to sideways. Esc resets find and filters. Ctrl+F only focuses. | same | T2 | ☑ |
| BB-LOG-06 | Follows the tail only while scrolled to the bottom. The keyboard reads it too: a Tab stop with arrows, Home, End and pages, which pass over a filtered batch's headings. Expanding it and coming back keeps the line that was read | same | T2 | ☑ |
| BB-LOG-07 | Copy log, errors or warnings; Export (save picker); Clear (confirm, deletes the file and the stored result) | same | T2 | ☑ |
| BB-LOG-08 | Per-project saved log loads off the UI thread; switching shows it within 50 ms | `MWVM` | perf | ☑ |

## Game

| ID | Behaviour | Source | Tier | Status |
|---|---|---|---|---|
| BB-GAME-01 | Offline: `BlackOps3.exe [dvars] +set fs_game X [+devmap X] [run options]`, cwd = game folder | `MWVM.LaunchGameCommand` | T1 golden | ☑ |
| BB-GAME-02 | Online: `steam.exe -applaunch 311210 …`, then find the game process (by start time, within 90 s), looking once a second as C# does. (Waiting on process creation instead would need WMI or ETW, a COM dependency or admin rights, to save under a second on a launch that takes 10–30 s.) | `MWVM.TrackSteamLaunchAsync` | T1 | ☑ |
| BB-GAME-03 | Close kills the tree. Close pressed before Steam started the game kills it when it appears. | same | T1 | ☑ |
| BB-GAME-04 | A mod's run map must exist: built-in, a `usermaps\<n>` folder, or `<game>\zone\<n>.ff` (see BB-RUNMAP-06). | `Models/RunMaps.cs` (f2f7e07) | T1 + T3 | ☑ |
| BB-GAME-05 | Run options use quote-aware splitting | `MWVM` | T1 | ☑ |
| BB-GAME-06 | Dvars: Dev/Ship presets from the embedded zip catalogue. False bools and int 0 omitted. `isCmd` → `+name value`. | `Data/*.zip`, `Dvar.cs` | T1 golden | ☑ |
| BB-GAME-07 | A mod's Run carries its map, picked from a searchable map picker: see BB-RUNMAP-01..07. | f2f7e07 | — | see RUNMAP |
| BB-GAME-08 | Run targets, built from the selection: **a map on its own**; **a map with a mod** (`+set fs_game <mod> +devmap <map>`, e.g. `+set fs_game castle_weapons +devmap zm_castle_redux`); or **a mod on its saved run map** (BB-GAME-07). One map selected: the map alone is the default, and the menu offers it with each selected mod. One mod selected: the existing run-map picker. Several selected: every map, every map × mod pair, and every mod on its run map, grouped as "Map with a mod", "Map only" and "Mod on its run map". The checked target is saved per selection and becomes the default next time. A target whose map is missing is listed with the warning and can't be run. A build that will run the game takes its target, run map and launch config when it starts; they are locked until it ends. | new (user request 16 Oct 2026) | T1 golden + T2 + T3 | ☑ |

## Project operations

| ID | Behaviour | Source | Tier | Status |
|---|---|---|---|---|
| BB-OPS-01 | New map from `rex\templates\<T>\usermaps\template`: replace whole-word `template`, regenerate `guid`s, keep encoding, refuse to overwrite, roll back on failure | `Services/TemplateService.cs` | T1 golden | ☑ |
| BB-OPS-02 | New mod: chosen zones, with a fallback zone header when the template is missing | same | T1 | ☑ |
| BB-OPS-03 | Name rules: `^[a-z][a-z0-9_]*$`, ≤ 64, maps need `zm_`/`mp_` per template, reserved built-ins, unique | `Models/ProjectNameRules.cs` | T1 property | ☑ |
| BB-OPS-04 | Rename: token replacement in text-like files and names (case-only via a temp name), moves `map_source\<pfx>\<n>.map` after a conflict check, keeps Workshop identity, updates profiles, reports partial renames | `MWVM` ~2152–2660 | T1 golden | ☑ |
| BB-OPS-05 | Duplicate: skips `.xpak`, `.log`, the profiles file and `workshop_media`; resets Workshop identity | same | T1 golden | ☑ |
| BB-OPS-06 | Delete and Clean XPaks → Recycle Bin, no confirmation. A declined permanent-delete warning = nothing deleted. | `RecycleBin` | T5 | ☑ |
| BB-OPS-07 | Analyze: zone includes, script/asset refs, `#using`, map source, generated XPaks, duplicate GDT assets (legacy and JSON); clean identical later duplicates via the Recycle Bin, keeping line endings; open in VS Code `--goto` | `Services/ProjectAnalysisService.cs` | T1 golden + T3 | ☑ |
| BB-OPS-08 | Export2Rust: modeless, single instance, job queue, drag-drop, stop; the converter is built in (`bb-export2rust`, byte-identical to export2rust.exe) | `Views/Export2Rust*` | T2 + T3 | ☑ |
| BB-OPS-09 | One text-extension list and one safe-filename function (the C# code has two of each) | `TemplateService`, `MWVM` | T1 | ☑ |

## Workshop

| ID | Behaviour | Source | Tier | Status |
|---|---|---|---|---|
| BB-WS-01 | Steam starts lazily as app 455130 from `bin\steam\steam_api64.dll` | `Services/SteamWorkshopService.cs` | T5 | ☑ |
| BB-WS-02 | Create item keyed by `projectKey\|profileId`, survives a timeout, and a retry reuses the item | same | T1 (FakeSteam) | ☑ |
| BB-WS-03 | Update sets all fields, replaces only the image previews Steam has at that moment (keeps videos), 30-minute timeout, progress by stage. After a cancel or timeout the files and the item stay taken until Steam answers, and draft edits wait for it too. What goes up, and the version its ID and cleared changelog go to, are fixed when Publish is confirmed; the form is locked until the upload ends. "Published" stands until the next edit, pull or version change | same | T1 + T5 | ☑ |
| BB-WS-04 | Pull from Workshop: images over HTTP, no overwrite, identical files reused, so a second pull changes nothing. Sync diff when the dialog opens, and for each version as it comes into the form. | `MainWindow.axaml.cs` 1839–2730 | T1 + T3 | ☑ |
| BB-WS-05 | Profiles ("Workshop versions") in `workshop.profiles.json` + `workshop_media` beside `zone`; legacy copies in `zone` migrated (an image leaves `zone` only once both files name its copy), and the upload uses where they went. `workshop.json` is the active version: when it is the newer file, as after another tool writes it alone, that version is what it says. A save never replaces a change made outside Publish: it asks whose to keep. Closing Publish, or a fix that leaves it, waits for the save and asks if it fails | `Services/WorkshopFiles.cs` | T1 golden | ☑ |
| BB-WS-06 | `PrepareZoneForUpload` moves Blackbird's files out of `zone`. Corrupt or unreadable files block every write, and Publish says so instead of opening. | same | T1 | ☑ |
| BB-WS-07 | Preflight: Setup, Steam, Workshop files, Publish folder, Published output, Prepare for publish, Ship language, XPak cleanup, Thumbnail, Title, Description, Changelog (UTF-8 byte limits), Gallery, Map zone source, Map source, SZC, Mod zones, Selected zones. Images are read again at Publish | `Services/PublishPreflightBuilder.cs` | T1 golden + T3 | ☑ |
| BB-WS-08 | BBCode toolbar (Ctrl+B/I/U) with live preview | `Views/Publish*` | T2 + T3 | ☑ |
| BB-WS-09 | Closing during an upload asks first. An upload that ends first takes the question away | `MainWindow.axaml.cs` | T2 | ☑ |

## Updater, tools, shortcuts, palette

| ID | Behaviour | Source | Tier | Status |
|---|---|---|---|---|
| BB-UPD-01 | Latest release of `Blakintosh/blackbird`, SHA-256 digest verified, `.new`/`.old` swap with rollback | `Services/Updater.cs` (shared with Apex) | T1 | ☑ |
| BB-UPD-02 | Self-update only when the exe is in a BO3 `bin` | same | T1 | ☑ |
| BB-UPD-03 | States Idle, Checking, UpToDate, CheckFailed, Downloading, DownloadFailed, Ready, InstallOnClose, Installed, InstallFailed (each with a story) | same | T3 | ☑ |
| BB-UPD-04 | `GSCODE_UPDATE_FEED` test feed | same | T1 | ☑ |
| BB-TOOL-01 | Asset Editor, Radiant (opens the map's `.map`), Apex when present; icons extracted and cached as PNG | `Services/IconExtractorService.cs` | T1 + T3 | ☑ |
| BB-TOOL-02 | Custom tools: "+" picker or drop an `.exe` on the title bar; right-click Rename, Arguments, Remove | `MainWindow.axaml.cs` | T2 + T3 | ☑ |
| BB-TOOL-03 | GSCode Library link (BO3 Source Explorer dropped); VS Code found via PATH + PATHEXT | `MWVM` | T1 | ☑ |
| BB-TOOL-04 | The Setup Doctor chip shows only for tool problems; the empty state owns broken paths | `MWVM` | T3 | ☑ |
| BB-THEME-01 | Themes: Match Windows (Graphite when dark, Light when light), Graphite, Slate, Midnight, Treyarch, Treyarch Light and Light from File > Theme. An explicit selection syncs with Apex, including Match Windows. Midnight is new in the port. The C# value `Graphite` maps to the softer Graphite; nobody is migrated to Midnight. | `Services/AppTheme.cs` | T1 + T3 | ☑ |
| BB-KEY-01 | F5 run or build & run (per mode), Ctrl+B build, Ctrl+N new, Ctrl+P focus the project tree's search, Ctrl+K / Ctrl+Shift+P palette, Ctrl+F find, Ctrl+Shift+A Asset Editor, Ctrl+Shift+R Radiant, Ctrl+Shift+U Publish | `MainWindow.OnWindowKeyDown` | T2 | ☑ |
| BB-PAL-01 | About 60 actions plus every project. Scoring: exact, prefix, word start, substring, in order. Detail and keywords match at word starts. | `CommandPaletteDialogViewModel.cs` | T1 golden | ☑ |
| BB-PAL-02 | Only runnable actions listed (one answer, `Workbench::blocked`, for the palette, the menus, the toolbar and the shortcuts, which give the reason); only actions that ran are recorded as recents. Delete project and Clean XPaks wait to be searched for, and name their project | same | T1 + T2 | ☑ |

## Windows conventions

What any Windows app does, whether or not the C# app spelled it out. Missed by the feature-derived rows above until
16 Oct 2026. A row is done when the scenario named in **Evidence** passes in `chase check` (run from `rust/`; see `rust/chase.toml`) (or, for a row
marked manual, when it's been tried by hand on a real desktop).

| ID | Convention | Evidence | Status |
|---|---|---|---|
| BB-WIN-01 | Menu bar: one menu open at a time; pointing at a neighbour while one is open opens it; clicking the open menu's name, Escape, a click elsewhere or choosing an item closes it and returns focus | `menus.chase` | ☑ |
| BB-WIN-02 | Menu bar keyboard: Left/Right move between open menus; Alt+F, Alt+E, Alt+T, Alt+H open File, Edit, Tools, Help; F10 opens the first menu | `menu-keys.chase` | ☑ |
| BB-WIN-03 | Menu items show their shortcut beside the label (Ctrl+N, Ctrl+K, Alt+F4…), as the C# menus did | `menu-keys.chase`, and the screen frames (`scenarios/golden`) | ☑ |
| BB-WIN-04 | Tab and Shift+Tab reach every enabled control in reading order, the steps column's menus included, with a visible focus ring; Enter or Space activates a focused button; disabled controls are skipped; a control out of sight is scrolled into view | `focus.chase` | ☑ |
| BB-WIN-05 | Every control has an accessible name; icon-only buttons are named by their tooltip | `focus.chase` | ☑ |
| BB-WIN-06 | Lists: ↑/↓ move, Home/End jump to the first and last row, Page Up/Page Down move by a page; the project tree is one tab stop with every heading, project and zone in it, and Space ticks the one it is on; ↓ in the filter box goes to the projects | `tree-keys.chase` | ☑ |
| BB-WIN-07 | Context menus open with a right-click, Shift+F10 or the Menu key on the selected row | `tree-keys.chase` | ☑ |
| BB-WIN-08 | Escape closes the open dialog, menu or palette; Enter runs a dialog's default action | `dialogs.chase` | ☑ |
| BB-WIN-09 | Scrolling lists show a vertical scrollbar while their rows overflow, and the wheel scrolls the list under the pointer | `scrollbars.chase` | ☑ |
| BB-WIN-10 | Splitters can be caught a few pixels either side of their line | `split.chase` | ☑ |
| BB-WIN-11 | The exe, taskbar button, Alt+Tab and title bar show the app's icon | manual (the exe's icon is checked by extracting it) | ☑ |
| BB-WIN-12 | The window reopens where it was (BB-SET-09) | `window.sh` (moves the real window with `chase window`), `bb_set_09_*` | ☑ |
| BB-WIN-13 | Double-clicking the title bar maximizes and restores; dragging it to an edge snaps; hovering Maximize offers Snap layouts (Windows 11) | manual | ☐ |
| BB-WIN-14 | Text fields: Ctrl+A, Ctrl+C/X/V, Ctrl+Z, Home/End and Shift+arrows behave as in any Windows field; Escape clears a search box, then goes on to close what's open | `fields.chase` (copy and paste by hand: scripting them would overwrite the clipboard) | ☑ |
| BB-WIN-15 | Display scaling at 150% and 200% stays sharp and laid out | manual | ☐ |

## Screen states (each needs a story)

Main: no install · finding projects · choose a project · no maps or mods · idle (map) · idle (mod) · building
(indeterminate) · building (Dragon %) · completed · completed with errors · failed · cancelled · game running ·
log filtered · log find no match.
Project tree: grouped with columns · search active (groups expanded) · filtered · mod expanded with zone checkboxes ·
switching blocked during build (with the reason) · context menu.
Build controls: Build split menu open (mode checked) · Run split for mods with the run-map picker (with a missing map).
Batch: three projects selected (summary column, Run menu with targets) · batch building 2 of 3 · batch finished with mixed results.
Dialogs: First Run ×4 · Setup Doctor · New map or mod (valid, invalid, busy, error) · Rename · Duplicate ·
Project info · Launch config · Analysis (results, cleaning) · Export2Rust (empty, queue, running) · Updates ×10 ·
Message · Confirm · Publish (draft, preflight blocked, uploading, success, corrupt JSON, pull confirm).
Title bar: drop-to-pin overlay · update chip · Setup Doctor chip · component update chip (each phase).
Components: all ready · missing items · update available · downloading · waiting · failed · Use directly off.
Dialogs (Dragon): Link without Dragon?

## Afterwards (not part of parity)

Ideas that come up during the port go here and wait until after cutover.
