# Plan 02 — Chrome

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Rebuild the app's chrome to the workspace boards: one command registry behind a menu bar, shortcuts and the tool rail; the options bar; the left panel and Inspector at their design sizes; and the compact status line with the performance indicator and its popovers.

**Architecture:** A new `commands.rs` holds `enum Command` with each command's label, shortcut and menu. `CirrusApp::run_command` is the single dispatcher, and `CirrusApp::command_state` says whether a command is enabled and, if not, why. The menu bar, the keyboard handler, the tool rail and the context menus all go through it, so a command cannot have two behaviours. The status line's health badge is a pure function of frame timings and cache numbers, so it can be unit-tested without a GPU.

**Tech Stack:** Rust, eframe/egui 0.33.3, egui-phosphor 0.11, `image` 0.25 (already a dependency, PNG decoding for the mark). Python 3 with Pillow for the mark PNG (dev time only).

**Spec:** [design-system-adoption-design.md](../../specs/round-04/design-system-adoption-design.md). The rules are in [design-system.md](../../design/design-system.md) sections 4, 6, 7, 11, 12 and 13. Open rows are in [divergences.md](../../design/divergences.md).

## Global Constraints

- Every token, size and font comes from `theme.rs`. No colour literal outside `theme.rs` (conformance test `no_colour_literals_outside_theme`).
- Chrome sizes: menu bar 36 high, options bar 40 high, tool rail 48 wide, status line 28 high, left panel 260 wide, Inspector 280 wide. Tool button 32 × 32, radius 6, icon 20. Chrome icon button 32 × 32 minimum hit target, icon 16.
- Type: chrome text Inter 12; label caps Inter SemiBold 11 with 0.06 em tracking (`theme::label_caps`); numbers, counts and coordinates JetBrains Mono 12 (mono 11 for row counts); wordmark Roboto Slab Bold 18.
- Menus: radius 8, item radius 4, item padding 6 × 10, text 12. Shortcuts right-aligned in `INK_3`. A trailing `▸` opens a submenu, a trailing `…` opens a dialog. A greyed item says why on hover. Destructive items use `ERROR` text.
- Every command lives in exactly one menu. A context menu may repeat a command, but it calls the same `Command`.
- Shortcut text uses the design-system spelling: `Ctrl K`, `Ctrl Shift S`, `Shift F`, `Del`, `Esc`, `Enter`, single letters and digits as they are.
- Single-letter shortcuts are ignored while a text field has focus (`ctx.wants_keyboard_input()`), as today.
- Every icon-only button has a tooltip with its name and shortcut, written as `"Lasso select  L"` (two spaces before the key). A disabled button keeps its tooltip and adds the reason.
- Only commands the app can run today go in menus. A design item with no feature behind it gets a divergence row (cause `missing feature`, decision `defer`), not a disabled placeholder.
- Divergence rows use the plan 01 format: `| ID | Plan | Board / section | Design says | App does | Cause | Decision | Commit |`. New IDs continue from the highest ID in the log. IDs are never reused.
- Gate per AGENTS.md on every task. Snapshot tests: `cargo test -p cirrus-app --test ui_snapshots -- --ignored`. Real-app captures: `cargo run -p cirrus-app -- --open <octree> --screenshot .shots/<name>.png`.
- Update `docs/plans/round-04/PROGRESS.md` (status, short SHA) in each task's commit.

## Review Focus

- Shortcuts while typing: the class-name field, the filter dialog fields and the drag values must not trigger single-letter commands. Task 1 test `letter_shortcuts_skip_focused_text`.
- One command, two triggers: the menu item, its shortcut and its rail button must change the same state. A shortcut that bypasses `run_command` would let a disabled command run from the keyboard. Task 1 test `disabled_commands_do_not_run`.
- Long names: a 60-character cloud or scene name must not push the menu bar's right side or the Inspector off screen. Truncate with "…" and show the full name in the tooltip. Task 2 test `long_scene_name_truncates` and Task 4 snapshot `long_names`.
- Health badge flapping: a single slow frame must not turn the badge to Slow. It changes only after 2 s over budget, and returns to OK only after 2 s under budget. Task 5 test `health_needs_two_seconds`.
- Work while closing or saving: menu items that change the scene are disabled while `scene_busy()`, with the reason "Wait for the scene save or open to finish". Task 1 test `scene_commands_wait_for_busy_scene`.

