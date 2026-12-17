# Plan 02 — Dock panels, grouped tool rail and tool icons Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Panels become `egui_dock` tabs in one right-hand dock that can tab, split, float, collapse, close and shrink to an icon strip, with a Window menu and a per-user layout file; the tool rail becomes Photoshop-style group buttons with flyouts and Shift cycling; the revised tool icons ship, including six custom glyphs in a small fallback font.

**Architecture:** `egui_dock` 0.18 draws a `DockState<Panel>` inside `SidePanel::right("dock")`; the viewport stays the `CentralPanel` and its render path is not touched. A `PanelViewer` borrows the app and dispatches each `Panel` to the existing section function. Panel state that follows app state (contextual Pairs and Fine align, Charts, a focus request) is reconciled once per frame by `sync_panels`, after the dock is drawn, so no code mutates the dock while it is lent to `DockArea`. The rail reads a `const RAIL_GROUPS` registry next to `MENUS`; a pure `layout.rs` module owns the layout file format, its per-part fallbacks and window clamping.

**Tech Stack:** Rust; egui/eframe 0.33.3, `egui_dock` 0.18.0 (`serde` feature, new), `egui_kittest` 0.33.3, `egui-phosphor` 0.11, serde/serde_json; Python 3 with `picosvg` and `fontTools` by hand for the icon font only.

