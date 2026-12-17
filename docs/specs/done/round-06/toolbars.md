# Tools and panels

Status: design, revision 2, 2026-12-13. Implemented by round 06 plan 02 (updated 2026-12-13). Board: "10 · Toolbars" in the design boards artifact (https://claude.ai/artifact/YcAAGhkZRjwrCC4nM4YdS2#artboard-Toolbars), with the new layout also drawn into board 00's window anatomy (artifact version 1797174260-9a0e). The board is the visual source; this file holds the rules.

**What changed in revision 2.** Revision 1 (commit 97896dd) added a CloudCompare-style command bar under the menu bar and kept the rail and the left and right side panels fixed. After owner review the model is now Photoshop and Rhino, not CloudCompare:

- The tool rail holds **grouped buttons**: one button per group shows the group's last-used tool, a corner triangle marks a group, and a flyout lists the group's tools. One-shot command groups (Filters, Classify, Analyse, Export) join the rail below a divider.
- The **command bar is dropped**, with View > Toolbars and the hidden-groups file.
- Panels become **dockable, floating, collapsible windows** built on `egui_dock` 0.18 (the version that targets egui 0.33; dependency approved by the owner). The left side panel goes away; all panels dock in one right column, which can also collapse to an icon strip.
- A per-user **layout file** remembers panels, floating positions, collapsed state and the shown tool of each group; Window > Reset layout restores the default.

Owner requests: "Add the main tools as icon panels with buttons, like CloudCompare does. Plan this first, including the next tools to be implemented." Then: "Tools and toolbars should be more Photoshop style than CloudCompare, or even Rhino: some groups inside the same button with a submenu that opens. Also floating windows that can stay open or collapse if I want." Then: use `egui_dock` if it gives real dock, float, tab and collapse behaviour.

Inputs: [design-system.md](../../../design/design-system.md) (DS), [divergences.md](../../../design/divergences.md), `crates/cirrus-app/src/commands.rs` (command registry, `MENUS`), `crates/cirrus-app/src/app/panels.rs` (`tool_rail`, `left_panel`, `inspector`, `view_bar`), `crates/cirrus-app/src/app/charts_window.rs`, [operations-roadmap.md](../round-05/operations-roadmap.md) (rounds 06 to 09), [registration-design.md](../round-05/registration-design.md), and the round 05 register split (branch `feat/reg-split`, plan 06: tools "Align by pairs" `R` `CROSSHAIR` and "Fine align (ICP)" `Shift R` `INTERSECT`, a floating pairs dialog, a History section in the Inspector). Queued before this work: Transform handles (move arrows, rotate rings) and click-select of clouds in the viewport with Shift for multi-select (round 05 plan 07).

## 1. Summary

The window keeps its menu bar, options bar, view bar, status line and command palette. Two things change.

1. **Tool rail with grouped buttons.** Six tool groups (Navigate, Select, Clip, Transform, Measure, Register) and four command groups (Filters, Classify, Analyse, Export). A group button shows its last-used member; click runs it, hold or right-click opens a flyout with every member. Shift plus a tool's key cycles its group.
2. **Panels in a dock.** Scene, Classes, Measures, Results, Inspector, History, Charts, Pairs and Fine align are `egui_dock` tabs. They dock in the right column (tabbed or split), tear off into floating windows, collapse to their tab bar, close and reopen from the Window menu, and the whole column can shrink to an icon strip. Panels stay open while any tool is in use.

Every button and flyout row is a `Command` in the registry, with its existing label, key, icon and `command_state` reason. A button or row appears in the commit that adds its command; there are no placeholder buttons.

## 2. Grouped tool rail

### 2.1 Where things go

| Place | Holds | Selected state means |
|---|---|---|
| Rail, tool section (DS §6 C) | Modal tools, one group button each | The active tool belongs to this group |
| Rail, command section (below one divider) | One-shot commands that open a dialog or act at once, one group button each | Never; command buttons are actions |
| View bar (DS §6 E) | View-only commands and toggles | The toggle is on |
| Menus and palette | Every command | Check marks for toggles |

The rule that decides a button's place: if it changes what a canvas click does, it is a tool; if it only changes how the scene looks, it goes on the view bar; a one-shot operation that people reach for often goes in a rail command group; everything else lives in menus and the palette only. Each command appears in at most one group.

The command bar of revision 1 is dropped. File and Edit actions (open, save, undo, redo) are one key away and in the menus; selection actions are on the floating selection bar; the History panel shows undoable steps. Dropping the bar gives the viewport its 40 px back and leaves one place for tools.

### 2.2 Groups

Order on the rail, top to bottom. Status values as in section 3.

| Group | Members, flyout order | Default shown |
|---|---|---|
| Navigate | Navigate (orbit, pan, zoom, click-select of clouds) | Navigate |
| Select | Lasso select, Plane | Lasso select |
| Clip | Clip box, Section | Clip box |
| Transform | Move, Rotate, Scale | Move |
| Measure | Distance, Polyline, Area, Height, Angle, Inspect point | Distance |
| Register | Align by pairs, Fine align (ICP), Georeference | Align by pairs |
| *divider* | | |
| Filters | Statistical outlier removal…, Radius outlier removal…, Small-cluster removal…, Subsample…, Compute normals…, Thin overlaps… | Statistical outlier removal… |
| Classify | Assign last class, Restore all deleted, Ground (cloth simulation)…, Height above ground…, Vegetation…, Segment walls, floors, roofs… | Assign last class |
| Analyse | Cloud-to-cloud distance…, M3C2 distance…, Detect planes…, Flatness and verticality, Contours…, Compare epochs… | Cloud-to-cloud distance… |
| Export | Export LAS/LAZ…, Export processing report…, Export orthophoto…, Export section…, Export E57… | Export LAS/LAZ… |

Preferences keeps its place at the rail's foot (board 10, DS §6 C).

Grouping choices:

- **Click-select is not a tool.** Plan 07 builds it into Navigate (click a cloud selects it, Shift adds). A separate "select clouds" tool would only duplicate Navigate.
- **Clip box and Section share a group.** Both cut the view with a slab or box; neither selects points, so they stay out of Select. Section is the "profile" tool of the roadmap (round 06).
- **Inspect point joins Measure**, as Photoshop keeps the eyedropper and ruler in one group: both read values from picked points.
- **Measure modes become flyout members.** The round 06 Polyline, Area and Height modes and the proposed Angle (three picks, not on the roadmap; proposed for round 06 beside Polyline) are separate commands that set `Tool::Measure` and its mode. The options bar then shows the mode's name and its snapping settings, not a mode switch.
- **Transform modes.** After plan 07, Move shows the move arrows and Rotate the rotate rings; Scale is a uniform scale handle with no round yet (the Inspector Scale field covers it today), so it stays out of the flyout until built.
- **Georeference joins Register.** It picks control points on the canvas, so it is modal, and it reuses the point-pair solver.
- **A group with one shipped member** draws as a plain button: no triangle, no flyout. Navigate stays that way; Clip until Section ships; Analyse appears on the rail when its first command ships (round 07).

### 2.3 Group button

- 32 × 32, radius 6, icon 20 (`ICON_RAIL`), as the rail today (`TOOL_BUTTON`, `RAIL_GAP`, `RAIL_PADDING`). The rail stays 48 wide.
- **Corner triangle**: a filled right triangle, legs 4 px, in the bottom-right corner, 3 px in from both edges, `INK_2` (`MUTED` when the shown member is disabled, `ACCENT_TEXT` when the button is selected). Drawn only for groups with two or more shipped members.
- **Shows** the group's shown member: its icon, its name and key in the tooltip, its disabled reason.
- **Selected** (`SELECTED` fill, `ACCENT_TEXT` icon) when the active tool belongs to the group. Command groups never show selected.
- **Click** runs the shown member (`run_command`).
- **Opens the flyout**: press and hold for 300 ms, right-click, or a click inside the 10 × 10 px corner zone around the triangle. A held press that opens the flyout does not also run the shown member.
- A disabled shown member makes the click do nothing, but the flyout still opens, so another member can be chosen.
- Tooltip: line 1 "Name  Key"; line 2 the disabled reason when there is one (DS §4). Groups with a flyout add a last line in `MUTED`: "Hold or right-click for 3 more". The shared `icon_button` painter (section 6, task 4) draws rail, flyout trigger and view bar alike.

### 2.4 Flyout

- A popover opening to the right of the button, top-aligned with it, 4 px gap: DS menu style (radius 8, `SURFACE`, one shadow), 6 px padding, at least 220 wide.
- One row per shipped member, in group order: a 6 px `ACCENT` dot for the shown member (empty column otherwise), icon 16, label, right-aligned key cap. Disabled rows are `MUTED` and give their reason on hover. These are the existing `menu_command` rows with an icon and the dot column added.
- Clicking a row runs that member, makes it the group's shown member, and closes the flyout. Esc, a click outside, or opening another flyout closes it.
- Keyboard: rows take Tab focus in order with the `ACCENT` focus ring; Enter or Space runs the focused row.
- Planned members are not listed. Board 10 draws them dashed only to show where they will go.

### 2.5 Keys and cycling

One rule, the Photoshop convention with direct keys kept:

- **A tool's own key selects that tool** and makes it its group's shown member: Esc Navigate, L Lasso select, P Plane, C Clip box, S Section, T Move, M Distance, I Inspect point, R Align by pairs.
- **Shift plus the key of any tool in a group selects the next member of that group** after the shown one, wrapping, skipping disabled members, and makes it shown. So Shift L toggles Lasso and Plane, Shift M walks Distance, Polyline, Area, Height, Angle, Inspect point, and Shift R walks Align by pairs, Fine align, Georeference.
- Members without their own key (Rotate, Scale, Polyline, Area, Height, Angle, Fine align, Georeference) are reached by Shift cycling, the flyout, the Tools menu and the palette.
- The split plan's `Shift R` for Fine align becomes "next Register tool". Right after Align by pairs (the shown member) it still lands on Fine align, so the split plan's message "Shift R refines it" stays true. DS §13 lists the row as "Shift R  Next Register tool".
- Command groups have no cycling keys; their members keep their own keys (Enter, Ctrl E).
- Free today: Shift L, P, C, S, T, M, I. The only other Shift bindings are Ctrl Shift S and Shift F, which this rule does not touch (F is not a tool key).

### 2.6 Rail overflow

Full rail at round 09: 10 group buttons, 1 divider and Preferences, about 400 px. It fits the 1000 px reference window with room to spare. Below about 560 px of height the rail becomes a vertical `ScrollArea` with no visible scrollbar; there is no second overflow design.

## 3. Buttons and members

Status values: **exists** (command in `main`; "icon new" when it needs an icon), **queued (split)**, **queued (handles)** or **queued (click-select)** for round 05 plans 06 and 07, and **planned NN** for the roadmap round that builds it; **proposed** has no round yet and needs the owner. Icons are `egui_phosphor::regular` constants, checked against egui-phosphor 0.11.0. Ids in `code` exist; ids in *italics* are named here for the round that builds them.

| Group | Member | Icon | Command id | Key | Status |
|---|---|---|---|---|---|
| Navigate | Navigate | `HAND` | `Tool(Navigate)` | Esc | exists; click-select queued (click-select) |
| Select | Lasso select | `LASSO` | `Tool(Lasso)` | L | exists |
| Select | Plane | `POLYGON` | `Tool(Plane)` | P | exists |
| Clip | Clip box | `BOUNDING_BOX` | `Tool(Clip)` | C | exists |
| Clip | Section | `KNIFE` | *`Tool(Section)`* | S | planned 06 |
| Transform | Move | `ARROWS_OUT_CARDINAL` | `Tool(Transform)`, then *`TransformMode(Move)`* | T | exists; arrows queued (handles) |
| Transform | Rotate | `ARROW_CLOCKWISE` | *`TransformMode(Rotate)`* | | queued (handles) |
| Transform | Scale | `RESIZE` | *`TransformMode(Scale)`* | | proposed |
| Measure | Distance | `RULER` | `Tool(Measure)`, then *`MeasureMode(Distance)`* | M | exists |
| Measure | Polyline | `PATH` | *`MeasureMode(Polyline)`* | | planned 06 |
| Measure | Area | `RECTANGLE_DASHED` | *`MeasureMode(Area)`* | | planned 06 |
| Measure | Height | `ARROW_LINE_UP` | *`MeasureMode(Height)`* | | planned 06 |
| Measure | Angle | `ANGLE` | *`MeasureMode(Angle)`* | | proposed (06) |
| Measure | Inspect point | `INFO` | `Tool(Inspect)` | I | exists |
| Register | Align by pairs | `CROSSHAIR` | *`Tool(AlignPairs)`* | R | queued (split) |
| Register | Fine align (ICP) | `INTERSECT` | `Tool(Register)` | | queued (split) |
| Register | Georeference | `GLOBE_HEMISPHERE_WEST` | *`Tool(Georeference)`* | | planned 06 |
| Filters | Statistical outlier removal… | `FUNNEL` | `Filter(0)` | | exists, icon new |
| Filters | Radius outlier removal… | `CIRCLE_DASHED` | `Filter(1)` | | exists, icon new |
| Filters | Small-cluster removal… | `CIRCLES_THREE` | `Filter(2)` | | exists, icon new |
| Filters | Subsample… | `DOTS_NINE` | *`Subsample`* | | planned 07 |
| Filters | Compute normals… | `ARROW_FAT_UP` | *`ComputeNormals`* | | planned 07 |
| Filters | Thin overlaps… | `STACK_SIMPLE` | *`ThinOverlaps`* | | planned 07 |
| Classify | Assign last class | `TAG` | `AssignLastClass` | Enter | exists, icon new |
| Classify | Restore all deleted | `ARROW_COUNTER_CLOCKWISE` | `RestoreAllDeleted` | | exists, icon new |
| Classify | Ground (cloth simulation)… | `MOUNTAINS` | *`Filter(k)`* | | planned 08 |
| Classify | Height above ground… | `ARROWS_DOWN_UP` | *`Filter(k)`* | | planned 08 |
| Classify | Vegetation… | `TREE` | *`Filter(k)`* | | planned 08 |
| Classify | Segment walls, floors, roofs… | `BUILDINGS` | *`Segment`* | | planned 08 |
| Analyse | Cloud-to-cloud distance… | `GIT_DIFF` | *`CloudToCloud`* | | planned 07 |
| Analyse | M3C2 distance… | `ARROWS_VERTICAL` | *`M3c2`* | | planned 07 |
| Analyse | Detect planes… | `SQUARES_FOUR` | *`DetectPlanes`* | | planned 07 |
| Analyse | Flatness and verticality | `LINE_VERTICAL` | *`Flatness`* | | planned 07 |
| Analyse | Contours… | `WAVES` | *`Contours`* | | planned 08 |
| Analyse | Compare epochs… | `CALENDAR` | *`CompareEpochs`* | | planned 09 |
| Export | Export LAS/LAZ… | `EXPORT` | `ExportLas` | Ctrl E | exists |
| Export | Export processing report… | `FILE_TEXT` | `ExportReport` | | exists |
| Export | Export orthophoto… | `IMAGE_SQUARE` | *`ExportOrtho`* | | planned 06 |
| Export | Export section… | `LINE_SEGMENTS` | *`ExportSection`* | | planned 06 |
| Export | Export E57… | `FILE_ARROW_UP` | *`ExportE57`* | | planned 09 |
| View bar | Fit selected | `FRAME_CORNERS` | `FitSelected` | F | exists, button new |
| View bar | Fit all, Perspective, Orthographic, Eye-dome lighting, Display | as today | as today | as today | exists |

Notes:

- Icon revision 2 ([tool-icons.md](../../../design/tool-icons.md)) replaces 16 icons in this table; that file wins where they differ.
- Registration icons follow the split plan (Align by pairs `CROSSHAIR`, Fine align `INTERSECT`); revision 1's `MAGNET` for Fine align is withdrawn and `MAGNET` now marks the Fine align panel.
- Height above ground moves from `ARROW_LINE_UP` to `ARROWS_DOWN_UP`, because the Height measure takes `ARROW_LINE_UP`.
- Transform history and Georeference were command-bar buttons in revision 1. History is now a panel (section 4); Georeference joins the Register group.
- Left out on purpose, each still in menus and the palette: open, save and their variants, undo and redo, the Select menu, New class, Assign to ▸, Reset transform, Reset clip box, Front, Side and Top views (view cube, keys 1, 3, 7), Filters guide, Help and Diagnostics.

## 4. Panels

### 4.1 Library: `egui_dock` 0.18

`egui_dock` 0.18.0 depends on `egui = "0.33"` (default features off), `duplicate` and `paste`; MIT; Rust 1.85. Its optional `serde` feature derives serialisation for the dock state and turns on `egui/serde`. `serde` and `serde_json` are already dependencies of `cirrus-app`. Later `egui_dock` releases (0.19 to 0.23) follow later egui versions, so an egui upgrade must wait for the matching `egui_dock` release.

What it gives, all used here: tabs grouped in leaves; leaves split horizontally or vertically with draggable separators; tabs dragged between leaves, out into **floating windows** (window surfaces, movable and resizable, kept within `window_bounds`) and back; **leaf collapse** (`show_leaf_collapse_buttons`: a leaf shrinks to its tab bar, in the dock and in a floating window); close buttons per tab with `TabViewer::is_closeable`; `allowed_in_windows` per tab; a `Style` struct for every colour and size; `DockState` serialisable with `serde`.

What it does not give, built here: the **icon strip** (section 4.4), the **Window menu** (section 4.5), and the layout file (section 5).

Why not plain egui: `egui::Window` plus a hand-made dock column gives float and collapse cheaply, but dragging a panel into the dock, between leaves or into a tab group would be a docking framework written from scratch. The owner approved the dependency; it replaces that code.

### 4.2 Where the dock lives

- The rail stays a `SidePanel::left`; the viewport stays the `CentralPanel` with its overlays (view cube, view bar, selection bar, residual legend) unchanged.
- The left `SidePanel` "scene" and the right `SidePanel` "properties" are replaced by one `SidePanel::right("dock")`, resizable, default 320 wide (`DOCK_WIDTH`), range 280 (`INSPECTOR_WIDTH`) to 480 (`PANEL_MAX` raised from 420). `DockArea::show_inside` draws the main surface inside it; floating windows are bounded by the screen rect below the menu and options bars (`window_bounds`).
- At 1600 × 1000 the viewport grows from about 1,010 to 1,230 px wide.

### 4.3 The panels

`enum Panel` is the `egui_dock` tab type. Each panel draws an existing function; none of their contents change here.

| Panel | Icon | Draws | Default place | Closable |
|---|---|---|---|---|
| Scene | `STACK` | `scene_panel` (clouds, opening jobs, "Add clouds" button) | Dock, top leaf | yes |
| Classes | `SWATCHES` | `class_tree` | Dock, middle leaf, first tab | yes |
| Measures | `CLIPBOARD_TEXT` | `measurements_section`; tab title "Measures 3" with the count | Dock, middle leaf | yes |
| Results | `LIST_CHECKS` | Results list (round 06, replaces the roadmap's "Results tab") | Dock, middle leaf | yes |
| Inspector | `SLIDERS_HORIZONTAL` | `inspector` | Dock, bottom leaf, first tab | yes |
| History | `CLOCK_COUNTER_CLOCKWISE` | `history_section` of the selected cloud (split plan); "Select a cloud to see its history" otherwise | Dock, bottom leaf | yes |
| Charts | `CHART_LINE` | today's `charts_window` body | Floating, 560 wide, opened when a chart is first shown | yes |
| Pairs | `LIST_NUMBERS` | split plan's pairs dialog body | Floating at the viewport's top-left inset (where the split plan anchors its dialog) | no; contextual |
| Fine align | `MAGNET` | `register_panel` (steps) | Dock, bottom leaf, as the active tab | no; contextual |

Default main surface: three leaves split vertically, top to bottom 30 % Scene, 25 % Classes | Measures | Results, 45 % Inspector | History.

- **Contextual panels.** Pairs exists only while Align by pairs is the tool, Fine align only while Fine align is. Entering the tool inserts the tab at its last place in this session (else its default) and focuses it; leaving the tool removes it. They have no close button; the user can still move, float or collapse them. Fine align no longer replaces the Inspector; it sits beside it as a tab.
- **Panels stay open** while any tool is active. Only the contextual panels follow the tool.
- **Tabs** show the panel name only (DS label style, `INK_2`, active `INK` on `SURFACE` with a 2 px `ACCENT` underline). Icons appear in the icon strip and the Window menu.
- **Collapse**: each leaf's collapse button folds the leaf to its tab bar; the other leaves take the space. In a floating window the same button folds the window to its tab bar. Clicking a tab of a collapsed leaf expands it.
- **Close**: the tab's close button (hover-only, `X`, 16) closes the panel. Reopen from the Window menu.
- **Float and dock**: drag a tab out of the dock to float it; drag a floating window's tab onto a leaf, or onto a leaf edge to split, to dock it. `egui_dock`'s drop overlay is styled `ACCENT` at 20 % over `SURFACE`. The tab context menu (right-click) offers "Float" and "Close" (`tab_context_menus`).
- **Style** comes from one `theme::dock_style()` that maps every `egui_dock::Style` colour to DS tokens (`CANVAS` tab bar, `SURFACE` body, `DIVIDER` separators, `ACCENT` focus and drop hints) and sets tab bar height 28 and separator width 1. The conformance test `no_colour_literals_outside_theme` covers it.

### 4.4 Icon strip

- A `CARET_DOUBLE_RIGHT` button at the right end of the dock's top tab bar row ("Collapse panels to icons") shrinks the dock column to a 40 px strip (`DOCK_STRIP_WIDTH`). `CARET_DOUBLE_LEFT` at the strip's top expands it again. Both run `Command::TogglePanelIcons`.
- The strip shows one 32 × 32 icon button per docked panel, in dock order, with a 1 px `DIVIDER` rule between leaves. Tooltip: the panel name.
- Clicking an icon opens that panel as a **popover** to the left of the strip: 300 wide, up to 70 % of the window high, DS popover style, the panel's own content with its name in label caps on top. Another click on the icon, Esc, or a click outside closes it. Only one popover at a time. The icon of the open popover is `SELECTED`.
- Floating windows are not affected by the strip; they stay where they are.

### 4.5 Window menu

A new top-level **Window** menu between Tools and Help, as Photoshop and Rhino have:

- One checkbox row per closable panel, with its icon: Scene, Classes, Measures, Results (from round 06), Inspector, History, Charts. Checked means the panel is open somewhere. Ticking a closed panel reopens it as a floating window near the dock's left edge; unticking closes it. Each row runs `Command::TogglePanel(Panel)`, which the palette finds as "Show History panel" or "Hide History panel".
- Separator, "Collapse panels to icons" (check row, `Command::TogglePanelIcons`).
- Separator, "Reset layout" (`Command::ResetLayout`): restores the default dock, expands the column, resets every group's shown member, and saves. It asks nothing; Ctrl Z does not undo it (layout is not scene data).

No panel has a default key; DS §13 is unchanged apart from the Shift cycling rows.

## 5. Layout persistence

- One per-user file, `%LOCALAPPDATA%\Cirrus\layout.json`, beside the debug-mode marker in `dev_log::data_dir`. It replaces revision 1's `toolbars.txt`.
- Content (serde_json):

  ```json
  { "version": 1,
    "dock": <egui_dock::DockState<Panel>>,
    "icons": false,
    "dock_width": 320.0,
    "shown": { "select": "lasso", "measure": "area", "register": "align_pairs" } }
  ```

  `dock` holds which panels are open, the leaf tree and its fractions, tab order, active tabs, collapsed leaves, and every floating window's rectangle and collapsed state. `shown` maps a group id to a member id; ids are stable snake_case strings, not enum indices.
- Contextual panels (Pairs, Fine align) are stripped before saving.
- **Write** when the layout differs from the last written one, checked on frames where a pointer button was released and after any layout command; at most one write per release. A write failure shows "Layout not saved: {error}" in the status line and keeps the in-memory layout.
- **Read** at start. Missing file: the default layout. Unknown version, a parse error, or a panel or member id this build does not know: the default for the part that failed (the whole dock, or that group's shown member), and "Layout reset: {reason}" in the status line once.
- Floating windows saved outside the current screen are clamped into `window_bounds` on the first frame.
- Layout is per user, not per scene. No eframe persistence feature.

## 6. Accessibility and design-system rules

- Hit targets 32 × 32 for rail, flyout trigger, strip and view bar buttons; flyout rows 28 high (menu rows).
- Every rail button reports `WidgetInfo::labeled(Button, enabled, label)` with its shown member's label; flyout rows are menu rows with their label; strip icons report the panel name. `egui_kittest` finds each by name.
- Keyboard: every member has a menu entry and a palette entry; tools have keys or Shift cycling; panels have Window menu entries. The flyout and the icon-strip popover take Tab focus and close on Esc.
- Status is never colour alone: the group triangle marks a group, the dot marks the shown member, disabled is `MUTED` plus a reason.
- Colours only from `theme.rs`. New constants: `DOCK_WIDTH` 320, `DOCK_STRIP_WIDTH` 40, `DOCK_TAB_HEIGHT` 28, `GROUP_TRIANGLE` 4, `GROUP_HOLD` 300 ms, `PANEL_MAX` 480.
- One icon, one meaning: no glyph is used by two commands across the rail, flyouts, view bar and Window menu (Perspective and Orthographic share one command).

Design-system changes, made in the implementation plan's last task under "How to change this file":

- §4 chrome sizes: dock width and strip width; tab bar 28; group triangle.
- §5 icon map: the "icon new" glyphs of section 3, the panel icons of section 4.3, `ARROWS_DOWN_UP` for Height above ground.
- §6 layout regions: D (left panel) and F (Inspector) merge into one region "D. Dock" on the right; C (rail) gains groups and the command section; the window anatomy becomes menu bar, options bar, main row (rail, viewport, dock), status line.
- §7 menus: add the Window menu; Tools menu lists every tool member in group order with separators between groups.
- §9: tool rows for the new members when their rounds build them.
- §13 keys: Shift + tool key rows ("Shift L  Next Select tool", …, "Shift R  Next Register tool").
- New §16 "Tools and panels": sections 2, 4 and 5 of this file.

Divergence rows to add when the plan starts (next free IDs then; another plan may be adding rows):

| Board, rule | Design says | App does | Cause |
|---|---|---|---|
| 10 Toolbars, grouped rail | One button per group with triangle, flyout and Shift cycling | One button per tool, no groups | missing feature |
| 10 Toolbars, dock | Panels dock, float, collapse and close; right column only | Fixed left and right side panels | missing feature |
| 10 Toolbars, icon strip | Dock collapses to a 40 px icon strip with popovers | No icon strip | missing feature |
| 10 Toolbars, layout file | Layout and shown tools remembered per user; Reset layout | Not built | missing feature |
| 04 Icons, button states (DS §4) | A disabled button keeps its name and key in the tooltip and adds the reason | The rail's tooltip shows only the reason | behaviour |
| 01 Workspace, view bar | View bar has Fit selected | View bar starts at Fit all | missing feature |

Each row is closed by the task that builds it.

## 7. Test approach

All in the existing gate (`cargo fmt`, `clippy -D warnings`, `cargo test --workspace`), snapshots `#[ignore]`d like today's.

- **Registry (unit, `commands.rs`).** `RAIL_GROUPS` is a `const` list of `(RailGroup, &[Command])` next to `MENUS`. Tests: every member has an icon and a label; every member is reachable from `MENUS`; no command is in two groups or on both the rail and the view bar; no icon is used by two commands across rail, view bar and Window menu; every group has a stable id and every member a stable id, unique.
- **Cycling (unit).** `next_in_group(group, shown, state)`: wraps, skips disabled members, returns the shown member when it is the only enabled one; Shift R from Align by pairs gives Fine align.
- **Keys.** `keyed_lists_every_shortcut` and `sheet_lists_every_shortcut` gain the Shift rows; `TogglePanel`, `TogglePanelIcons` and `ResetLayout` have no key.
- **Layout file (unit).** Round trip of the default and of a layout with a floating, collapsed Charts window; contextual panels stripped; unknown version, broken JSON and unknown ids fall back per part; a saved off-screen window is clamped.
- **Kittest (ignored where they render).** Rail buttons labelled; right-click on Select opens a flyout listing Lasso select and Plane; clicking Plane makes Plane the tool and the shown member; Shift L cycles back; dock tabs found by name; TogglePanel(History) closes and reopens it; entering Align by pairs adds Pairs, leaving removes it.
- **Snapshots.** `rail_groups` (Measure shown as Area), `rail_flyout_measure`, `rail_disabled_tooltip`, `dock_default` at 1600 × 1000, `dock_floating_collapsed` (Charts floating and collapsed, Classes leaf collapsed), `dock_icon_strip` and `dock_strip_popover`, `menu_window`.
- **Conformance.** `icon_buttons_have_tooltips` and `no_colour_literals_outside_theme` scan the new code unchanged.
- **Real app.** `cargo run -p cirrus-app -- --open <octree> --screenshot .shots/panels.png` at 1600 × 1000, checked against board 10.

## 8. Implementation plan outline

One plan, written after round 05 plan 07 (handles and click-select) is merged, so the rail it touches already has the split tools and the handle modes. Five tasks, each a commit with the gate green.

1. **Dock with egui_dock.** Add `egui_dock = { version = "0.18", features = ["serde"] }`; `Panel`, the `TabViewer`, `theme::dock_style()`; Scene, Classes, Measures, Inspector and History as tabs in `SidePanel::right("dock")`; remove the left panel and `LeftTab`. First step is a spike that confirms in a kittest harness that a tab dragged out of `show_inside` floats over the viewport and that leaf collapse works in a vertical split; if either fails, the task stops and reports before going on. Check: `dock_default` snapshot, kittest tabs by name, real-app screenshot; existing Inspector and Scene tests pass with the new harness lookup.
2. **Floating, contextual and closable panels; Window menu.** Charts, Pairs and Fine align as tabs (Charts floating on first chart, Pairs floating at the split plan's anchor, Fine align beside Inspector); remove `charts_window`'s own `egui::Window` and the pairs `Area`; `TogglePanel`, `TogglePanelIcons`, `ResetLayout`; Window menu; icon strip and its popover. Check: `dock_floating_collapsed`, `dock_icon_strip`, `dock_strip_popover`, `menu_window` snapshots; contextual and toggle kittests.
3. **Layout file.** `layout.json` load and save (section 5), dock width, status messages, reset. Check: layout unit tests; manual check that a restart restores a floating collapsed Charts window.
4. **Grouped rail.** Shared `icon_button` (tooltip name, key, reason, "Hold or right-click for n more"; closes the rail tooltip divergence); `RailGroup`, `RAIL_GROUPS`, member ids, "icon new" icons; group button with triangle, hold, right-click and corner-click; flyout; shown member per group saved in the layout file; Shift cycling in `handle_shortcuts`; Filters, Classify and Export command groups; Fit selected on the view bar; Tools menu regrouped. Check: registry and cycling unit tests, flyout kittests, `rail_groups`, `rail_flyout_measure`, `rail_disabled_tooltip` snapshots.
5. **Docs.** Design-system edits of section 6, divergence rows closed, viewer guide (rail groups, flyouts, Shift cycling, dock, Window menu, Reset layout), board 10 compared with the snapshots. Check: `keyboard_map_is_bound_or_logged` and the docs tests pass.

Later rounds add their members in the commit that adds the command, plus their row in the registry test data; no further toolbar or panel plan.

## 9. Decisions for the owner

Each is decided here so work can proceed; overrule any before the plan is written.

1. **Photoshop-style grouped rail** replaces revision 1's three-bar model. Tool groups: Navigate, Select, Clip, Transform, Measure, Register; command groups below one divider: Filters, Classify, Analyse, Export.
2. **Command bar dropped**, with View > Toolbars. Open, save, undo and redo stay in menus and on keys; the History panel shows the steps; selection actions stay on the selection bar.
3. **One cycling rule**: a tool's own key selects it; Shift plus any key of the group selects the next member. Shift R becomes "next Register tool" (still Fine align right after Align by pairs).
4. **Click-select stays in Navigate**, not a separate tool; Clip box and Section form their own Clip group rather than joining Select; Inspect point joins Measure; Georeference joins Register.
5. **Measure and Transform modes become flyout members** (separate commands that set the tool and its mode); the options bar keeps the settings but loses the mode switch. Angle measure is proposed for round 06; Scale handle has no round.
6. **`egui_dock` 0.18** (egui 0.33, MIT, `serde` feature) for docking, tabs, floating windows and leaf collapse. Cost: one dependency plus two small proc-macro crates, egui upgrades wait on its release, and its default look needs one token-mapped style. The icon strip, Window menu and layout file are our code (about 250 lines together).
7. **One dock, on the right.** The left side panel goes; Scene, Classes and Measures move right, Photoshop style, and the viewport gains about 220 px. The dock can split into leaves and tabs, and panels float anywhere.
8. **Contextual panels**: Pairs and Fine align appear with their tool and leave with it; all other panels stay open while any tool is used. Fine align no longer replaces the Inspector.
9. **New Window menu** for panels, icon mode and Reset layout; no panel keys.
10. **Layout file** `layout.json` per user, not per scene, written on change; Reset layout asks nothing and is not undoable.
11. **No placeholder buttons**: planned members appear when their command ships; board 10 draws them dashed only as a roadmap.
12. **Schedule**: one plan of five tasks after round 05 plan 07.