---

### Task 1: Command registry, dispatcher and shortcuts

**Files:**
- Create: `crates/cirrus-app/src/commands.rs`
- Modify: `crates/cirrus-app/src/lib.rs` (module), `crates/cirrus-app/src/app.rs` (dispatcher), `crates/cirrus-app/src/app/panels.rs` (`handle_shortcuts`, `set_tool` callers)
- Modify: `crates/cirrus-app/tests/conformance.rs` (keyboard-map test)
- Modify: `docs/design/divergences.md`, `docs/plans/round-04/PROGRESS.md`

**Interfaces:**
- Produces, in `commands.rs`:
  - `pub enum Command`, `Copy + Eq + Debug`, with variants `OpenCloud, OpenOctree, OpenScene, SaveScene, SaveSceneAs, Quit, Undo, Redo, DeleteSelection, AssignLastClass, AssignClass(u32), NewClassFromSelection, ResetTransform, ResetClip, InvertSelection, ClearSelection, FitSelected, FitAll, ViewFront, ViewSide, ViewTop, ToggleProjection, ColorBy(ColorMode), ToggleEdl, NewClass, RestoreAllDeleted, Filter(FilterKind), FiltersGuide, Tool(Tool), ToggleDebugMode, OpenLogFolder`. Use the app's existing types for `ColorMode`, `FilterKind` and `Tool`, under whatever names they have today.
  - `impl Command { pub fn label(self) -> String; pub fn shortcut(self) -> Option<egui::KeyboardShortcut>; pub fn shortcut_text(self) -> Option<&'static str>; pub fn icon(self) -> Option<&'static str> }`.
  - `pub const KEYED: &[Command]`: every command that has a shortcut. `handle_shortcuts` loops over it.
  - `pub struct Menu { pub title: &'static str, pub items: &'static [MenuItem] }` and `pub enum MenuItem { Command(Command), Classes, ColorModes, Filters, Diagnostics, Separator }`. The dynamic entries (`Classes`, `ColorModes`, `Filters`) expand at draw time. `pub const MENUS: &[Menu]`.
- Produces, on `CirrusApp`:
  - `pub(crate) fn command_state(&self, command: Command) -> Result<(), &'static str>`. `Err(reason)` gives the disabled reason.
  - `pub(crate) fn run_command(&mut self, ctx: &egui::Context, command: Command)`. It does nothing when `command_state` is `Err`.

- [ ] **Step 1: Write the failing tests** in `commands.rs` `#[cfg(test)]`:
  - `shortcut_text_matches_shortcut`: for every `KEYED` command, `shortcut_text` formats `shortcut` as the design spelling. `OpenCloud` gives `"Ctrl O"`, `SaveSceneAs` gives `"Ctrl Shift S"`, `FitAll` gives `"Shift F"`, `DeleteSelection` gives `"Del"`.
  - `shortcuts_are_unique`: no two `KEYED` commands share a `KeyboardShortcut`.
  - `every_command_in_one_menu`: each non-dynamic command appears in `MENUS` exactly once. `AssignClass`, `ColorBy` and `Filter` are covered by their dynamic entries.
- [ ] **Step 2: Write the failing app tests** in `app.rs` tests, using `CirrusApp::new` via the same headless creation context the snapshot harness uses (`egui_kittest`):
  - `disabled_commands_do_not_run`: with no pending selection, `command_state(DeleteSelection)` is `Err("Select points first")`. `run_command(DeleteSelection)` leaves the undo stack length unchanged.
  - `scene_commands_wait_for_busy_scene`: with `scene_save` set, `SaveScene`, `OpenScene`, `OpenCloud` and `Quit` return `Err("Wait for the scene save or open to finish")`.
  - `letter_shortcuts_skip_focused_text`: a harness frame with a focused `TextEdit` and a `Key::L` event leaves `tool == Tool::Navigate`.