**Spec:** [toolbars.md](../../../specs/done/round-06/toolbars.md) revision 2 (binding; section numbers below refer to it) and [tool-icons.md](../../../design/tool-icons.md) (wins over toolbars.md section 3's Icon column). Boards 00, 04, 09, 10 in the design boards artifact. Repo rules: [AGENTS.md](../../../../AGENTS.md).

## Decisions for the owner

Owner decisions taken as given: `egui_dock` approved; Photoshop/Rhino grouped tools with flyouts; panels dock, float, tab and collapse; layout persisted; Reset layout. Calls made here:

- **Six tasks, spike first.** Task 1 is the spec's spike on its own commit, kept as permanent regression tests of the `egui_dock` behaviour we rely on. It also checks that floating windows keep drawing while the main surface is empty, which the icon strip needs.
- **Spike fallback rulings** (apply, log in PROGRESS rulings, carry on): if a tab cannot float out of `show_inside`, panels float through a "Float" tab-menu item into our own collapsible `egui::Window`, and docking back is the window's "Dock" button, not a drag. If leaf collapse fails, dock leaves do not collapse (floating windows still do). If floating windows vanish with an empty main surface, icon mode hides floating windows too. Each fallback adds a divergence row. If `egui_dock` 0.18 cannot build against egui 0.33.3 at all, stop and report: the spec rules out hand-made docking.
- **The viewport is not a dock tab.** Spec section 4.2 keeps it the `CentralPanel`, so the wgpu render path, overlays and picking are unchanged; only its width grows.
- **Task order: grouped rail (Task 4) before the layout file (Task 5)**, against the spec's outline. The layout file then validates every saved id, dock and shown member alike, in one module.
- **No Results panel.** It is a round 06 feature that has not shipped; no placeholder tab. The middle leaf is Classes | Measures.
- **Charts stays tied to the existing `charts` state.** "Charts…" opens it (floating, 560 wide); closing the tab, the session ending or its pairs failing closes it, as today. Window > Charts is disabled without a charted session ("Charts open from Align by pairs or Fine align"). Esc no longer closes it; it is a panel now.
- **Contextual panels remember their last place for the session only**: the main-surface leaf they were in (if it is still a leaf) or their floating rect. They are never saved.
- **Dock tabs are labelled for kittest** by setting `WidgetInfo` in `TabViewer::on_tab_button`, because `egui_dock` sets none.
- **The icon-strip toggle is painted over the dock's top-right corner** (28 × 28), not in an extra header row; tabs that overflow the top leaf scroll under it. `ponytail:` comment names that.
- **Icon mode swaps the main surface out** for an empty tree while it draws the strip, so floating windows keep showing; the tree is put back after the frame.
- **One shared tooltip text, not one shared painter.** `command_tooltip` builds "Name  Key", the reason and "Hold or right-click for n more" for rail, flyout and view bar; the rail keeps its own painter (it draws the triangle), the view bar keeps its egui button. This closes the rail tooltip divergence.
- **Snapshot `rail_groups` shows Register as Fine align**, not Measure as Area (Area has not shipped). `rail_flyout_measure` lists today's Measure members, Measure and Inspect.
- **Labels stay** ("Measure", "Inspect", "Transform"); renaming to Distance and Inspect point is the measure-modes round's job.
- **Transform group members are Move and Rotate** (`TransformMode`). T still runs `Tool(Transform)` and keeps the last mode. A tool group's shown member follows the active tool every frame, so keys, menus and the palette all update it.
- **Shift cycling keys**: Select L, P; Clip C; Transform T; Measure M, I; Register R. `Tool(Register)` loses its own Shift R binding. The sheet and DS section 13 list one row per group with two or more members: Shift L, Shift T, Shift M, Shift R.
- **Layout file only in real runs.** `CirrusApp::launch` reads and writes it; `CirrusApp::new` (all tests) and capture runs (`--screenshot`) use the default layout and never touch the user's file.
- **Reset layout resets the dock width** by one frame of `exact_width(DOCK_WIDTH)`, since egui keeps panel widths in its own memory.
- **Icons now.** Plane `PARALLELOGRAM`, Clip box `CUBE_TRANSPARENT`, Fine align `MAGNET`, plus the "icon new" glyphs of the Filters and Classify members and Fit selected. The six custom glyphs ship in `cirrus-icons.ttf` now although their commands are planned; a glyph test and a snapshot prove the font loads. The font is built by hand (`pip install picosvg fonttools`), never by cargo.
- **The rail always sits in a `ScrollArea` with a hidden scrollbar**, instead of switching below 560 px.
- **No Preferences button** is added: the app has none at the rail foot today.

## Global Constraints

- egui/eframe 0.33.3 and wgpu 27 pins stay. One new dependency: `egui_dock = { version = "0.18", features = ["serde"] }` in `crates/cirrus-app/Cargo.toml`. No `build.rs`, no build-time Python.
- New files: `crates/cirrus-app/tests/dock_behaviour.rs` (Task 1), `crates/cirrus-app/src/app/dock.rs` (`mod dock;` and `pub use dock::Panel;` in `app.rs`, Task 2), `crates/cirrus-app/src/layout.rs` (`pub mod layout;` in `lib.rs`, Task 5), `crates/cirrus-app/src/icons.rs` (`pub mod icons;`, Task 6), `crates/cirrus-app/assets/icons/*.svg`, `crates/cirrus-app/assets/fonts/cirrus-icons.ttf`, `scripts/build-icon-font.py` (Task 6).
- No colour literals outside `theme.rs` (`no_colour_literals_outside_theme`). New `theme.rs` constants: `DOCK_WIDTH: f32 = 320.0`, `DOCK_STRIP_WIDTH: f32 = 40.0`, `DOCK_TAB_HEIGHT: f32 = 28.0`, `GROUP_TRIANGLE: f32 = 4.0`, `GROUP_HOLD: f64 = 0.3` (seconds), `PANEL_MAX` 420 → 480. `LEFT_PANEL_WIDTH` and `LEFT_PANEL_MIN` are removed with the left panel.
- The dock is lent to `DockArea` with `std::mem::replace(&mut self.dock, DockState::new(Vec::new()))` and put back right after `show_inside`. Code that runs inside a tab never edits `self.dock`; it sets app state (`charts`, `panel_focus`) that `sync_panels` applies after the dock.
- Panel ids (serde, `snake_case`): `scene`, `classes`, `measures`, `inspector`, `history`, `charts`, `pairs`, `fine_align`. Group ids: `navigate`, `select`, `clip`, `transform`, `measure`, `register`, `filters`, `classify`, `export`. Member ids: `navigate`, `lasso`, `plane`, `clip_box`, `move`, `rotate`, `distance` (`Tool(Measure)`), `inspect_point`, `align_pairs`, `fine_align`, `statistical_outlier`, `radius_outlier`, `small_cluster`, `assign_last_class`, `restore_all_deleted`, `export_las`, `export_report`.
- Panel icons: Scene `STACK`, Classes `SWATCHES`, Measures `CLIPBOARD_TEXT`, Inspector `SLIDERS_HORIZONTAL`, History `CLOCK_COUNTER_CLOCKWISE`, Charts `CHART_LINE`, Pairs `LIST_NUMBERS`, Fine align `MAGNET`.
- Copy (exact):
  - Window menu: rows `Scene`, `Classes`, `Measures`, `Inspector`, `History`, `Charts`; `Collapse panels to icons`; `Reset layout`. Palette: `Show {name} panel` / `Hide {name} panel`.
  - Strip buttons: `Collapse panels to icons` (`CARET_DOUBLE_RIGHT`), `Expand panels` (`CARET_DOUBLE_LEFT`).
  - Tab titles: panel name; Measures with a count `Measures 3`. History with no single selected cloud: `Select a cloud to see its history`. Charts with nothing to chart: `Charts appear here while Align by pairs or Fine align has a result.`
  - Window > Charts disabled reason: `Charts open from Align by pairs or Fine align`.
  - Rail tooltip: line 1 `{label}  {key}` (two spaces; no key: label only); line 2 the disabled reason; last line, groups with a flyout: `Hold or right-click for {n} more`.
  - Sheet rows: `Next Select tool` `Shift L`, `Next Transform tool` `Shift T`, `Next Measure tool` `Shift M`, `Next Register tool` `Shift R`.
  - Status line (through `edit_tool.message`): `Layout not saved: {error}`, `Layout reset: {reason}` with reasons `unknown version {n}`, `{serde error}`, `unknown tool {id}`.
- Gate per AGENTS.md: `cargo fmt --all --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace`. Tasks 2, 3, 4 and 6 also run `cargo test --workspace -- --ignored`.
- **Snapshots.** Refresh with `UPDATE_SNAPSHOTS=1 cargo test -p cirrus-app <name> -- --ignored`. Open every changed PNG before committing, confirm it shows only that task's listed change, and name the refreshed files in the commit body. A diff outside the list is a bug, not a refresh.
- Keyboard shortcuts stay as they are except the Shift cycling rows and Shift R's new meaning.
- Each task commit sets its row in [PROGRESS.md](PROGRESS.md) to `done` with the short SHA; a final docs commit fills SHAs and records rulings, as in plan 01.

## Review Focus

- A contextual panel the user floated must leave with its tool and leave no empty window behind — `leaving_align_removes_a_floating_pairs_window` (Task 3).
- Closing every closable panel, then Reset layout, must restore the default without a panic or a stray empty window — `reset_layout_after_closing_everything` (Task 3).
- Typing a capital letter in a text field must not cycle a group — `shift_cycling_ignores_text_fields` (Task 4).
- A held press that opens a flyout must not also run the shown member — `holding_a_group_opens_the_flyout_without_running` (Task 4).
- A layout saved on a larger monitor must not put a floating window off screen — `off_screen_windows_are_clamped` (Task 5).

---

### Task 1: Spike — egui_dock in a side panel

**Files:**
- Modify: `crates/cirrus-app/Cargo.toml` (add `egui_dock`), `Cargo.lock`
- Create: `crates/cirrus-app/tests/dock_behaviour.rs`

**Interfaces:**
- Produces: confirmation (or a recorded fallback ruling) that `DockArea::show_inside` in a `SidePanel::right` floats a dragged tab over the central area, collapses a leaf in a vertical split, and keeps window surfaces drawing when the main surface is empty.

- [ ] **Step 1: Add the dependency.** `egui_dock = { version = "0.18", features = ["serde"] }`; `cargo tree -p cirrus-app -i egui` shows one egui, 0.33.3.
- [ ] **Step 2: Write the three tests.** A `Harness::new_state` app that adds `SidePanel::right("dock").exact_width(320.0)` with `DockArea::new(state).id(Id::new("dock")).show_leaf_collapse_buttons(true).window_bounds(ctx.content_rect()).show_inside(ui, &mut Viewer)`, then an empty `CentralPanel`, on a 1000 × 700 harness. `DockState<String>` starts with tabs `["A", "B"]` split below at 0.5 into `["C"]`. `Viewer` labels tabs in `on_tab_button` with `WidgetInfo::labeled(WidgetType::Button, true, title)`.
  - `a_tab_dragged_out_of_a_side_dock_floats`: press on tab `B` (rect from `harness.get_by_label("B")`), move in about 10 `PointerMoved` steps with `harness.run()` between them to (300, 300), release. Assert `state.surfaces_count() == 2` and `B` is found in a window surface (`find_tab(&"B".into())` surface index ≠ `SurfaceIndex::main()`).
  - `a_leaf_collapses_in_a_vertical_split`: click 12 px right and 14 px down from the top leaf's `rect.left_top()` (the 24 px collapse button). Assert that leaf `is_collapsed()` and the lower leaf's `rect.height()` grew by more than 200.
  - `windows_show_while_the_main_surface_is_empty`: `add_window(vec!["W".into()])`, then each frame `std::mem::replace(state.main_surface_mut(), Tree::new(Vec::new()))` before `show_inside` and put it back after. Assert `harness.get_by_label("W")` is found and the main tree still holds `A`, `B`, `C`.
- [ ] **Step 3: Run** `cargo test -p cirrus-app --test dock_behaviour`. Expected: 3 passed. A failure is a finding, not a bug to patch around: retry once with a different pointer path, then apply the matching fallback ruling from Decisions, write it in PROGRESS rulings, and keep the test asserting the behaviour that does work.
- [ ] **Step 4: Gate, then commit** `test: spike egui_dock floating and leaf collapse` with PROGRESS row 1.

### Task 2: The dock

**Files:**
- Create: `crates/cirrus-app/src/app/dock.rs`
- Modify: `crates/cirrus-app/src/app.rs` (fields, `LeftTab` removed, `update` panel layout), `crates/cirrus-app/src/app/panels.rs` (`left_panel` removed, `set_tool`, `inspector` loses its `history_section` call), `crates/cirrus-app/src/theme.rs`, `crates/cirrus-app/tests/ui_snapshots.rs`, `docs/design/divergences.md`

**Interfaces:**
- Produces: `pub enum Panel { Scene, Classes, Measures, Inspector, History }` (`Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize`, `#[serde(rename_all = "snake_case")]`) with `fn name(self) -> &'static str`, `fn icon(self) -> &'static str`, `fn closable(self) -> bool`; `pub(crate) fn default_dock() -> DockState<Panel>`; `CirrusApp::panel_ui(&mut self, ui: &mut egui::Ui, panel: Panel)`; `CirrusApp::dock_panel(&mut self, ui: &mut egui::Ui, bounds: egui::Rect)`; `CirrusApp::sync_panels(&mut self)`; fields `dock: DockState<Panel>`, `dock_rect: egui::Rect`, `panel_focus: Option<Panel>`; `theme::dock_style(style: &egui::Style) -> egui_dock::Style`.

- [ ] **Step 1: Failing tests** in `dock.rs`:
  - `default_dock_has_three_leaves`: main surface leaves in order hold `[Scene]`, `[Classes, Measures]`, `[Inspector, History]`; the first split fraction is 0.30 and the second 0.25 / 0.70.
  - `dock_tabs_are_labelled` (kittest, `app_harness`): `get_by_label` finds `Scene`, `Classes`, `Measures`, `Inspector`, `History`.
  - `measure_tool_focuses_measures`: from `Classes` active, `run_command(Tool(Measure))`, one frame; the middle leaf's active tab is `Measures`.
  - `history_tab_shows_the_selected_cloud`: with no cloud, clicking `History` shows `Select a cloud to see its history`; with `two_cloud_scene` and one selected, the History rows appear there and no longer in the Inspector.
- [ ] **Step 2: Run** `cargo test -p cirrus-app dock`. Expected: FAIL, `Panel` not defined.
- [ ] **Step 3: Implement.** `default_dock` builds `DockState::new(vec![Scene])`, then `split_below(root, 0.30, vec![Classes, Measures])` and `split_below(<new node>, 0.25 / 0.70, vec![Inspector, History])`. `PanelViewer<'a> { app: &'a mut CirrusApp }` implements `TabViewer`: `title` (Measures with count), `ui` → `panel_ui`, `id` → `Id::new(tab)`, `is_closeable` → `closable()`, `on_tab_button` sets the labelled `WidgetInfo`, `scroll_bars` → `[false, true]` (drop the old `ScrollArea` wrappers). `panel_ui` draws: Scene → a header row with the right-aligned Add clouds `icon_button` from `left_panel`, then `scene_panel`; Classes → `class_tree`; Measures → `measurements_section`; Inspector → `register_panel` while `tool == Register` (Task 3 moves it), else `inspector`; History → `history_section` of `scene.selected()` or the empty copy. `dock_panel` lends the dock to `DockArea` with `.id(Id::new("dock")).style(theme::dock_style(..)).show_leaf_collapse_buttons(true).show_leaf_close_all_buttons(false).tab_context_menus(true).window_bounds(bounds)` and translations `eject_button = "Float"`, `close_button = "Close"`; it stores `dock_rect`. `sync_panels` applies `panel_focus` with `find_tab` + `set_active_tab`. In `update`, replace the `scene` and `properties` side panels with `SidePanel::right("dock").default_width(DOCK_WIDTH).width_range(INSPECTOR_WIDTH..=PANEL_MAX)`, `bounds = ctx.available_rect()` taken after the top and bottom bars; call `sync_panels` after it. `set_tool(Measure)` sets `panel_focus = Some(Measures)`. `dock_style` maps: tab bar `CANVAS`, height `DOCK_TAB_HEIGHT`; tab body `SURFACE`; inactive tab text `INK_2`, active `INK` on `SURFACE` with a 2 px `ACCENT` underline; separator `DIVIDER` width 1; focus and drop overlay `ACCENT` (overlay at 20 % alpha via `gamma_multiply(0.2)`); close button colours `INK_3` / `INK`, shown on hover only.
- [ ] **Step 4: Run** `cargo test -p cirrus-app`. Expected: PASS. Tests that clicked the old left-panel tabs now click the dock tab by name; fix them, nothing else.
- [ ] **Step 5: Divergences.** Add the six rows of spec section 6 (next free IDs, expected D-121 to D-126), Decision blank.
- [ ] **Step 6: Snapshots.** Add `dock_default` to `ui_snapshots.rs` with a 1600 × 1000 harness. Refresh every whole-window snapshot (`ui_snapshots.rs`, `dialogs.rs`, `history_panel.rs`, `register_panel.rs`, `long_names`). Allowed change: no left panel; the right dock shows Scene / Classes | Measures / Inspector | History; the viewport is wider; `history_section` is captured from the History tab. Then the real app: `cargo run -p cirrus-app -- --open <octree> --screenshot .shots/dock.png`; if capture fails on this machine, park the hand check in PROGRESS rulings as in plan 01.
- [ ] **Step 7: Gate with `-- --ignored`, commit** `feat: panels in an egui_dock dock` with PROGRESS row 2.

### Task 3: Floating and contextual panels, Window menu, icon strip

**Files:**
- Modify: `crates/cirrus-app/src/app/dock.rs`, `crates/cirrus-app/src/app/charts_window.rs` (window removed, body kept as `charts_panel`), `crates/cirrus-app/src/app/register_panel.rs` (pairs `Area` removed, `pairs_dialog_ui` kept), `crates/cirrus-app/src/app.rs` (Esc idle no longer checks `charts`), `crates/cirrus-app/src/commands.rs`, `crates/cirrus-app/src/app/panels.rs` (Window menu items), `crates/cirrus-app/src/app/palette.rs`, `crates/cirrus-app/tests/ui_snapshots.rs`, `docs/design/divergences.md`

**Interfaces:**
- Consumes: Task 2's `Panel`, `default_dock`, `sync_panels`, `dock_rect`.
- Produces: `Panel::{Charts, Pairs, FineAlign}`; `Command::TogglePanel(Panel)`, `Command::TogglePanelIcons`, `Command::ResetLayout` (no keys; icons `Panel::icon`, `CARET_DOUBLE_RIGHT`, none); `MenuItem::Panels`; `Menu { title: "Window", items: &[MenuItem::Panels, S, I(C::TogglePanelIcons), S, I(C::ResetLayout)] }` between Tools and Help; fields `dock_icons: bool`, `reset_width: bool`, `last_place: HashMap<Panel, Place>` with `enum Place { Leaf(NodeIndex), Floating(egui::Rect) }`; `CirrusApp::reset_layout(&mut self)`.

- [ ] **Step 1: Failing tests** (kittest unless noted):
  - `align_pairs_adds_and_removes_pairs`: entering Align by pairs with two clouds adds a floating `Pairs` tab at the viewport's top-left inset; Esc to Navigate removes it.
  - `leaving_align_removes_a_floating_pairs_window`: the Pairs window is the only tab of its surface; after leaving the tool `surfaces_count()` is back to 1.
  - `fine_align_sits_beside_the_inspector`: entering Fine align puts `FineAlign` in the Inspector's leaf as the active tab; the Inspector tab is still there; leaving removes it. Re-entering after moving it to the Classes leaf puts it back there (`last_place`).
  - `toggle_panel_closes_and_reopens_history`: `TogglePanel(History)` removes it; again adds it as a floating window left of `dock_rect`; Window menu row `History` is checked only while open.
  - `contextual_panels_cannot_close`: `PanelViewer::is_closeable` false for Pairs and FineAlign; they are not in `MenuItem::Panels`.
  - `reset_layout_after_closing_everything`: toggle every closable panel off, float Charts, `ResetLayout`; the dock equals `default_dock()` (compare `iter_all_tabs` lists), `surfaces_count() == 1`, `dock_icons == false`.
  - `icon_strip_lists_docked_panels`: `TogglePanelIcons`; `get_by_label` finds `Scene` … `History` as strip buttons and `Expand panels`; clicking `Inspector` opens its popover (its content's text appears); Esc closes it; a floating History window stays visible throughout.
  - Rewrite `charts_window_follows_the_session` for the panel: "Charts…" adds a floating `Charts` tab; tab titles behave as today; closing the tab clears `charts`; Esc leaves it open and leaves the tool; a refused region removes the tab.
  - Unit, `commands.rs`: `variant_index` gains `TogglePanel` 37, `TogglePanelIcons` 38, `ResetLayout` 39 (count 40); `every_command_in_one_menu` lists the two plain commands; palette test finds `Show History panel` when closed and `Hide History panel` when open.
- [ ] **Step 2: Run** `cargo test -p cirrus-app`. Expected: FAIL on the new variants.
- [ ] **Step 3: Implement.** `sync_panels` grows the state-derived rules: Pairs present iff `tool == AlignPairs && align.is_some()`; FineAlign iff `tool == Register`; Charts iff `charts.is_some()`. Removing a contextual tab records its `Place`; inserting uses it (a `Leaf` that is still a leaf of the main surface, else the default) and focuses the tab. Defaults: Pairs floating at `viewport_rect.left_top() + (VIEWPORT_INSET, VIEWPORT_INSET + SELECTION_BAR_LIFT)`, width `PAIRS_DIALOG_WIDTH`; Charts floating at the viewport's top-right inset, size 560 × 420; FineAlign pushed to the Inspector's leaf (or the first leaf). Floating = `add_window(vec![panel])` then `get_window_state_mut(..).set_position(..).set_size(..)`. Remove empty window surfaces after a removal. `PanelViewer::on_close` for Charts sets `charts = None`. `run_command`: `TogglePanel(p)` closes via `find_tab` + `remove_tab`, or opens it floating at (`dock_rect.left() - DOCK_WIDTH - 8`, `dock_rect.top() + 40`), `DOCK_WIDTH` × 400 (Charts sets `charts = Some(String::new())` instead); `command_state(TogglePanel(Charts))` errs with the copy when closed and no session charts; `TogglePanelIcons` flips `dock_icons`; `ResetLayout` calls `reset_layout` (dock, `dock_icons`, `reset_width = true`, contextual and `last_place` cleared; Task 4 adds shown members, Task 5 the save). The dock side panel uses `exact_width(DOCK_STRIP_WIDTH)` in icon mode and `exact_width(DOCK_WIDTH)` for the one frame after a reset. Icon mode: swap the main surface out (Task 1's pattern) so windows still draw, and paint the strip: `Expand panels` on top, then one 32 × 32 button per main-surface tab in leaf order with a 1 px `DIVIDER` between leaves, each opening `Popup::from_toggle_button_response(..).align(RectAlign::LEFT_START).width(300.0).frame(theme::popover_frame()).close_behavior(CloseOnClickOutside)` with `label_caps(name)`, then `panel_ui` inside a `ScrollArea` at most 70 % of the window high; the open one is drawn selected. Out of icon mode, paint `Collapse panels to icons` at `dock_rect`'s top-right with `ui.put` (`ponytail:` note). Window menu rows are checkboxes with `icon_label`; the palette expands `MenuItem::Panels` to the Show / Hide labels.
- [ ] **Step 4: Run** `cargo test -p cirrus-app`. Expected: PASS.
- [ ] **Step 5: Snapshots.** New: `dock_floating_collapsed` (Charts floating and collapsed, Classes leaf collapsed), `dock_icon_strip`, `dock_strip_popover` (Inspector open), `menu_window`. Refresh the `register_*` snapshots. Allowed change: Pairs is a floating dock window instead of the anchored dialog; Fine align is a tab beside Inspector; Charts is a floating tab, not a titled dialog.
- [ ] **Step 6: Divergences.** Close the dock and icon-strip rows (`fix app`, this commit).
- [ ] **Step 7: Gate with `-- --ignored`, commit** `feat: floating panels, Window menu and icon strip` with PROGRESS row 3.

### Task 4: Grouped rail, Shift cycling and icon swaps

**Files:**
- Modify: `crates/cirrus-app/src/commands.rs`, `crates/cirrus-app/src/app/panels.rs` (`tool_rail`, `TOOLS` and `TOOL_GROUP_STARTS` removed, `handle_shortcuts`, `view_bar`, `command_tooltip`), `crates/cirrus-app/src/app.rs` (field), `crates/cirrus-app/src/app/dock.rs` (`reset_layout` resets shown), `crates/cirrus-app/src/app/palette.rs` (sheet rows), `crates/cirrus-app/tests/ui_snapshots.rs`, `docs/design/divergences.md`

**Interfaces:**
- Consumes: `reset_layout` from Task 3.
- Produces in `commands.rs`: `pub enum RailGroup { Navigate, Select, Clip, Transform, Measure, Register, Filters, Classify, Export }` (`Clone, Copy, Debug, PartialEq, Eq, Hash`) with `fn id(self) -> &'static str`, `fn is_tool(self) -> bool`, `fn cycle_keys(self) -> &'static [Key]`, `fn cycle_text(self) -> Option<(&'static str, &'static str)>` (sheet label, key); `pub const RAIL_GROUPS: &[(RailGroup, &[Command])]` in spec order with today's shipped members; `pub fn member_id(command: Command) -> Option<&'static str>`; `pub fn member_by_id(id: &str) -> Option<Command>`; `pub fn group_of(command: Command) -> Option<RailGroup>`; `pub fn next_in_group(members: &[Command], shown: Command, enabled: impl Fn(Command) -> bool) -> Command`. In the app: field `rail_shown: HashMap<RailGroup, Command>` (default: each group's first member); `fn command_tooltip(command: Command, state: Result<(), &str>, more: usize) -> String` in `panels.rs`.

- [ ] **Step 1: Failing unit tests** in `commands.rs`:
  - `rail_members_have_icons_labels_and_ids`: every member has `icon()`, non-empty `label()`, `member_id`; ids and group ids unique; `member_by_id(member_id(c)) == Some(c)`.
  - `rail_members_are_in_menus_once`: every member is in `MENUS` (Filter through `MenuItem::Filters`), and in exactly one group.
  - `icons_are_unique_across_rail_view_bar_and_window`: rail member icons, the view bar's `FRAME_CORNERS`, `CORNERS_OUT`, `PERSPECTIVE`, `SQUARE`, `CIRCLE_HALF`, `PALETTE`, and every `TogglePanel` and `TogglePanelIcons` icon are pairwise distinct.
  - `next_in_group_wraps_and_skips_disabled`: `[a, b, c]` from `c` gives `a`; with `b` disabled from `a` gives `c`; with only `a` enabled from `a` gives `a`; Register from `AlignPairs` gives `Tool(Register)`.
  - `shortcut_text_matches_shortcut` and `keyed_lists_every_shortcut` pass with `Tool(Register)` keyless; `sheet_lists_every_shortcut` also requires the four cycle rows.
- [ ] **Step 2: Failing kittest tests** (`panels.rs`):
  - `right_click_opens_the_select_flyout`: right-click `Lasso select`; rows `Lasso select` and `Plane` appear; click `Plane` → `tool == Plane`, `rail_shown[Select] == Tool(Plane)`, flyout closed, the rail button now labelled `Plane`.
  - `corner_click_opens_the_flyout`: a click 3 px in from the button's bottom-right corner opens it and does not change the tool.
  - `holding_a_group_opens_the_flyout_without_running`: press on `Export LAS/LAZ…`, `harness.step()` twice (step 0.25 s), release; the flyout is open, the export dialog is not.
  - `disabled_shown_member_still_opens_the_flyout`: with no selection `Assign last class` is disabled; a click does nothing; right-click opens the Classify flyout with `Restore all deleted`.
  - `shift_l_cycles_select`: L, then Shift L → Plane, Shift L → Lasso select. Shift R from Navigate with two clouds → Fine align after Align by pairs is shown.
  - `shift_cycling_ignores_text_fields`: with a text field focused (palette search), Shift L changes nothing.
  - `rail_tooltip_keeps_name_and_reason`: hover a disabled member; the tooltip text equals `command_tooltip(...)` with `Name  Key`, the reason, and for Select `Hold or right-click for 1 more`.
- [ ] **Step 3: Run** `cargo test -p cirrus-app`. Expected: FAIL, `RailGroup` not defined.
- [ ] **Step 4: Implement.** `RAIL_GROUPS`: Navigate `[Tool(Navigate)]`; Select `[Tool(Lasso), Tool(Plane)]`; Clip `[Tool(Clip)]`; Transform `[TransformMode(Move), TransformMode(Rotate)]`; Measure `[Tool(Measure), Tool(Inspect)]`; Register `[Tool(AlignPairs), Tool(Register)]`; Filters `[Filter(0), Filter(1), Filter(2)]`; Classify `[AssignLastClass, RestoreAllDeleted]`; Export `[ExportLas, ExportReport]`. Icons: Plane `PARALLELOGRAM`, Clip `CUBE_TRANSPARENT`, `Tool(Register)` `MAGNET`, `Filter(0..3)` `FUNNEL`, `CIRCLE_DASHED`, `CIRCLES_THREE`, `AssignLastClass` `TAG`, `RestoreAllDeleted` `ARROW_COUNTER_CLOCKWISE`, `FitSelected` `FRAME_CORNERS`. Cycle keys: Select `[L, P]`, Clip `[C]`, Transform `[T]`, Measure `[M, I]`, Register `[R]`, others none; `cycle_text` for the four groups with two members. `tool_rail`: a hidden-scrollbar `ScrollArea`; one 32 × 32 button per group in order, one divider before Filters. Each frame, if the active member (`Tool(t)`, or `TransformMode(handles.mode)` for Transform) is in a group, it becomes that group's shown member. The button paints the shown member's icon, `SELECTED` when the active member is in a tool group, and for groups with two or more members the `GROUP_TRIANGLE` right triangle 3 px in from the bottom-right corner in `INK_2` / `MUTED` / `ACCENT_TEXT`. Flyout opens on `secondary_clicked`, a click within the 10 × 10 corner zone, or the primary button held `GROUP_HOLD` (`input.pointer.press_start_time()`; `request_repaint_after` until then; a held-open press ignores the following click). Flyout: `Popup::from_response(&response).open_memory(..).align(RectAlign::RIGHT_START).gap(4.0).width(220.0).frame(theme::popover_frame())`, one row per member: 6 px `ACCENT` dot column for the shown one, icon 16, label, key cap; rows are `menu_command` rows (Tab focus, Enter, Esc come with them); a row click runs the member, makes it shown, closes. `handle_shortcuts` (not when `text_focus`): for each tool group and each `cycle_keys` key pressed with exactly Shift, run `next_in_group(members, shown, |c| command_state(c).is_ok())`, set it shown, or show the reason when none is enabled. Remove `Tool(Register)` from `KEYED` and its key text. Tools menu: Navigate | Lasso, Plane | Clip box | Transform, Move, Rotate | Measure, Inspect | Align by pairs, Fine align. View bar: a `Fit selected  F` button before Fit all, tooltip through `command_tooltip`. `reset_layout` resets `rail_shown`. The sheet appends `cycle_text` rows.
- [ ] **Step 5: Run** `cargo test -p cirrus-app`. Expected: PASS.
- [ ] **Step 6: Snapshots.** New: `rail_groups` (Register shown as Fine align), `rail_flyout_measure`, `rail_disabled_tooltip` (Classify hovered, no selection). Refresh every whole-window snapshot and `keyboard_sheet`. Allowed change: grouped rail with triangles, one divider, Filters / Classify / Export buttons; Plane, Clip box and Fine align icons; Fit selected on the view bar; sheet Shift rows; Tools menu order.
- [ ] **Step 7: Divergences.** Close the grouped-rail, rail-tooltip and view-bar rows.
- [ ] **Step 8: Gate with `-- --ignored`, commit** `feat: grouped tool rail with flyouts and Shift cycling` with PROGRESS row 4.

### Task 5: Layout file

**Files:**
- Create: `crates/cirrus-app/src/layout.rs`
- Modify: `crates/cirrus-app/src/lib.rs`, `crates/cirrus-app/src/dev_log.rs` (`data_dir` becomes `pub(crate)`), `crates/cirrus-app/src/app.rs` (`launch`, `update`), `crates/cirrus-app/src/app/dock.rs`, `docs/design/divergences.md`

**Interfaces:**
- Consumes: `Panel` (serde), `default_dock`, `RailGroup`, `member_by_id`, `member_id`, `group_of`, `reset_layout`.
- Produces: `pub struct Layout { pub dock: DockState<Panel>, pub icons: bool, pub dock_width: f32, pub shown: HashMap<RailGroup, Command> }` with `Default` (default dock, false, `DOCK_WIDTH`, empty map = each group's first member); `pub fn parse(text: &str) -> (Layout, Option<String>)` (layout and the reset reason); `pub fn to_json(layout: &Layout) -> String` (strips Pairs and FineAlign, then empty windows); `pub fn clamp_windows(dock: &mut DockState<Panel>, bounds: egui::Rect)`; `pub fn path() -> io::Result<PathBuf>` (`dev_log::data_dir()?.join("layout.json")`). App fields `layout_path: Option<PathBuf>`, `layout_written: Option<String>`.

- [ ] **Step 1: Failing unit tests** in `layout.rs`:
  - `default_round_trips`: `parse(&to_json(&Layout::default()))` gives no reason and the same tabs, icons and width.
  - `floating_collapsed_charts_round_trips`: Charts in a window, minimized, rect (100, 100, 660, 520); after a round trip the window is there with the same `rect()` and still minimized.
  - `contextual_panels_are_stripped`: a dock with Pairs floating and FineAlign beside Inspector saves neither, and no empty window.
  - `bad_parts_fall_back_alone`: version 2 → default everything, reason `unknown version 2`; broken JSON → default, reason the serde error; a dock holding the unknown tab id `results` → default dock but `icons` and `shown` kept; `shown: {"select": "plane", "measure": "area"}` → Select = Plane, Measure default, reason `unknown tool area`.
  - `off_screen_windows_are_clamped`: a window at (3000, 2000) clamped into (0, 76, 1600, 976) lies inside it and keeps its size when it fits.
- [ ] **Step 2: Run** `cargo test -p cirrus-app layout`. Expected: FAIL, module missing.
- [ ] **Step 3: Implement.** JSON shape exactly as spec section 5 (`version` 1, `dock`, `icons`, `dock_width`, `shown` as group id → member id). Parse as `serde_json::Value` first, then each part on its own; the first failing part's reason is returned. `clamp_windows` reads each window surface's `rect()`, skips non-finite ones, and calls `set_position` with the clamped min and `set_size` with the size limited to the bounds. `launch` (not `new`, not with `--screenshot`) sets `layout_path` and applies `parse(fs::read_to_string)`; a missing file is the default without a message; a reason goes to `edit_tool.message` as `Layout reset: {reason}`. The first frame calls `clamp_windows` with the dock `bounds`. `dock_width` feeds the dock panel's `default_width` and is read back from the panel's response width each frame. On a frame where `input.pointer.any_released()`, and after any layout command, build `to_json`; when it differs from `layout_written`, write it (create the folder), set `layout_written`; on error set `Layout not saved: {error}` and keep going. `ResetLayout` writes at once.
- [ ] **Step 4: Run** `cargo test -p cirrus-app`. Expected: PASS. Hand check (park if capture fails): float and collapse Charts, quit, restart, Charts is where it was and collapsed.
- [ ] **Step 5: Divergences.** Close the layout-file row.
- [ ] **Step 6: Gate, commit** `feat: remember the panel layout per user` with PROGRESS row 5.

### Task 6: Icon font, design system and guide

**Files:**
- Create: `crates/cirrus-app/assets/icons/{section,normals,height-above-ground,cloud-distance,m3c2,level}.svg`, `scripts/build-icon-font.py`, `crates/cirrus-app/assets/fonts/cirrus-icons.ttf`, `crates/cirrus-app/src/icons.rs`
- Modify: `crates/cirrus-app/src/lib.rs`, `crates/cirrus-app/src/theme.rs` (`font_definitions`), `crates/cirrus-app/src/commands.rs` (imports `crate::icons`), `docs/design/design-system.md`, `docs/design/divergences.md`, `docs/desktop-viewer.md`, `docs/plans/done/round-06/PROGRESS.md`

**Interfaces:**
- Produces: `icons.rs` with `pub use egui_phosphor::regular::*;` and `SECTION = "\u{F000}"`, `NORMALS = "\u{F001}"`, `HEIGHT_ABOVE_GROUND = "\u{F002}"`, `CLOUD_DISTANCE = "\u{F003}"`, `M3C2 = "\u{F004}"`, `LEVEL = "\u{F005}"` for the rounds that add those commands.

- [ ] **Step 1: SVG sources.** One 256 × 256 SVG per glyph with tool-icons.md's paths, `stroke-width="16"`, round caps and joins, `fill="none"`; `cloud-distance` and `m3c2` add the filled r 12 dots at x 48, 101, 155, 208 on y 48 and 208.
- [ ] **Step 2: Build script** `scripts/build-icon-font.py` (header comment: `pip install picosvg fonttools`; run from the repo root): `picosvg` outlines each SVG's strokes to fills; `fontTools.fontBuilder` writes a TrueType font, family `Cirrus Icons`, units per em 256, ascent 240, descent −16 (Phosphor's 960 / −64 at 1024), advance 256, glyph y = 240 − svg y, cmap U+F000 to U+F005 in the file order of Step 1, plus `.notdef`. Run it; commit the `.ttf`.
- [ ] **Step 3: Failing test** `icon_font_has_the_custom_glyphs` in `theme.rs`: after `install` and one frame, `has_glyphs` on `FontId::proportional(20.0)` is true for each of the six constants, and Phosphor's `HAND` still resolves.
- [ ] **Step 4: Implement.** `font_definitions` inserts `cirrus-icons` from `include_bytes!` and puts it into the Proportional family right after `phosphor`; `commands.rs` uses `crate::icons as icons`. Run `cargo test -p cirrus-app icon_font`. Expected: PASS.
- [ ] **Step 5: Snapshot** `icon_font_glyphs` (`#[ignore]`, in `theme.rs` tests): the six glyphs in a row at 20 px and 16 px in `INK_2`. Compare with board 04's "Tool icons rev 2" drawings before committing.
- [ ] **Step 6: Docs.** design-system.md per spec section 6: §4 sizes (dock 320, strip 40, tab bar 28, triangle 4, hold 300 ms, `PANEL_MAX` 480), §5 icon map (the swaps, the "icon new" glyphs, panel icons, the six custom glyphs and the font), §6 regions (D. Dock on the right; window anatomy menu bar, options bar, main row rail / viewport / dock, status line), §7 Window menu and regrouped Tools menu, §13 the four Shift rows with Shift R as `Next Register tool`, new §16 "Tools and panels" (spec sections 2, 4 and 5 condensed, with this plan's calls). desktop-viewer.md: rail groups, flyouts, Shift cycling, dock, floating, collapse, icon strip, Window menu, Reset layout, layout file location. Divergences: any row still open gets its decision or stays open with a reason; plan-level rulings go under a `## Round 06 plan 02 rulings` heading.
- [ ] **Step 7: Board check.** Compare `dock_default`, `rail_groups`, `rail_flyout_measure` and `dock_icon_strip` with board 10 (and board 00's anatomy); record differences as divergence rows, not silent fixes.
- [ ] **Step 8: Gate with `-- --ignored`** (`keyboard_map_is_bound_or_logged` must pass with the new §13 rows), **commit** `feat: custom tool icon font and docs for dock and grouped tools` with PROGRESS row 6 and the SHAs of rows 1 to 5.
