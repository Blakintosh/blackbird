# Titanium: the design system

Titanium is the shared design system for Blackbird and Apex. It is a Rust crate on top of GPUI and GPUI Kit, and it
works the way shadcn/ui does:
- **Tokens:** a small set of design values is the only source of colour, space, type and shape.
- **Ownership:** components are source we own and read, not a black box.
- **Rules as code:** the rules about using them are written as types and lints, not left to taste.

App code composes Titanium and nothing else. If a screen can't be built from Titanium, the fix is a new Titanium
component or variant, never local styling.

## Identity

**Machined, quiet, exact.** These are instruments for people who spend hours in them building maps and weapons. The
interface should feel like a well-made tool: dense without crowding, calm until something needs attention, and fast
under the hand.

| Trait | What it means in practice |
|---|---|
| Matte and soft | Surfaces separate by gentle tone steps and 1 px hairlines. Dark themes sit at 22–31% lightness, never near-black, and intents are desaturated so nothing glares on a long session. Shadows only on things that float above the window (menus, dialogs, toasts). No gradients and no glass, except the Mica window backdrop. |
| One colour, one meaning | Teal = primary action, focus and selection. Amber = changed or warning. Rose = problem or destructive. Green = succeeded. Neutral = everything else. A hue never decorates. |
| Data is mono | Paths, asset names, log output, numbers in tables and dvars use IBM Plex Mono with tabular figures. Prose and labels use Segoe UI Variable. Titles use Sora. |
| Quiet chrome, loud state | Toolbars and headers recede (muted text, ghost buttons). State that matters (building, errors, the game running) gets the only colour on screen. |
| Dense, then generous | Tool surfaces use the default 28 px control height and 4 px rhythm. Dialogs and empty states breathe (24 px padding, 20 px titles). |
| Instant | No motion on content. Overlays fade and slide 4 px in 120 ms ease-out and leave in 80 ms. Everything else changes on the next frame. |

There are four fixed themes, shared by Blackbird and Apex: **Graphite** (soft neutral dark, the default dark),
**Slate** (soft blue dark), **Midnight** (the high-contrast dark: near-black surfaces and saturated intents, for
those who want it) and **Light**. By default the app follows Windows, using Graphite when dark and Light when light.
There is no theme editor and no fifth theme.

## Tokens

Colour tokens live in `crates/titanium/tokens/themes.json` (OKLCH, all four themes), embedded at compile time and
parsed into a `Palette` struct whose fields are all required. Scales are Rust enums in `tokens.rs`. App code never sees a number or a colour
literal. It sees `Space::S3`, `Fg::Muted` and `Intent::Danger`.

### Scales

| Token | Values |
|---|---|
| `Space` | `S0`=0, `S0_5`=2, `S1`=4, `S1_5`=6, `S2`=8, `S3`=12, `S4`=16, `S5`=20, `S6`=24, `S8`=32, `S10`=40 px |
| `Radius` | `Xs`=3 (chips, kbd), `Sm`=4 (inputs, buttons), `Md`=6 (menus, popovers), `Lg`=8 (dialogs), `Xl`=10 (content card), `Full` |
| `ControlSize` | `Compact`=24, `Default`=28, `Large`=32 px height. The hit area is never below 24×24. |
| `Text` | `Micro` 11/14, `Caption` 12/16, `Body` 13/18 (default), `BodyStrong` 13/18 600, `Subhead` 15/20 500, `Title` 20/26 600 (dialogs), `Display` 24/30 600 (empty states), `Mono` 13/20, `MonoSmall` 12/16 |
| `Weight` | 400, 500, 600 only |
| `Width` | `Dialog480`, `Dialog560`, `Picker380`, `Picker430`, `FieldShort`=160, `FieldMedium`=260, `Sidebar`=260–420 (persisted) |
| `Motion` | `Enter` 120 ms ease-out, `Exit` 80 ms ease-in, `None`. Windows "Animation effects" off forces `None`. |
| `Delay` | `Spinner`=150 ms, `Debounce`=150 ms, `Tooltip`=500 ms (instant once one tooltip is open) |