- [ ] **Step 3: Add the keyboard-map conformance test** `keyboard_map_is_bound_or_logged` to `tests/conformance.rs`:
  - Parse the section 13 table in `docs/design/design-system.md` (rows between `## 13.` and `## 14.`). Split the "Front / side / top" row into `1`, `3` and `7`.
  - For each key, pass if a `shortcut_text(...)` string literal with that text appears in `src/commands.rs`. Otherwise pass only if a row in `docs/design/divergences.md` contains that key in backticks and has decision `defer` or `won't fix`.
- [ ] **Step 4: Run** `cargo test -p cirrus-app commands` and `cargo test -p cirrus-app --test conformance`. Expected: FAIL (module missing).
- [ ] **Step 5: Implement** `commands.rs` and the dispatcher.
  - `run_command` calls the methods that already exist. It calls these: `start_picker`, `proceed(Proceed::OpenScene)`, `save_scene`, `undo`, `redo`, `commit_pending`, `open_class_form`, `reset_transform`, `reset_clip`, `select(SelectOp::Invert, false)`, `clear_pending`, `scene.fit_*`, `scene.front/side/top`, `toggle_projection`, `scene.set_color_mode`, `filter_dialog.open`, `filter_dialog.help`, `set_tool`, `set_debug_mode`, `dev_log::open_log_dir`.
  - `Quit` sends `ViewportCommand::Close`. The close protocol and the unsaved prompt run as today.
  - New bindings: `T` for Transform, `C` for Clip box, `I` for Inspect, `Ctrl Q` for Quit. D-004 moves to plan 02 and gets `fix app`.
  - `Tool(Navigate)` has `shortcut_text` `"Esc"` but `shortcut()` returns `None`: Esc runs `ClearSelection`, whose fallback chain ends in Navigate. So Navigate is not in `KEYED`.
  - Keep Esc's ordered behaviour at `app.rs` (cancel measure endpoint, clear pending, clear plane picks, Navigate) as `ClearSelection`'s fallback chain.
  - `handle_shortcuts` becomes a loop over `KEYED` calling `run_command`. Backspace stays an alias of Del, and `Ctrl Shift Z` an alias of Redo.
- [ ] **Step 6: Log divergence rows** for section 13 keys with no feature:
  - `Ctrl K` stays D-005.
  - `Ctrl E` and `Ctrl ,` stay D-009.
  - New row: `R` (Register), `missing feature`, `defer`.
  - New row: `Ctrl A` (Select all), `missing feature`, `defer`, unless `select(SelectOp::Invert)` with no pending selection selects every visible point. In that case bind it and write no row.
  - Put each key in backticks in "Design says".
- [ ] **Step 7: Run the gate.** Commit `feat: add command registry and shortcut dispatcher`.

### Task 2: Menu bar

**Files:**
- Modify: `crates/cirrus-app/src/app/panels.rs` (`title_bar` becomes `menu_bar`), `crates/cirrus-app/src/app.rs` (`TopBottomPanel::top("menu_bar").exact_height(36.0)`), `crates/cirrus-app/src/theme.rs` (menu visuals, mark texture)
- Modify: `docs/design/brand/make_brand.py` (emit `crates/cirrus-app/assets/ring-16@2x.png`: the 16 px cut drawn at 32 px)
- Create: `crates/cirrus-app/assets/ring-16@2x.png`
- Modify: `crates/cirrus-app/tests/ui_snapshots.rs` (new snapshot `menu_file_open`), `docs/design/divergences.md`, `PROGRESS.md`

