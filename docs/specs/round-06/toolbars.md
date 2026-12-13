# Icon toolbars

Status: design, 2026-12-13. No code yet. Board: "10 · Toolbars" in the design boards artifact (https://claude.ai/artifact/YcAAGhkZRjwrCC4nM4YdS2#artboard-Toolbars), with the toolbars also drawn into board 00's window anatomy (artifact version 1797173473-3f78). The board is the visual source; this file holds the rules.

Owner request: "Add the main tools as icon panels with buttons, like CloudCompare does. Plan this first, including the next tools to be implemented."

Inputs: [design-system.md](../../design/design-system.md) (DS), [divergences.md](../../design/divergences.md), `crates/cirrus-app/src/commands.rs` (command registry), `crates/cirrus-app/src/app/panels.rs` (`tool_rail`, `view_bar`), [operations-roadmap.md](../round-05/operations-roadmap.md) (rounds 06 to 09), [registration-design.md](../round-05/registration-design.md). Already queued before this work: the Register split into "Align by point pairs" and "Fine align (ICP)" with a per-cloud transform history; Transform handles (move arrows, rotate rings); click-select of clouds in the viewport with Shift for multi-select (round 05 plan 07).

## 1. Summary

Cirrus already has two of the three bars CloudCompare users expect: the tool rail on the left (modal tools) and the view bar floating in the viewport (view toggles). This design adds the third, a **command bar**: one row of grouped icon buttons under the menu bar for one-shot commands (open, save, undo, select, filters, classify, export, and the analysis commands of rounds 06 to 09).

Every button is a `Command` that already exists in the registry, with its existing label, shortcut, icon and `command_state` reason. No new widget library, no docking framework, no new dependency. A button is added to a bar in the same commit that adds its command; there are no placeholder buttons for planned tools.

## 2. Toolbar model

### 2.1 Three bars, one rule each

| Bar | Where | Holds | Selected state means |
|---|---|---|---|
| Tool rail (exists, DS §6 C) | Left edge, 48 wide, full height of the main row | Modal tools: one is active at a time and owns the options bar and the canvas clicks | The active tool |
| Command bar (new) | Top, 40 high, between the menu bar and the options bar, full window width | One-shot commands and dialogs, in groups | Never; command-bar buttons are actions, not modes |
| View bar (exists, DS §6 E) | Floating at the viewport's bottom centre | View-only commands and toggles | The toggle is on (EDL, perspective or orthographic) |

The rule that decides where a button goes: if pressing it changes what a canvas click does, it is a tool and goes on the rail; if it only changes how the scene looks, it goes on the view bar; anything else goes on the command bar. Each command appears on at most one bar. Menus and the command palette still list every command (DS §1 principle 6); bars are one more pointer, not a new home for settings (DS §1 principle 2).

### 2.2 Relation to the existing tool rail: keep it

Decision: keep the rail as the Tools toolbar, unchanged in place and size, and add the command bar beside it. Rejected alternatives:

- Replace the rail with a "Tools" group on the top bar. That moves a muscle-memory control, costs a 32 px row of horizontal space that the top bar needs for the growing command set, and loses the rail's clear "one active tool" look. CloudCompare itself keeps its modal tools in a separate vertical bar.
- Merge rail and command bar into one vertical bar. A 48 px column with 30+ buttons overflows a 1000 px high window, and modes and actions would share one visual language although they behave differently.

The rail gains tools as the roadmap ships them (Section, the two registration tools); its group dividers stay as DS §6 C defines them, with new tools joining the group named in the button table.

### 2.3 Command bar layout

- 40 high (the options bar height), `CANVAS` fill, 1 px `DIVIDER` rule below, 8 px left and right padding. Buttons 32 × 32, radius 6, icon 16 (DS §4 "Chrome icon button"), 2 px gap inside a group.
- Groups sit left to right in the order of section 3. Between groups: a 1 px `DIVIDER` vertical rule, 20 high, centred, with 4 px space on each side (the rail's `RAIL_DIVIDER_GAP` turned on its side).
- Groups have no visible names on the bar. The group name shows in the View > Toolbars menu and in the overflow popover.
- With every group hidden the bar is not drawn at all, and the options bar moves up, so a user who hides everything gets today's layout back.

### 2.4 Tooltips

- Enabled: "Name  Key", as on the rail today ("Save scene  Ctrl S"). A command without a key shows its name only.
- Disabled: the same first line, then the reason from `command_state` on a second line ("Select a cloud first"). This is DS §4 ("A disabled button keeps its tooltip and adds the reason"). The rail today replaces the name with the reason; the shared button function fixes that for the rail as well.
- The tooltip label is the command's `label()`, trailing "…" included: "Export LAS/LAZ…  Ctrl E".

### 2.5 States

All from DS §4 "Button states", one shared painter for the three bars:

| State | Fill | Icon |
|---|---|---|
| Default | none | `INK_2` |
| Hover (enabled) | `HOVER` | `INK_2` |
| Pressed | `HOVER` | `INK` |
| Active tool / toggle on | `SELECTED` | `ACCENT_TEXT` |
| Focus | 2 px `ACCENT` ring inside | unchanged |
| Disabled | none, no hover | `MUTED`, reason tooltip |

The view bar keeps its dark variant (light icon on `VIEWPORT`, D-076). Toggle state comes from one helper, `CirrusApp::command_on(Command) -> bool`, which the menus also use for their check marks, so a toggle never disagrees between bar and menu.

### 2.6 Overflow on narrow windows

- Groups never split. Laying out left to right, the first group that does not fit whole, and every group after it, moves into a trailing "More" button (`CARET_DOUBLE_RIGHT`, tooltip "More tools") at the right end of the bar.
- "More" opens a popover (DS menu style: radius 8, `SURFACE`, one shadow) that lists the overflowed groups, each under its name in label caps, each button as a normal menu row: icon, label, right-aligned key cap, disabled reason on hover. These rows are the existing `menu_command` rows with the icon added.
- The rail does not overflow at the supported minimum window height with today's 8 tools plus the 3 planned ones (11 × 34 + 4 dividers ≈ 420 px). If it ever does, it becomes a vertical `ScrollArea` with no visible scrollbar; no second overflow design.
- The view bar is centred in the viewport and holds 6 buttons; it does not overflow.

### 2.7 Show and hide

- View > Toolbars ▸ lists the command-bar groups in bar order, each a checkbox row ("File", "Edit", …). Ticking runs `Command::ToggleToolbar(group)`, which the command palette also finds as "Show File toolbar" or "Hide File toolbar".
- The rail and the view bar are not hideable: the rail is the only on-screen way to see the active tool, and the view bar is already minimal.
- Default: every group visible.

### 2.8 Persistence

- One per-user file, `%LOCALAPPDATA%\Cirrus\toolbars.txt` (beside the debug-mode marker in `dev_log::data_dir`), holding the ids of hidden groups, one per line. Missing file or unknown ids mean "all visible"; a write failure says so in the status line and keeps the in-memory state.
- Layout is not per scene, and positions and order are not customisable: the bars are fixed. No eframe persistence feature, no serde types.

## 3. Groups and buttons

### 3.1 Groups

Command bar, left to right:

1. **File**: open and save.
2. **Edit**: undo and redo.
3. **Select**: build and act on the pending selection.
4. **Classify**: assign, restore, and automatic classification (round 08).
5. **Filters**: noise filters and point processing (round 07).
6. **Registration**: transform history and georeferencing (queued, round 06).
7. **Analyse**: distances, planes and change (rounds 07 to 09).
8. **Export**: deliverables (rounds 06 and 09).

Rail groups (dividers): Navigate | Lasso, Plane | Transform, Clip box, Section | Measure, Inspect | Align by point pairs, Fine align. Registration leaves the Measure group for its own group once it has two tools.

View bar: Fit selected, Fit all, Perspective, Orthographic, EDL, Display.

### 3.2 Button table

Status values: **exists** (command and its behaviour are in `main`; a few need an icon assigned, marked "icon new"), **queued (split)**, **queued (handles)** or **queued (click-select)** for the already decided round 05 work, and **planned NN** for the roadmap round that builds it. Icon names are `egui_phosphor::regular` constants; every one was checked against egui-phosphor 0.11.0 `regular.rs`. Command ids in `code` font exist today; ids in *italics* are new and are named here so the round that builds the command uses them.

| Bar · group | Button | Icon | Command id | Key | Status |
|---|---|---|---|---|---|
| Command · File | Open cloud… | `FILE` | `OpenCloud` | Ctrl O | exists |
| Command · File | Open scene… | `FILE_CLOUD` | `OpenScene` | | exists |
| Command · File | Save scene | `FLOPPY_DISK` | `SaveScene` | Ctrl S | exists |
| Command · Edit | Undo | `ARROW_U_UP_LEFT` | `Undo` | Ctrl Z | exists |
| Command · Edit | Redo | `ARROW_U_UP_RIGHT` | `Redo` | Ctrl Y | exists |
| Command · Select | Select all | `SELECTION_ALL` | `SelectAll` | Ctrl A | exists, icon new |
| Command · Select | Invert selection | `SELECTION_INVERSE` | `InvertSelection` | Ctrl I | exists, icon new (DS §5 `invert`) |
| Command · Select | Clear | `SELECTION_SLASH` | `ClearSelection` | Esc | exists, icon new |
| Command · Select | Delete selection | `TRASH` | `DeleteSelection` | Del | exists, icon new (DS §5 `trash`) |
| Command · Classify | Assign last class | `TAG` | `AssignLastClass` | Enter | exists, icon new (DS §5 `tag`) |
| Command · Classify | Restore all deleted | `ARROW_COUNTER_CLOCKWISE` | `RestoreAllDeleted` | | exists, icon new (DS §5 `restore`) |
| Command · Classify | Ground (cloth simulation)… | `MOUNTAINS` | *`Filter(k)` for the new `FILTERS` entry* | | planned 08 |
| Command · Classify | Height above ground… | `ARROW_LINE_UP` | *`Filter(k)`* | | planned 08 |
| Command · Classify | Vegetation… | `TREE` | *`Filter(k)`* | | planned 08 |
| Command · Classify | Segment walls, floors, roofs… | `BUILDINGS` | *`Segment`* | | planned 08 |
| Command · Filters | Statistical outlier removal… | `FUNNEL` | `Filter(0)` | | exists, icon new (DS §5 `filter`) |
| Command · Filters | Radius outlier removal… | `CIRCLE_DASHED` | `Filter(1)` | | exists, icon new |
| Command · Filters | Small-cluster removal… | `CIRCLES_THREE` | `Filter(2)` | | exists, icon new |
| Command · Filters | Subsample… | `DOTS_NINE` | *`Subsample`* | | planned 07 |
| Command · Filters | Compute normals… | `ARROW_FAT_UP` | *`ComputeNormals`* | | planned 07 |
| Command · Filters | Thin overlaps… | `STACK_SIMPLE` | *`ThinOverlaps`* | | planned 07 |
| Command · Registration | Transform history… | `CLOCK_COUNTER_CLOCKWISE` | *`TransformHistory`* | | queued (split) |
| Command · Registration | Georeference… | `GLOBE_HEMISPHERE_WEST` | *`Georeference`* | | planned 06 |
| Command · Analyse | Cloud-to-cloud distance… | `GIT_DIFF` | *`CloudToCloud`* | | planned 07 |
| Command · Analyse | M3C2 distance… | `ARROWS_VERTICAL` | *`M3c2`* | | planned 07 |
| Command · Analyse | Detect planes… | `SQUARES_FOUR` | *`DetectPlanes`* | | planned 07 |
| Command · Analyse | Flatness and verticality | `LINE_VERTICAL` | *`Flatness`* | | planned 07 |
| Command · Analyse | Contours… | `WAVES` | *`Contours`* | | planned 08 |
| Command · Analyse | Compare epochs… | `CALENDAR` | *`CompareEpochs`* | | planned 09 |
| Command · Export | Export LAS/LAZ… | `EXPORT` | `ExportLas` | Ctrl E | exists |
| Command · Export | Export processing report… | `FILE_TEXT` | `ExportReport` | | exists |
| Command · Export | Export orthophoto… | `IMAGE_SQUARE` | *`ExportOrtho`* | | planned 06 |
| Command · Export | Export section… | `LINE_SEGMENTS` | *`ExportSection`* | | planned 06 |
| Command · Export | Export E57… | `FILE_ARROW_UP` | *`ExportE57`* | | planned 09 |
| Rail | Navigate | `HAND` | `Tool(Navigate)` | Esc | exists; click-select of clouds queued (click-select) |
| Rail | Lasso select | `LASSO` | `Tool(Lasso)` | L | exists |
| Rail | Plane | `POLYGON` | `Tool(Plane)` | P | exists |
| Rail | Transform | `ARROWS_OUT_CARDINAL` | `Tool(Transform)` | T | exists; move arrows and rotate rings queued (handles), group move queued (click-select) |
| Rail | Clip box | `BOUNDING_BOX` | `Tool(Clip)` | C | exists |
| Rail | Section | `KNIFE` | *`Tool(Section)`* | S | planned 06 |
| Rail | Measure | `RULER` | `Tool(Measure)` | M | exists; Polyline, Area, Height modes planned 06 and plane-intersection snap planned 07, all in its options bar |
| Rail | Inspect | `INFO` | `Tool(Inspect)` | I | exists |
| Rail | Align by point pairs | `INTERSECT` | *`Tool(AlignPairs)`*, replaces `Tool(Register)` | R | queued (split) |
| Rail | Fine align (ICP) | `MAGNET` | *`Tool(FineAlign)`* | Shift R | queued (split) |
| View bar | Fit selected | `FRAME_CORNERS` | `FitSelected` | F | exists, button and icon new |
| View bar | Fit all | `CORNERS_OUT` | `FitAll` | Shift F | exists |
| View bar | Perspective | `PERSPECTIVE` | `ToggleProjection` | 5 | exists |
| View bar | Orthographic | `SQUARE` | `ToggleProjection` | 5 | exists |
| View bar | Eye-dome lighting | `CIRCLE_HALF` | `ToggleEdl` | E | exists |
| View bar | Display | `PALETTE` | (popover, not a command) | | exists |

Notes on the table:

- The view bar's Perspective and Orthographic pair stays as today (two buttons, one selected); it is the only place where one command has two buttons, and it predates this design.
- Front, Side and Top views get no buttons: the view cube is their on-screen home, and keys 1, 3 and 7 stay.
- Measure modes, snapping and the registration step bar stay in the options bar of their tool; they are settings, not commands.
- The two registration tool keys are R and Shift R unless the split plan, now in progress, fixes others; the split plan wins and this table follows it.
- Left out on purpose, each still in its menu and the palette: Open .octree folder, Save scene as, Quit, New class, New class from selection (also on the selection bar), Reset transform and Reset clip box (Inspector buttons), Assign to ▸, Color by ▸ (Display popover), Filters guide, Help and Diagnostics. A bar of 50 buttons is a menu drawn badly.

Width check: today's 17 command-bar buttons and 5 dividers need about 640 px; the full planned set (33 buttons, 7 dividers) needs about 1,200 px, so the 1600 px reference window shows everything and overflow starts below about 1,250 px.

## 4. Accessibility and design-system rules

- Hit target 32 × 32 on every bar, icon 16 on the command bar and 20 on the rail (DS §4). Touch target rule (44 × 44) does not apply to desktop chrome, as today.
- Every button reports `WidgetInfo::labeled(Button, enabled, label)`, as the rail does, so screen readers and `egui_kittest` find it by name.
- Keyboard: every bar button has a menu entry and a palette entry; most have a key. Bar buttons take Tab focus in egui order and show the `ACCENT` focus ring. No bar-specific keys.
- Status is never colour alone: disabled is `MUTED` plus the reason tooltip; on is `SELECTED` fill plus `ACCENT_TEXT` icon, which differ in lightness.
- Colours only from `theme.rs` tokens; the conformance test `no_colour_literals_outside_theme` covers the new code. New size constants (`COMMAND_BAR_HEIGHT` = `OPTIONS_BAR_HEIGHT`, `COMMAND_BAR_PADDING` = 8) go into `theme.rs`.
- One icon, one meaning: no glyph is used by two commands across the three bars (Perspective and Orthographic share one command). A test enforces it (section 5).

Design-system changes, made in the implementation plan's last task under "How to change this file":

- §4 chrome sizes: add "Command bar | 40 high".
- §5 icon map: add the "icon new" glyphs of section 3.2 with their commands.
- §6 layout regions: add region "A2. Command bar" between A and B, and the rule of section 2.1; the window anatomy becomes menu bar, command bar, options bar, main row, status line.
- §7 View menu: add "Toolbars ▸".
- §9: the Navigate row gains nothing; tools listed in section 3.2 join the per-tool table when their round builds them.
- New §16 "Toolbars": sections 2.1 to 2.8 of this file.

Divergence rows to add when the plan starts (next free IDs at that time; another plan may be adding rows now):

| Board, rule | Design says | App does | Cause |
|---|---|---|---|
| 10 Toolbars, command bar | A 40 px command bar under the menu bar with eight groups | No command bar | missing feature |
| 10 Toolbars, View > Toolbars | Show and hide per group, remembered per user | Not built | missing feature |
| 04 Icons, button states (DS §4) | A disabled button keeps its name and key in the tooltip and adds the reason | The rail's tooltip shows only the reason | behaviour |
| 01 Workspace, view bar | View bar has Fit selected | View bar starts at Fit all | missing feature |

Each row is closed by the task that builds it.

## 5. Test approach

All in the existing gate (`cargo fmt`, `clippy -D warnings`, `cargo test --workspace`), with snapshots `#[ignore]`d like today's.

- **Command coverage (unit, `commands.rs`).** `TOOLBARS` is a `const` list of `(ToolbarGroup, &[Command])`, next to `MENUS`. Tests: every toolbar command has an icon and a non-empty label; every toolbar command is reachable from `MENUS` (directly or through the `Filters` dynamic entry), so it is a registered, menu-listed command; no command sits on two bars (`TOOLBARS`, rail `TOOLS`, and the view bar's command list); no icon is used by two different commands across the three bars; every `ToolbarGroup` appears exactly once and has a non-empty name.
- **Keys.** `ToggleToolbar(_)` has no key, so `keyed_lists_every_shortcut` and `sheet_lists_every_shortcut` hold unchanged; `variant_index` gains the new variant.
- **Snapshot per toolbar (`ui_snapshots.rs`, ignored).** One snapshot per command-bar group with the other groups hidden (`toolbar_file`, `toolbar_edit`, …, eight files from one loop), plus `toolbar_all` at 1440 × 900, `toolbar_narrow` at 900 wide with the More button, `toolbar_more_open`, `menu_view_toolbars`, and `rail_disabled_tooltip` (Register hovered with one cloud).
- **Labelled buttons (kittest, ignored).** Extend `rail_buttons_are_labelled`: `get_by_label` finds every visible command-bar button by its label.
- **Persistence (unit).** Parse and format of the hidden-groups file: round trip, unknown id ignored, empty file means all visible.
- **Conformance.** The existing `icon_buttons_have_tooltips` and `no_colour_literals_outside_theme` scan the new code unchanged.
- **Real app.** `cargo run -p cirrus-app -- --open <octree> --screenshot .shots/toolbars.png` at the default 1600 × 1000, checked against board 10.

## 6. Implementation plan outline

To be written as one plan after round 05 plan 07 (handles and click-select) is merged, so the rail it touches already has the split tools. Four tasks, each a commit with the gate green.

1. **Shared icon button.** Extract the rail's painter from `tool_rail` into one `icon_button(ui, command, on, size)` used by the rail and the view bar; tooltip shows name and key plus the disabled reason on a second line; add `command_on`. Check: existing snapshots unchanged except the disabled tooltip; `rail_disabled_tooltip` snapshot; divergence row for the rail tooltip closed.
2. **Toolbar registry.** `ToolbarGroup`, `TOOLBARS`, the "icon new" icons in `Command::icon`, `Fit selected` on the view bar, and the coverage tests of section 5. Check: unit tests fail before the registry is filled, pass after.
3. **Command bar.** `TopBottomPanel::top("command_bar")` between the menu bar and the options bar, groups and dividers, overflow into More with its popover. Check: per-group, `toolbar_all`, `toolbar_narrow` and `toolbar_more_open` snapshots; real-app screenshot.
4. **Show, hide, remember; docs.** `Command::ToggleToolbar`, View > Toolbars ▸, palette entries, the hidden-groups file, the design-system edits of section 4 and the divergence rows closed. Check: `menu_view_toolbars` snapshot, persistence unit tests, `sheet_rows` unchanged.

Later rounds add their buttons in the commit that adds the command, plus one row each in the coverage test data where needed; no further toolbar plan.

## 7. Decisions for the owner

Each is decided here so work can proceed; overrule any of them before the plan is written.

1. **Keep the tool rail** as the toolbar for modal tools and add a separate top command bar, rather than replacing or merging the rail (section 2.2).
2. **Fixed docks.** No drag-to-dock, no floating toolbars, no reordering: egui has no docking without a new dependency (`egui_dock`), and fixed positions keep snapshots and docs exact. Users choose only which command-bar groups show.
3. **Eight command-bar groups** in the order File, Edit, Select, Classify, Filters, Registration, Analyse, Export; View stays in the floating view bar, Tools stay on the rail.
4. **No placeholder buttons.** Planned tools appear when their command ships; the table in section 3.2 is the roadmap, not the bar's contents.
5. **Curated, not exhaustive.** About 17 buttons today and 33 at round 09; the commands left out (section 3.2 notes) stay in menus and the palette.
6. **Overflow by whole groups** into one More popover; the rail scrolls only if it ever outgrows the window.
7. **Show and hide per group, per user**, in a one-line-per-group text file in the per-user data folder; not saved in the scene; rail and view bar always show.
8. **Disabled tooltip keeps name and key** and adds the reason, which changes the rail's current tooltip to match DS §4.
9. **Icons for the new and planned buttons** as listed in section 3.2, all from the bundled Phosphor set; the owner may swap any glyph on board 10 before its command ships.
10. **Keys for new tools:** Section S, Fine align Shift R, Align by point pairs keeps R, unless the split plan sets otherwise.
11. **Schedule:** one plan of four tasks after round 05 plan 07.