### Colour roles (OKLCH, per theme)

| Role | Graphite | Slate | Midnight | Light | Use |
|---|---|---|---|---|---|
| `Surface::Base` | 0.225 0.005 250 | 0.240 0.018 255 | 0.170 0.004 250 | 0.955 0.004 250 | Window and Mica tint, title bar |
| `Surface::Card` | 0.255 0.006 250 | 0.272 0.020 255 | 0.205 0.004 250 | 0.985 0.002 250 | The main content card |
| `Surface::Sunken` | 0.238 0.005 250 | 0.254 0.018 255 | 0.182 0.004 250 | 0.968 0.003 250 | Log, code, wells |
| `Surface::Raised` | 0.292 0.007 250 | 0.310 0.022 255 | 0.240 0.005 250 | 0.995 0.001 250 | Inputs, secondary buttons |
| `Surface::Overlay` | 0.285 0.007 250 | 0.302 0.022 255 | 0.230 0.005 250 | 0.995 0.001 250 | Menus, popovers, dialogs |
| `Surface::Hover` | +0.030 L | +0.030 L | +0.035 L | −0.025 L | Derived, never set by hand |
| `Border::Default` | 0.335 0.008 250 | 0.355 0.022 255 | 0.290 0.006 250 | 0.885 0.005 250 | Hairlines |
| `Border::Strong` | 0.405 0.010 250 | 0.425 0.024 255 | 0.370 0.008 250 | 0.815 0.007 250 | Input edges, dividers that carry structure |
| `Fg::Default` | 0.905 0.006 250 | 0.910 0.012 255 | 0.930 0.004 250 | 0.285 0.012 250 | Text |
| `Fg::Muted` | 0.785 0.010 250 | 0.790 0.016 255 | 0.775 0.008 250 | 0.500 0.012 250 | Secondary text, labels in toolbars |
| `Fg::Subtle` | 0.700 0.010 250 | 0.705 0.016 255 | 0.685 0.008 250 | 0.630 0.010 250 | Line numbers, placeholders, hints |
| `Intent::Accent` | 0.785 0.095 185 | 0.795 0.090 190 | 0.780 0.120 185 | 0.565 0.090 190 | Primary button, focus ring, selection, links |
| `Intent::Caution` | 0.820 0.105 80 | 0.820 0.105 80 | 0.810 0.130 80 | 0.585 0.120 70 | Warnings, "changed this session" |
| `Intent::Danger` | 0.815 0.135 18 | 0.825 0.135 18 | 0.835 0.170 15 | 0.585 0.160 20 | Errors, destructive |
| `Intent::Positive` | 0.780 0.110 155 | 0.780 0.110 155 | 0.770 0.140 155 | 0.570 0.110 155 | Succeeded |
| `OnIntent::*` | Dark ink at 0.20 L for dark themes | same | same | White for Light | Text on a filled intent |
| `Kind::A..D` | Four category hues (Apex asset kinds) | | | | Only as a 6 px dot or bar, never as text colour |

Every `Fg` × `Surface` pair and every `OnIntent` × `Intent` pair is contrast-tested in all four themes:
- body text: APCA Lc ≥ 75
- muted text: Lc ≥ 60
- subtle text and line numbers: Lc ≥ 45
- intents on surfaces: Lc ≥ 60

The test lives in `crates/titanium/tests/tokens.rs`, and changing a token without passing it fails the build.

### Fonts

| Role | Face | Why |
|---|---|---|
| UI text (`Body`, `Caption`, `Subhead`, labels) | **Segoe UI Variable** (system; falls back to Segoe UI on Windows 10) | GPUI renders through DirectWrite, so this gets the same hinting and metrics as Explorer and Visual Studio. That is most of what "feels native" comes down to, and it ships nothing. |
| Display (`Title`, `Display`, the wordmark) | **Sora** (bundled, OFL) | The BO3 mod tools brand face. It's distinctive at 19–24 px but too wide for dense 13 px UI, so it's used for display sizes only. |
| Data (`Mono`, `MonoSmall`) | **IBM Plex Mono** (bundled, OFL) | Tabular figures, clear `0/O` and `1/l`, already used in Apex. |