**Interfaces:**
- Consumes: `MENUS`, `command_state`, `run_command`, `Command::label`, `Command::shortcut_text`.
- Produces: `fn menu_bar(&mut self, ui: &mut egui::Ui)` and `pub fn mark_texture(ctx: &egui::Context) -> egui::TextureHandle` in `theme.rs`. The texture is decoded once with `image`, then cached in `ctx` data.

- [ ] **Step 1: Write the failing test** `long_scene_name_truncates`: a 60-character scene file stem renders the centred title truncated to at most 360 points wide with a trailing "…". Use a kittest harness query for the label's rect. Add the snapshot test `menu_file_open`: harness with the File menu clicked open.
- [ ] **Step 2: Implement the bar.** Left to right:
  - The mark at 16 points from `mark_texture`.
  - "Cirrus" in Roboto Slab Bold 18 (the Roboto Slab family registered in `theme.rs`; add `pub const WORDMARK: &str` for its name if missing), `INK`.
  - The menus from `MENUS`. Each item is a button whose text is `label`, with `shortcut_text` right-aligned in `INK_3`. A disabled item shows `on_disabled_hover_text(reason)`.
  - Centred: the scene name, `"· N clouds"` in `INK_3`, and an unsaved dot `●` in `ACCENT_TEXT` when dirty, with tooltip "Unsaved changes".
  - The right side stays empty. "Search commands" arrives with the palette in plan 04 (D-003).
  - Remove the old icon buttons (open, save, save as, undo, redo), the "Filters" and "Help" buttons, and the selected-cloud label. The Inspector header (Task 4) shows the cloud.
- [ ] **Step 3: Set the menu style** in `theme::install`: `menu_corner_radius` 8, menu item corner radius 4, item padding 6 × 10.
- [ ] **Step 4: Add the menu items.**
  - Help > Diagnostics ▸ holds "Debug mode" (a checkbox bound to `ToggleDebugMode`) and "Open log folder".
  - Edit's Undo item reads "Undo <action>" when the undo entry has a name. If the undo stack holds no names, it reads "Undo" and gets a divergence row.
- [ ] **Step 5: Log divergence rows** for the menu items with no feature:
  - File: New scene, Open recent, Export LAS/LAZ, Export processing report, Close scene.
  - Select: Select all (unless bound in Task 1), Points of class, Points of deleted layer, By filter.
  - View: Scene panel, Inspector, Full screen, Display options.
  - Classes: Rename, Recolour and Remove class exist only in the row context menu. Show all, Hide all and Show only selected have no menu command.
  - Help: Keyboard shortcuts, Check for updates, About.
  - "Open .octree folder…" is not in the design menu (cause `behaviour`).
  - Group them by menu, one row per menu. D-001 gets decision `fix app` and this task's commit.
- [ ] **Step 6: Run the gate and the snapshots** (`UPDATE_SNAPSHOTS=1` to refresh). Open the PNGs: bar 36 high, mark crisp at 1.5. Commit `feat: replace title bar with menu bar`.

### Task 3: Tool rail and options bar

**Files:**
- Modify: `crates/cirrus-app/src/app/panels.rs` (`TOOLS`, `tool_rail`, new `options_bar`, `edit_section` moves), `crates/cirrus-app/src/app.rs` (panel order: options bar below the menu bar, `exact_height(40.0)`)
- Modify: `crates/cirrus-app/tests/ui_snapshots.rs` (snapshot `lasso_tool`), `docs/design/divergences.md`, `PROGRESS.md`

**Interfaces:**
- Consumes: `Command::Tool`, `run_command`.
- Produces: `fn options_bar(&mut self, ui: &mut egui::Ui)`. Plan 03 adds per-tool settings to it.

- [ ] **Step 1: Rail.**
  - Reorder `TOOLS` to the design groups, with a divider between groups: Navigate · Lasso, Plane · Transform, Clip box · Measure, Inspect.
  - Tool buttons are 32 × 32 with radius 6, a 2 px gap and 8 px padding.
  - Active tool: `SELECTED` fill and `ACCENT_TEXT` icon. Hover: `HOVER` fill.
  - Tooltips use the design form: `"Lasso select  L"`, `"Plane  P"`, `"Transform  T"`, `"Clip box  C"`, `"Measure  M"`, `"Inspect  I"`, `"Navigate  Esc"`.
  - The rail calls `run_command(Command::Tool(t))`.
  - Register and the pinned Preferences button get divergence rows (`missing feature`, `defer`; Preferences comes with plan 04).