Sora and Plex Mono load through Titanium's `AssetSource`. Segoe can't be redistributed, so snapshot baselines are
generated on one reference machine (Windows 11), and T3 runs there.

## Component model

### Layers

```
L0  tokens       Space, Radius, Text, Surface, Fg, Intent, …                    (generated)
L1  primitives   vstack, hstack, panel, text, icon, divider, spacer, scroll      (the only layout)
L2  controls     Button, IconButton, TextField, Select, Checkbox, …              (stateless where possible)
L3  composites   Dialog, Field, Menu, CommandPalette, VirtualList, DataTable,     (own their anatomy)
                 LogView, PropertyGrid, TitleBar, StatusBar, EmptyState, …
L4  screens      in the app crate: compose L1–L3 only, no styling surface
```

Each layer may use only the layers below it. Apps get L1–L3 from `titanium::prelude` and nothing else.

### The contract every component meets

1. **Required meaning in the constructor.** Anything a component can't be correct without is a constructor argument:
   an `id`, and an accessible label wherever there's no visible text. `IconButton::new(id, Icon::Close, "Close")`
   won't compile without the label, and the label doubles as the tooltip.
2. **Tokens in, nothing else.** Options are enums: `ButtonKind::{Primary, Secondary, Ghost, Danger}`,
   `ControlSize::*`, `Intent::*`. There's no `.bg()`, `.p_4()` or `.w(px(..))`, because Titanium types don't implement
   GPUI's `Styled`.
3. **States are built in.** Hover, pressed, focus-visible, selected, checked, busy and disabled are drawn by the
   component from tokens. A screen can set a state, but it can't restyle one.
4. **Disabled explains itself.** `.disabled(reason)` requires a reason, which is shown as a tooltip and exposed to
   accessibility. There is no `.disabled(true)`.
5. **Keyboard and accessibility are part of the component.** Each component sets its AccessKit role and name, has a
   documented key map, and takes part in Tab order. A story test asserts the role and name exist.
6. **Story and snapshot.** Each component file ends with `pub fn stories() -> Stories`: the full matrix of kinds ×
   sizes × states, rendered in the gallery and snapshotted in all four themes.
7. **Performance.** Components are `RenderOnce` unless they must hold state. No allocation in render beyond cheap
   `SharedString` clones. Collections only through `VirtualList` or `DataTable`.
8. **Documented for agents.** Each public item's rustdoc has `# Use when`, `# Don't use when` and `# Example`
   sections. `cargo xtask docs` generates `docs/titanium/catalogue.md` from them, so the docs can't drift from the
   code.

### What this looks like in app code

```rust
use titanium::prelude::*;

impl Render for BuildView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let build = self.build.read(cx);
        vstack().gap(Space::S0)                          // primitives: tokens only
            .child(StepsRow::new("steps", &self.steps))  // a Blackbird composite built from Titanium
            .child(LogHeader::new("log-header")
                .counts(build.log.errors(), build.log.warnings())
                .find(&self.find))
            .child(LogView::new("log", &build.log)       // L3: virtualised, append-only
                .filter(self.filter)
                .empty(EmptyState::new("No build output yet")
                    .hint("Build output appears here as it streams.")))
    }
}

// A dialog can't be assembled wrongly: one primary verb, Cancel, Esc, busy, and an inline error slot.
Dialog::new("rename", "Rename folder")
    .width(Width::Dialog480)
    .body(Field::new("Folder name").child(TextField::new("name", &self.name).select_all_on_focus()))
    .primary(Verb::new("Rename"), cx.listener(Self::rename))   // Verb rejects "OK", "Yes", "Submit"
    .busy(self.renaming.is_running())
    .error(self.rename_error.clone())
```

### Layout rules