- [ ] **Step 2: Options bar.**
  - A 40 high `TopBottomPanel` below the menu bar. Fill `CANVAS`, with a 1 px `DIVIDER` rule below.
  - Left: the active tool's icon (16) and name in SemiBold 12, then its hint in `INK_3`. The hint uses the text the status line uses today for that tool: the lasso, plane and measure hints from `status_text`.
  - Move `edit_section` (the Plane tolerance `DragValue`, "N of 3 points picked") from the Inspector into the options bar, in one row.
  - Navigate shows only its name. The orbit and speed settings are not features yet, so add a divergence row.
  - D-002 gets `fix app`.
- [ ] **Step 3: Snapshot** `lasso_tool`: harness with the Lasso tool active.
- [ ] **Step 4: Run the gate and the snapshots.** Commit `feat: group tool rail and add options bar`.

### Task 4: Left panel and Inspector

**Files:**
- Modify: `crates/cirrus-app/src/app/panels.rs` (`scene_panel`, `properties_panel` becomes `inspector`, `measurements_section` moves), `crates/cirrus-app/src/app/class_tree.rs` (row text sizes), `crates/cirrus-app/src/app.rs` (panel widths), `crates/cirrus-app/src/theme.rs` (helpers)
- Modify: `crates/cirrus-app/tests/conformance.rs` (scan list gains any new chrome file), `crates/cirrus-app/tests/ui_snapshots.rs` (snapshot `long_names`), `docs/design/divergences.md`, `PROGRESS.md`

**Interfaces:**
- Produces, in `theme.rs`:
  - `pub fn icon_label(icon: &str, text: &str) -> egui::WidgetText`: icon at 16, text at 12, in one `LayoutJob`. This closes D-019.
  - `pub fn mono(text: impl Into<String>, size: f32) -> egui::RichText`.
  - `pub fn with_mono_numbers<R>(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui) -> R) -> R`: sets `ui.style_mut().override_font_id` to mono 12 for the closure, so `DragValue` fields render in JetBrains Mono. This closes D-024 for the panels.

- [ ] **Step 1: Write the failing tests** in `theme.rs`:
  - `icon_label_sizes`: the job has 2 sections, at 16 and 12 points.
  - `mono_numbers_override`: inside `with_mono_numbers`, `ui.style().override_font_id` is mono 12.
- [ ] **Step 2: Panel sizes.** Left panel `default_width(260.0)` with `width_range(220.0..=420.0)`. Inspector `default_width(280.0)` with `width_range(240.0..=420.0)`. This closes D-022, together with Tasks 2, 3 and 5.
- [ ] **Step 3: Left panel tabs.**
  - A row with tabs "Scene" and "Measures" (the measure count as a badge when it is above 0), as two `selectable_label`s in label caps, with a "+" add-clouds icon button (`Command::OpenCloud`, tooltip `"Add clouds  Ctrl O"`).
  - Scene shows clouds on top and Classes below, as today. Measures shows the current `measurements_section` content.
  - The 6 px resizable split is out of scope (divergence row).
- [ ] **Step 4: Cloud rows.**
  - Name (flex, truncated with "…" and a full-name tooltip), then the point count in mono 11 `INK_3`.
  - A selected row uses `SELECTED` fill, radius 5, and the name in SemiBold.
  - A hidden cloud's text is dimmed (`MUTED`).
  - A converting row shows a 4 px bar (`DIVIDER` track, `ACCENT` fill, radius 2) and "Converting · N%" next to the cancel button.
  - Context menu: Fit (F) · Show only this · Hide · Rebuild cache · Remove from scene (`ERROR` text). "Remove from scene" is today's "Close". "Show only this" hides every other cloud with `scene.set_visible`. "Reveal cache folder" gets a divergence row.