- **Anatomy templates own the big shapes.**
  - `AppShell` (title bar, toolbar, content, status bar).
  - `DialogShell` (header, body, footer), used by `Dialog`.
  - `SplitLayout` (sidebar | main | aside), with hairline splitters, persisted sizes, double-click to reset. This is
    for Apex; Blackbird has no docking.

  Screens fill slots; they don't rebuild the frames.
- **Spacing depends on context, not taste.**
  - Spacing inside a control belongs to the component.
  - Between related items, `S2`. Between groups, `S4`.
  - Panel padding is `S3` vertical and `S4` horizontal. Dialog side padding is `S6`.
  - Label to field is `S2`, field to field `S4` (the dialog anatomy from `blackbird-craft`).
- **No absolute positioning** except inside Titanium's overlay layer.
- **Alignment:** numbers right-aligned with tabular figures, and label columns use a `Width` token. Text that can
  outgrow its space truncates in the middle for paths (`MiddleTrim`) and at the end for prose, with the full text as a
  tooltip.
- **Reserve space** for anything that comes and goes (field errors, counts, status lines) so nothing below it jumps.
  `Field` reserves its error line, and `StatusBar` reserves its progress line.

### Composition guarantees that come from types

| Rule (from `blackbird-craft` and `CLAUDE.md`) | How Titanium enforces it |
|---|---|
| Exactly one accent button per dialog, labelled with a verb, never "OK" | `Dialog::primary(Verb, …)` takes a `Verb` and can only be called once (typestate). `Verb::new` panics in debug on a deny-list, and `xtask lint` checks literals. |
| Destructive buttons are never the default | `ButtonKind::Danger` can't be the default action; `Dialog::destructive(Verb, …)` puts Cancel first and makes it the default. |
| Disabled explains why | `.disabled(reason)` takes `impl Into<SharedString>`. There's no boolean form. |
| Spinners only after 150 ms | `Busy` state renders through `DelayedSpinner`. There's no raw spinner. |
| Lists over 100 items are virtualised | `List::fixed(items)` debug-asserts `len() <= 100`. Anything larger must be `VirtualList`. |
| Empty, loading and error states are designed | `Async<T>` view helper: `.ready(…)`, `.empty(EmptyState)`, `.error(ErrorState)`. Its builder needs all three before it renders. |
| One entry point per action | `CommandSpec::home` names the action's single visible home. `CommandButton::new(Command::Build)` debug-asserts it's mounted only there, and a test walks the catalogue. |
| Copy: sentence case, `…`, no exclamation marks | Lint on string literals passed to Titanium labels (see rules.md). |

## Catalogue

✓ = needed by that app. "Kit" = wraps a GPUI Kit component. "Own" = built in Titanium. Blackbird's pilot builds every
row with a ✓ in its column. Apex adds the rest.

### L1 primitives

| Component | Built on | Notes |
|---|---|---|
| `vstack` / `hstack` | GPUI `div` (internal) | `.gap(Space)`, `.pad(Space)`, `.pad_x/y(Space)`, `.align(Align)`, `.justify(Justify)`, `.grow()`, `.width(Width)`, `.fill()` |
| `panel(Surface)` | div | Surface background plus optional hairline `Border` side(s) and a `Radius` |
| `text(Text, content)` | div | Colour via `Fg`. `.mono()` switches to the mono family with tabular figures. `.truncate(Trim::Middle/End)`. |
| `icon(Icon)` | Kit `Icon` | The `Icon` enum covers both apps' glyphs (Lucide subset plus custom BO3 glyphs). Size follows the surrounding text unless `ControlSize` is set. |
| `divider()` / `spacer()` / `scroll()` | div | `scroll()` uses the themed overlay scrollbar |
| `Kbd` | Kit `Kbd` | From `Keystroke` or an action binding, so shortcuts shown always match the real binding |

### L2 controls

| Component | Built on | BB | Apex | Notes |
|---|---|---|---|---|
| `Button` | Kit Button | ✓ | ✓ | `Primary`/`Secondary`/`Ghost`/`Danger` × `Compact`/`Default`/`Large`. Optional leading icon and trailing `Kbd`. |
| `IconButton` | Kit Button | ✓ | ✓ | Label required (becomes the tooltip). 24×24 minimum hit area. |
| `SplitButton` | Kit DropdownButton | ✓ | | Build/Run: primary half plus a mode menu. While busy, the label swaps to the cancel verb. |
| `ToggleButton` | Kit Toggle | ✓ | ✓ | Steps (Compile/Light/Link), segmented filters |
| `Segmented` | Kit TabBar `.segmented()` | ✓ | ✓ | Ents/Full, Low/Medium/High, All/Local/Stock |
| `MenuButton` | Kit DropdownMenu | ✓ | ✓ | "⋯" menus, launch config |
| `MenuBar` | Kit Button + PopupMenu | ✓ | ✓ | The title bar's File/Edit/Tools/Help. One menu open at a time; pointing at another while one is open opens it; Left/Right move along the bar. The app owns `MenuBarState` so its access keys (Alt+F, F10) can open a menu. Items show their shortcut from the real binding (`MenuEntry::keys`). |
| Focus (all controls) | `focus.rs` | ✓ | ✓ | Every Titanium control that acts (Button, IconButton, ToolButton, Checkbox, Segmented, FilterChip, TreeTable) is a tab stop while enabled, shows a 1 px accent ring under keyboard focus (an always-present transparent border, so nothing moves), and answers Enter/Space (a Checkbox Space only). A Segmented is one stop whose arrows choose. |
| `TextField` | Kit Input | ✓ | ✓ | `.select_all_on_focus()` for rename-style fields; prefix and suffix slots |
| `TextArea` | Kit Textarea | ✓ | ✓ | Notes, Workshop description and changelog (with a byte-limit counter) |
| `SearchField` | Kit Input | ✓ | ✓ | Built-in 150 ms debounce, clear button, result-count slot ("3 of 120 lines"), Esc clears. Ctrl+F only ever focuses it. |
| `NumberField` | Own (on Kit Input) | | ✓ | Apex `ScrubNumberBox`: drag to scrub (Shift ×10, Alt ×0.1), ↑↓ to step, a drag counts as one undo step |
| `Select` | Kit Select | ✓ | ✓ | Writes only on a user pick (the Apex `ChoiceBox` rule) |
| `Combobox` | Kit Combobox | ✓ | ✓ | Free text plus suggestions. The list never takes focus. Alt+↓/F4 opens it. |
| `RefField` | Own | | ✓ | Asset reference: fuzzy matches ranked like Quick Open, Tab-accept rules, Esc twice to revert, F12 to go to the asset |
| `PathField` | Own | ✓ | ✓ | Text plus Browse…, validated against a predicate with the reason inline |
| `Checkbox` / `Switch` / `Radio` | Kit | ✓ | ✓ | `Switch` is for settings that apply immediately; `Checkbox` is for choices inside forms |
| `ColorField` + `ColorPanel` | Kit ColorPicker, extended | | ✓ | Old/new swatch, HSV plane, hue/alpha strips, RGBA scrub fields, hex. A drag counts as one undo step. |
| `TagInput` | Own | ✓ | | Workshop tags from a fixed set |
| `Tooltip` | Kit Tooltip | ✓ | ✓ | Text only, never interactive |
| `Badge` | Own | ✓ | ✓ | `MAP`/`MOD`, `Active`. Neutral or one `Intent`. |
| `Chip` / `FilterChip` | Own | ✓ | ✓ | "● 2 errors" toggles a filter. Apex facets with "+N" overflow. |
| `StatusPill` | Own | ✓ | | "● Game running · Close" |
| `Progress` | Kit Progress | ✓ | ✓ | `Line` (2 px, under the status bar) and `Bar`. Indeterminate until a percentage is known. |
| `DelayedSpinner` | Own | ✓ | ✓ | Appears after 150 ms. The only spinner. |
| `Thumbnail` | Own (GPUI `img`) | ✓ | ✓ | Fixed aspect, checkerboard for alpha, decoded off-thread, cached by path and stamp |