- [ ] **Step 5: Inspector.**
  - Header: the cloud name in SemiBold 13, then the source path's file name in `INK_3`.
  - Sections in order: Info, Color, Transform, Clip box. Color holds today's colour radios and point size. EDL stays in Color until plan 03's view-bar Display popover.
  - Performance controls move to the status line popover (Task 5). Conversion settings stay at the end as "Conversion" until Preferences (plan 04).
  - Numbers use `with_mono_numbers`. Text buttons with icons use `icon_label`.
  - "Collapsible to an icon strip" gets a divergence row.
- [ ] **Step 6: Snapshot** `long_names`: harness with the scene name and a placeholder cloud row 60 characters long. Do not load real data. If the harness cannot add a cloud row without a cloud, snapshot only the scene name and note it in the PROGRESS row.
- [ ] **Step 7: Run the gate and the snapshots.** Commit `feat: resize panels and rebuild scene rows and inspector`.

### Task 5: Status line, performance indicator and popovers

**Files:**
- Create: `crates/cirrus-app/src/health.rs`
- Modify: `crates/cirrus-app/src/app/panels.rs` (`status_bar`), `crates/cirrus-app/src/app.rs` (`exact_height(28.0)`, frame-time ring), `crates/cirrus-app/src/theme.rs` (badge shapes), `crates/cirrus-app/src/lib.rs`
- Modify: `crates/cirrus-app/tests/ui_snapshots.rs` (snapshot `performance_popover`), `docs/design/design-system.md` section 11 ("More in Preferences" becomes "Open Preferences", matching D-017), `docs/design/divergences.md`, `PROGRESS.md`

**Interfaces:**
- Produces, in `health.rs`:
  - `pub enum Health { Ok, Slow, MemoryLow }`.
  - `pub struct HealthTracker` with `pub fn new() -> Self` and `pub fn update(&mut self, now: Instant, frame_ms: f64, cache: CacheUse) -> Health`.
  - `pub struct CacheUse { pub cpu_used: u64, pub cpu_cap: u64, pub gpu_used: u64, pub gpu_cap: u64, pub loading: bool }`.
  - `HealthTracker::fps(&self) -> f64` and `HealthTracker::p95_ms(&self) -> Option<f64>`, both over the last 2 s.
- Rules, from the spec:
  - Slow when the 2 s frame p95 exceeds `diagnostics::FRAME_BUDGET_MS` (33.3) continuously for 2 s.
  - MemoryLow when either cache is at or above 95 % of its cap while `loading` is true.
  - MemoryLow wins over Slow.
  - A state changes only after its condition has held for 2 s.

- [ ] **Step 1: Write the failing tests** in `health.rs`:
  - `health_needs_two_seconds`: 40 ms frames for 1.9 s give `Ok`, and 2.1 s give `Slow`. Then 10 ms frames for 1.9 s stay `Slow`, and 2.1 s give `Ok`.
  - `memory_low_wins`: slow frames plus GPU at 96 % while loading give `MemoryLow`.
  - `full_cache_idle_is_ok`: 100 % caches with `loading` false give `Ok`.