### L3 composites

| Component | Built on | BB | Apex | Notes |
|---|---|---|---|---|
| `AppShell` | Own | ✓ | ✓ | Title bar / command bar / card / status bar slots. Mica with a tint fallback. |
| `TitleBar` | Kit TitleBar | ✓ | ✓ | App mark, menu bar, drag region, tool slots, drop target, caption buttons in a reserved 138 px column |
| `MenuBar` / `Menu` / `ContextMenu` | Kit PopupMenu, AppMenuBar | ✓ | ✓ | Items come from `CommandSpec`, so labels, shortcuts and enablement match the palette. Checkable and radio items. |
| `CommandPalette` | Kit Command | ✓ | ✓ | Scoring: exact, prefix, word start, substring, in order. Recents. Only runnable commands are listed. Footer hints. |
| `Dialog` / `DialogShell` | Kit Dialog via `Root` | ✓ | ✓ | Header (Title, optional subtitle), body, footer (inline status on the left, buttons on the right). Typestate primary. Busy locks inputs, and failure keeps it open. |
| `MessageDialog` / `Confirm` | Dialog | ✓ | ✓ | The one shared message and confirm. `Confirm` is only for unrecoverable data loss. |
| `Field` | Own | ✓ | ✓ | Label above, `S2`, control, reserved error line. Validation runs on blur, then live once shown. |
| `FormSection` | Own | ✓ | ✓ | Heading plus fields at `S4` |
| `EmptyState` | Own | ✓ | ✓ | 96 px mark, Display title, one-line message, at most one action |
| `ErrorState` | Own | ✓ | ✓ | Plain sentence, the fix as one action, details collapsed and copyable |
| `Toast` / `Banner` | Kit Notification | ✓ | ✓ | Optional action plus dismiss. Focus keeps it open. A live region for screen readers. |
| `Popover` | Kit Popover | ✓ | ✓ | Pickers (project, run map) |
| `VirtualList` | GPUI `uniform_list` | ✓ | ✓ | Fixed row height from `ControlSize`. Keyboard selection. Type-ahead. |
| `GroupedList` | VirtualList | ✓ | ✓ | Collapsible headers (project picker groups). Searching expands every group. |
| `LogView` | Own on `uniform_list` | ✓ | | Append-only `LogStore`: colour runs, error/warn flags, filter index, find with match ranges, follow-tail only while pinned to the bottom, line numbers |
| `Checklist` | VirtualList | ✓ | ✓ | Preflight and Setup Doctor rows: status glyph, title, detail, one action |
| `DropZone` | Own | ✓ | ✓ | Export2Rust queue, pin an exe on the title bar |
| `StatusBar` | Kit StatusBar | ✓ | ✓ | Left: outcome glyph plus the live status line. Right: last-result summary. A reserved 2 px progress line on top. |
| `DataTable` | Kit DataTable | ✓ | ✓ | Sort, resize, fixed-left columns, virtual rows and columns. Cells draw a resting display and swap in an editor on focus (the Apex `CellDisplay` model). Launch-config dvar grid in Blackbird. |
| `Tree` | Kit Tree | ✓ | ✓ | Blackbird project tree (as `DataTable` tree mode), Apex Explorer, Create local copy |
| `PropertyGrid` | Own on VirtualList | | ✓ | Rows: state bar · label · editor · problem/disabled glyph · revert. Editors by `FieldKind`. Rows pooled per kind. |
| `LineList` / `RecordTable` / `KeyMatrix` | Own | | ✓ | Apex's structured editors |
| `DocTabs` | Kit TabBar | | ✓ | Sliding run that always shows the selected tab, "‹ 2 · 3 ›" overflow, MRU Ctrl+Tab |
| `SplitLayout` | Kit Resizable | ✓ | ✓ | Hairline gutters, persisted, double-click resets. Blackbird uses one vertical split (top area / log). Apex uses sidebar, main and aside. |
| `Viewport` | Own (patched GPUI) | | ✓ | Draws a shared D3D11 texture. Renders on demand. Orbit, pan and zoom inputs are forwarded. |
| `Timeline` | Own canvas | | ✓ | Notetrack lanes, ruler, clustered ticks |
| `MarkdownText` | Kit TextView | ✓ | ✓ | Release notes, BBCode preview (through a converter) |

## Blackbird, composed

**Arrangement: the familiar layout.** Blackbird's main window follows the official launcher's arrangement
(`TreyarchGames/ModLauncher`, `mlMainWindow.cpp`), so modders' muscle memory carries over:
- an always-visible project tree on the left
- the steps column to its right
- the log full width underneath, in a vertical splitter
- a toolbar with New, Publish and the tools

Blackbird keeps two departures, because each removes friction the official launcher has:
- **Run is its own button** (F5), not a "Run" step checkbox.
- **Build is a split button.** Its menu picks Build, Build & run, or Build & run ignoring errors, which replaces the
  official Run and Ignore Errors checkboxes.

The placement rule behind this is in CLAUDE.md.

The screens map onto Titanium like this. The mockups in the published artifact draw them in all four themes.

| Region | Composition |
|---|---|
| Title bar | `TitleBar` with `MenuBar` (File, Edit, Tools, Help), `Chip` for updates and Setup Doctor, and the `DropZone` overlay "Drop to pin this program to the title bar" |
| Toolbar | Ghost `Button`s: New…, Publish… · divider · Asset Editor, Radiant, Export2Rust, pinned tools, and a pin `IconButton`. This is the official toolbar without its duplicate Build. |
| Project tree | `DataTable` in tree mode (`Tree` rows plus columns). Columns: Project (code name in mono, display name muted, ★ for favourites), Workshop (`Badge`), Last build (outcome dot plus text). Groups Maps and Mods. Each mod expands to its zone files as `Checkbox` rows (the official launcher's model, and the "Zones 2 of 4" menu's job). A `SearchField` and filter `MenuButton` sit above it, and Ctrl+P focuses the search. Right-click gives the project menu: Run, Open in Radiant, Edit zone file, Open folder, Duplicate…, Delete, Clean XPaks, plus Blackbird's Workshop, Copy and Open submenus. |
| Steps column | Fixed width, `Surface::Card`. "Build preset" `MenuButton`. Step rows: `Checkbox` + `Segmented` (Compile Ents/Full, Light Low/Medium/High, Link). Spacer. Launch config `MenuButton` ("Dev · Offline"; "Launch config…" opens the dvar grid and run options). Then one row: Run `Button` (F5; mods get a `SplitButton` with the map picker) and Build `SplitButton` in `Primary`, whose menu sets the build mode. A reserved validation line sits above the buttons. |
| Log | `LogHeader` (two `FilterChip`s, a match count, a `SearchField` with `Width::FieldMedium`, "Save log…" ghost `Button`, "⋯" menu with copy and clear) over a `LogView` on `Surface::Sunken`. A hairline `Splitter` above it is persisted, and a double-click resets it. |
| Status bar | `Progress::Line`, `StatusPill` (game running), outcome glyph plus status text, right-aligned last-build summary in `Fg::Muted` |
| Empty states | `EmptyState` × 4 (Black Ops III folder needed, Finding projects, Choose a project, No maps or mods yet) |
| Dialogs | All on `Dialog` at `Dialog480` or `Dialog560`. Publish is a two-column `Dialog` (`Width::Wide`, the only exception, listed in rules.md). |

## Changing the system

- **New component or variant:** add it to Titanium with its story, snapshot and rustdoc sections. Then use it. If
  something is needed once, in one screen, it is still a Titanium component; it just lives in
  `titanium::app_specific::<app>`, so the rules still apply.
- **New token:** add it to the JSON with values for all four themes. Contrast tests must pass. A new hue needs a new
  meaning written into the Identity table first.
- **Breaking change:** bump Titanium's minor version and update both apps in the same change.