- [ ] **Step 2: Run** `cargo test -p cirrus-app health`. Expected: FAIL.
- [ ] **Step 3: Implement** `health.rs`. Keep frame samples in a `VecDeque<(Instant, f64)>` trimmed to 2 s. Reuse `diagnostics::p95_nearest_rank`.
- [ ] **Step 4: Status line.** 28 high, left to right:
  - The `status_text` message (unchanged priority list).
  - The edit progress and Cancel, and "Choose destination…", as today.
  - Right-aligned:
    - The Activity button, shown only when jobs run: `"1 job · 62%"` (`"N jobs · P%"`, where P is the first job's percent). Its popover rows show the job name, percent, a 4 px bar, and a cancel icon button. "Clear finished" and the finished rows get a divergence row.
    - Then `"1.8 M pts"` (visible points, `format_points`, mono 12), `"58 fps"` (mono 12), and the health badge.
  - Remove the CPU/GPU MiB readout, the Debug checkbox and the log-folder button. They are now in Help > Diagnostics (Task 2) and in the popover. This closes D-025.
- [ ] **Step 5: Health badge.**
  - Painted shapes, 12 px, in its token colour:
    - OK: a circle with a tick, `OK`.
    - Slow: a triangle, `WARNING`.
    - Memory low: an octagon with a cross, `ERROR`.
  - Next to it the word "OK", "Slow" or "Memory low".
  - Tooltip "Performance: good", "Performance: slow" or "Performance: memory low".
  - A click toggles the Performance popover.
- [ ] **Step 6: Performance popover.**
  - 260 wide, `SURFACE`, radius 8, 12 px padding, opening above the status line.
  - Header "Performance" and the tier text ("Auto · High" or "High").
  - Bars:
    - "Points drawn" (visible of budget).
    - "GPU memory".
    - "CPU memory".
  - Rows: "Frame time p95" (mono) and the moving note ("Moving: detail lowered to keep 30 fps").
  - Then today's `performance_controls` (tier combo, point budget, adaptive size), moved from the Inspector.
  - "Open Preferences" is omitted until plan 04. D-017 gets `fix app` here and keeps the link as part of D-008.
- [ ] **Step 7: Snapshot** `performance_popover`: harness with the badge clicked.
- [ ] **Step 8: Run the gate and the snapshots.** Commit `feat: compact status line with performance indicator`.

### Task 6: Context menus

**Files:**
- Modify: `crates/cirrus-app/src/app/class_tree.rs`, `crates/cirrus-app/src/app/panels.rs`, `docs/design/divergences.md`, `PROGRESS.md`

- [ ] **Step 1: Class row menu.** Assign selection here (Enter) · Select these points · Show only this (Alt click) · Rename… · Recolour… · Remove class (`ERROR`).
  - "Assign selection here" calls `Command::AssignClass(i)`.
  - "Select these points" gets a divergence row unless a select-by-class op exists today.
- [ ] **Step 2: Deleted layer row menu.** Show · Select these points · Restore to source class · Rename… · Restore all deleted.
  - Map today's "Show only this" and "Restore" to "Show" and "Restore to source class".
  - "Restore all deleted" calls `Command::RestoreAllDeleted`.
  - Items with no feature get one divergence row.
- [ ] **Step 3: Viewport context menu** stays for plan 03 (it needs tool hooks). Note it in the PROGRESS row.
- [ ] **Step 4: Run the gate.** Commit `feat: align context menus with the design`.

### Task 7: Check

- [ ] **Step 1: Captures.** Run `cargo run -p cirrus-app -- --open C:/Users/eugenio.moreira/cirrus-data/tja-drone.octree --screenshot .shots/plan02-cloud.png`, and the same without `--open` as `.shots/plan02-empty.png`. Read both images.
- [ ] **Step 2: Compare** each region (menu bar, options bar, rail, left panel, Inspector, status line, popovers) against design-system sections 4, 6, 7, 11 and 12, and the Workspace, Menus and Tools boards. Log every difference as a divergence row (causes and decisions per the Global Constraints).
- [ ] **Step 3: Revise design.** Where the app is right and the design is wrong or impossible in egui, mark the row `revise design` and edit `design-system.md` in the same commit.
- [ ] **Step 4: Run the gate and the snapshots.** Commit `docs: plan 02 check`.

### Task 8: Owner checkpoint (primary agent)

- [ ] **Step 1:** Show the owner the captures from Task 7, the new and changed divergence rows, and every open decision. Do not delegate this step.
- [ ] **Step 2:** Apply the owner's decisions. App fixes go in one commit. Board changes in the design artifact (`fff3f9b1-4f4e-4f08-8091-befe5c8b3703`) are made by the primary agent. Commit `docs: close plan 02 review`.
