# Plan 03 — Viewport and tools

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Bring the viewport and the tools to the Selection and Tools boards: the viewport background from the token, the pending selection bar, the view bar with its Display popover, each tool's options bar and on-canvas overlay, the measure label, the inspect card, the view cube and the viewport context menu.

**Architecture:** Overlays stay egui painter calls over the renderer's texture in `viewport.rs`; the only renderer change is a settable clear colour. Each tool's settings and hint live in `options_bar` (`app/panels.rs`), and every button in the viewport goes through `run_command`, as plan 02 set up. Small pure functions (`format_count`, `selection_text`, `measure_label`, `op_for`) carry the formatting and mode logic so unit tests cover them without a GPU. The headless snapshot harness has no wgpu adapter and does not draw the viewport, so overlays are checked with real-app captures (`--tool`, new in Task 1).

**Tech Stack:** Rust, eframe/egui 0.33.3, wgpu 27, egui-phosphor 0.11, clap (already a dependency), `egui_kittest` 0.33 (dev). Python 3 with Pillow to read capture pixels (dev time only).

**Spec:** [design-system-adoption-design.md](../../specs/round-04/design-system-adoption-design.md), slice 03 in section 6.4. The rules are in [design-system.md](../../design/design-system.md) sections 1, 2, 6 (row E, view bar, Display popover, view cube), 8, 9 and 11. Open rows are in [divergences.md](../../design/divergences.md).

## Global Constraints

- Every token, size and font comes from `theme.rs`. No colour literal outside `theme.rs` (conformance test `no_colour_literals_outside_theme`). New sizes get a `pub const` in `theme.rs`, not a literal at the call site.
- Overlay colours (design-system section 9): clip box edges and pivot `SKY`; lasso outline, plane picks and slab, pending points `PENDING`; plane preview lines `GUIDE` (dashed); measure lines and picks `MEASURE`; highlighted measure `SKY`. Text painted on the viewport uses `theme::viewport_text()`, never `INK`.
- Viewport: background `VIEWPORT` #20252B. View cube 74 × 74, 14 px inset from the top-right corner. View bar bottom centre, dark container, 1 px border, radius 8, 3 px padding. Selection bar floats above the view bar.
- Display popover and inspect card: 260 wide (`POPOVER_WIDTH`), `SURFACE`, radius 8, 12 px padding (`popover_frame()`).
- Numbers: counts with thousands separators ("1,284,330"); coordinates and distances in JetBrains Mono with 3 decimals; deltas with 2 decimals. Units are source units; no unit suffix is shown (the cloud's unit is unknown).
- Hints are written without the tool name, which the options bar already shows. Keep each hint at or under 70 characters.
- Only behaviour the app has today is built. A board element with no feature behind it gets a divergence row (cause `missing feature`, decision `defer`), not a disabled placeholder. Group a tool's missing elements into one row.
- Divergence rows use the format `| ID | Plan | Board / section | Design says | App does | Cause | Decision | Commit |`. New IDs continue from D-053. IDs are never reused. A row this plan closes gets decision `fix app` and the closing commit's short SHA.
- Overlays add painter calls only; no per-point or per-frame renderer work beyond the clear colour.
- Gate per AGENTS.md on every task. Snapshot tests: `cargo test -p cirrus-app --test ui_snapshots -- --ignored` (`UPDATE_SNAPSHOTS=1` to refresh). Real-app captures: `cargo run -p cirrus-app -- --open C:/Users/eugenio.moreira/cirrus-data/tja-drone.octree --tool <tool> --screenshot .shots/<name>.png`.
- Update `docs/plans/round-04/PROGRESS.md` (status, short SHA) in each task's commit.

## Review Focus

- Large and refining counts: "≥ 1,284,330 selected" must keep its separators and lower-bound sign, and the refining line must read "refining · 74% · 2 shapes" (singular "1 shape"). Task 2 test `selection_text_formats`.
- Display popover with no cloud selected: colour modes and point size are disabled with the reason "Select a cloud first"; Adaptive size and the EDL sliders stay usable. Task 3 test `display_controls_without_cloud`.
- Held keys against the visible lasso mode: Shift adds even in Subtract mode, Alt subtracts even in Add mode, and no modifier follows the mode. Task 4 test `op_for_mode_and_modifiers`.
- "Measure from here" while a first endpoint is pending must start a new measurement, not finish the old one (`set_tool` returns early when the tool does not change). Task 7 test `measure_from_here_starts_fresh`.
- Right-drag orbits and must not open the viewport menu; a right click without drag opens it. egui only reports `secondary_clicked` without a drag, and the headless harness has no viewport, so Task 8 checks it in the real app.

---

### Task 1: Viewport background and the capture flag

**Files:**
- Modify: `crates/cirrus-render/src/gpu.rs` (clear colour field and setter, viewport pass at the `LoadOp::Clear` with r 0.015), `crates/cirrus-render/src/engine.rs` (setter)
- Modify: `crates/cirrus-render/tests/gpu.rs` (GPU test)
- Modify: `crates/cirrus-app/src/theme.rs` (`viewport_clear`), `crates/cirrus-app/src/app.rs` (call the setter beside `set_adaptive_points`; `Tool` derives `clap::ValueEnum`; `launch` applies `--tool`), `crates/cirrus-app/src/diagnostics.rs` (`LaunchOptions::tool`)
- Modify: `docs/design/divergences.md`, `PROGRESS.md`

**Interfaces:**
- Produces: `ViewerEngine::set_background(&mut self, linear_rgb: [f64; 3])`, forwarding to `GpuState::set_background`. The default stays the current colour until the app sets it.
- Produces: `theme::viewport_clear() -> [f64; 3]`: `VIEWPORT` as linear RGB (via `egui::Rgba::from`), because the render target is sRGB and `wgpu::Color` is linear.
- Produces: `LaunchOptions::tool: Option<Tool>` (`#[arg(long, value_enum)]`, values `navigate, transform, clip, inspect, measure, lasso, plane`). `launch` calls `set_tool` with it. Later tasks and the check use it for captures.

- [ ] **Step 1: Write the failing tests.**
  - `theme.rs`: `viewport_clear_round_trips`: converting `viewport_clear()` back with `egui::Rgba::from_rgb` and `Color32::from` gives `VIEWPORT` exactly.
  - `crates/cirrus-render/tests/gpu.rs`, `#[ignore]`: `background_uses_the_set_clear_colour`. Follow `class_palette_colours_and_hides_points`: set `set_background` to the linear value of #20252B, render one frame with no points in view, read pixel 0 with `read_colors`, assert each channel is within 1 of `[0x20, 0x25, 0x2B]`.
- [ ] **Step 2: Run** `cargo test -p cirrus-app viewport_clear` and `cargo test -p cirrus-render --test gpu background -- --ignored`. Expected: FAIL (functions missing).
- [ ] **Step 3: Implement** the setter, the field used by the viewport pass's clear, `viewport_clear`, the per-frame `engine.set_background(theme::viewport_clear())` call, and `--tool`.
- [ ] **Step 4: Run** both tests. Expected: PASS.
- [ ] **Step 5: Capture** `cargo run -p cirrus-app -- --screenshot .shots/plan03-bg.png` and `... --open <fixture> --screenshot .shots/plan03-bg-cloud.png`. Read pixel (800, 500) of the first and an empty corner of the second with Pillow. Expected: #20252B within 1 per channel, with EDL on and off. If EDL shifts the background, log a row (cause `behaviour`) instead of changing the EDL shader.
- [ ] **Step 6: Close the rows.** D-006 gets `fix app` and this commit. D-007: `points.wgsl` has no colour literal; the pending colour reaches the shader from `theme::PENDING` through the class palette (`Scene::select` in `scene.rs`, added in `e836f87`). Set D-007 to `fix app` with commit `e836f87` and say so in "App does".
- [ ] **Step 7: Run the gate.** Commit `feat: take the viewport background from the theme`.

### Task 2: Pending selection bar and class rows

**Files:**
- Modify: `crates/cirrus-app/src/app.rs` (`format_count`, `selection_text`, `selection_count` uses them), `crates/cirrus-app/src/app/panels.rs` (`selection_actions`, `selection_bar`, Inspector "Pending selection" block, Info "Points" row), `crates/cirrus-app/src/app/class_tree.rs` (`row`, `group`, Deleted group), `crates/cirrus-app/src/theme.rs` (constants)
- Modify: `docs/design/divergences.md`, `PROGRESS.md`

**Interfaces:**
- Produces, in `app.rs`:
  - `pub(crate) fn format_count(count: u64) -> String`: thousands separated with commas.
  - `pub(crate) fn selection_text(count: u64, refining: Option<(u64, usize)>) -> (String, Option<String>)`. `refining` is (percent, shape count) while the job runs. Shape count is the number of ops in the selection's layer spec (`scene.edits.spec(id)`); filters count as shapes, so the separate "Filtering" wording goes.
- Produces, in `theme.rs`: `VIEWPORT_INSET: f32 = 12.0` (overlay inset from the viewport edge), `VIEW_BAR_HEIGHT: f32 = 38.0` (32 button plus 3 padding each side), `SELECTION_BAR_LIFT: f32 = 58.0` (inset, view bar, 8 gap).

- [ ] **Step 1: Write the failing tests** in `app.rs` tests:
  - `format_count_groups_thousands`: `0` → "0", `999` → "999", `1_000` → "1,000", `1_284_330` → "1,284,330".
  - `selection_text_formats`: `(1_284_330, Some((74, 2)))` → ("≥ 1,284,330 selected", Some("refining · 74% · 2 shapes")); `(5, Some((0, 1)))` → ("≥ 5 selected", Some("refining · 0% · 1 shape")); `(1_284_330, None)` → ("1,284,330 selected", None).
- [ ] **Step 2: Run** `cargo test -p cirrus-app format_count selection_text`. Expected: FAIL.
- [ ] **Step 3: Implement** both functions and use `format_count` in the Inspector's Info "Points" row.
- [ ] **Step 4: Selection bar** (design-system section 8):
  - `popover_frame()`, positioned `viewport.center_bottom() - vec2(0, SELECTION_BAR_LIFT)`.
  - First row: the count (mono 12) and, while refining, the refining line in `INK_3` with a `progress_bar` under it.
  - Second row: Delete (tooltip "Delete  Del"); "Assign to <last class>" (tooltip "Assign  Enter"), shown only when the last class still exists; a caret menu "Assign to ▾" listing classes; "New class…"; Clear (tooltip "Clear  Esc").
  - Every button calls `run_command` (`DeleteSelection`, `AssignLastClass`, `AssignClass(i)`, `NewClassFromSelection`, `ClearSelection`), not `commit_pending` directly.
- [ ] **Step 5: Inspector pending block.** When `scene.selection` is set, the Inspector starts with `label_caps("Pending selection")`, the count line from `selection_text`, and `"Not applied yet · survives orbit and tool switches"` in small `INK_3`.
- [ ] **Step 6: Class rows (D-048).**
  - `row` gains `last_used: bool`; when true it draws "last used" in 11 `INK_3` after the name. The Classes group passes `Some(index) == self.edit_tool.last_class`.
  - The Deleted group title reads "Deleted · N layers" ("1 layer" when one) and starts collapsed (`group` gains `default_open: bool`).
  - Skip the Deleted group when there are no deleted layers. A group draws its eye and export toggles only when it has rows.
  - D-048 gets `fix app` and this commit.
- [ ] **Step 7: Log rows:** the Inspector's shape list and the by-class and by-cloud breakdown; the searchable Assign menu with ASPRS suggestions. One row each, `missing feature`, `defer`.
- [ ] **Step 8: Run the gate and the snapshots.** Commit `feat: restyle the pending selection bar`.

### Task 3: View bar and Display popover

**Files:**
- Modify: `crates/cirrus-app/src/app/panels.rs` (`viewport_pill` becomes `view_bar`; new `display_controls`; Inspector loses its Color section; `performance_controls` loses Adaptive; `edl_controls` and `color_choices` fold into `display_controls`; the two `Color32::TRANSPARENT` uses), `crates/cirrus-app/src/app.rs` (call site), `crates/cirrus-app/src/theme.rs`
- Modify: `crates/cirrus-app/tests/ui_snapshots.rs` (refresh), `docs/design/divergences.md`, `PROGRESS.md`

**Interfaces:**
- Produces, in `theme.rs`: `NO_FILL: Color32 = Color32::TRANSPARENT` (replaces the two `Color32::TRANSPARENT` uses in `panels.rs`, in the menu bar and the rail); `VIEW_BAR_PADDING: i8 = 3`; `pub fn view_bar_frame() -> egui::Frame` (fill `INK`, 1 px `INK_2` stroke, radius `POPOVER_RADIUS`, margin `VIEW_BAR_PADDING`).
- Produces, in `panels.rs`: `fn display_controls(ui: &mut egui::Ui, cloud: Option<(&mut ColorMode, &mut f32, ColorAvailability, bool)>, edl: &mut EdlSettings, adaptive: &mut bool)`. `cloud` is the selected cloud's colour mode, point size, availability and LAS-source flag.

- [ ] **Step 1: Write the failing test** in `panels.rs` tests, with `egui_kittest::Harness::new_ui`: `display_controls_without_cloud`. With `cloud` `None`, the label "Select a cloud first" exists, the "RGB" button is disabled, and the "Adaptive size" checkbox is enabled.
- [ ] **Step 2: Run** `cargo test -p cirrus-app display_controls`. Expected: FAIL.
- [ ] **Step 3: View bar** at `viewport.center_bottom() - vec2(0, VIEWPORT_INSET)` in `view_bar_frame()`:
  - Buttons: Fit all (`CORNERS_OUT`, "Fit all  Shift F"); Perspective (`PERSPECTIVE`, "Perspective  5") and Orthographic (`SQUARE`, "Orthographic  5") as two selectable buttons, where clicking the inactive one runs `ToggleProjection`; EDL (`CIRCLE_HALF`, "Eye-dome lighting  E"), selectable; Display (`PALETTE`, "Display").
  - Inside the bar: text colour `viewport_text()`, inactive fill `NO_FILL`, hover fill `INK_2`, selected fill `INK_3` with the icon in `SKY`.
- [ ] **Step 4: Display popover**, opened by the Display button (`Popup::from_toggle_button_response`, align above, `POPOVER_WIDTH`, `popover_frame()`):
  - Header "Display · <selected cloud name>", or "Display" with no cloud.
  - Colour mode grid, 3 columns: RGB, Intensity, Class, Elevation, Uniform. Uniform shows its colour button. Unavailable modes stay disabled with today's reasons.
  - "Point size" slider 1 to 20, and the "Adaptive size" checkbox (hover: "Size follows point spacing and zoom; the slider sets the minimum.").
  - EDL "Strength" and "Radius (px)" sliders, disabled with "Turn on eye-dome lighting  E" when EDL is off. The EDL on/off toggle lives only on the view bar.
  - Colour and size edits call `scene.set_color_mode` and `scene.set_point_size` for the selected cloud, as the Inspector did.
- [ ] **Step 5: One home per control.**
  - Remove the Inspector's Color section, both with and without a cloud.
  - Remove the Adaptive checkbox from `performance_controls`. The point budget stays in the Performance popover (design-system section 1: "performance tier and budget in the Performance popover").
  - D-051 gets `fix app` and this commit.
- [ ] **Step 6: Log rows:**
  - Display popover edits the selected cloud ("Display · <name>"), not "all clouds", because colour mode and point size are per cloud today (`behaviour`).
  - The Inspector has no Color section; per-cloud colour lives in the Display popover (`behaviour`).
  - No Normals colour mode (`missing feature`, `defer`).
  - No "Save as default for new scenes" link; it needs Preferences, plan 04 (`missing feature`, `defer`).
  - No scale bar at the bottom left (`missing feature`, `defer`).
- [ ] **Step 7: Run the gate and the snapshots.** Capture `--tool navigate` with the fixture as `.shots/plan03-viewbar.png` and read it. Commit `feat: add view bar and display popover`.

### Task 4: Lasso and Plane

**Files:**
- Modify: `crates/cirrus-app/src/app.rs` (`SelectMode`, `EditTool::select_mode`, `op_for`, `apply_lasso`, `apply_plane`, `tool_hint`, plane picks out of `marks`), `crates/cirrus-app/src/viewport.rs` (`show` gains `plane_picks`; pick discs and preview line), `crates/cirrus-app/src/app/panels.rs` (`options_bar`)
- Modify: `crates/cirrus-app/tests/ui_snapshots.rs` (refresh `lasso_tool`, new `plane_tool`), `docs/design/divergences.md`, `PROGRESS.md`

**Interfaces:**
- Produces, in `app.rs`:
  - `pub(crate) enum SelectMode { Replace, Add, Subtract }`, `Default` `Replace`.
  - `EditTool::select_mode: SelectMode`.
  - `op_for(kind, modifiers, mode: SelectMode) -> (SelectOp, bool)`: Shift adds, Alt subtracts, otherwise the mode decides. `apply_lasso` passes `select_mode`; `apply_plane` passes `SelectMode::Replace`, so Plane keeps today's held-key behaviour.
- Produces, in `viewport.rs`: `show(..., slab: &[[DVec3; 2]], plane_picks: &[DVec3])`.
- Consumes: `Command::InvertSelection`, `run_command`.

- [ ] **Step 1: Write the failing tests** in `app.rs` tests:
  - Replace `op_for_maps_modifiers` with `op_for_mode_and_modifiers`. With no modifier, Replace gives `(Add, true)`, Add gives `(Add, false)` and Subtract gives `(Subtract, false)`. Shift gives `(Add, false)` in every mode. Alt gives `(Subtract, false)` in every mode.
  - `tool_hints_are_short_and_unprefixed`: using `app_harness`, for each `Tool` set through `set_tool`, `tool_hint()` is `Some`, has at most 70 characters (`chars().count()`), and does not start with `Command::Tool(tool).label()`.
- [ ] **Step 2: Run** `cargo test -p cirrus-app op_for tool_hints`. Expected: FAIL.
- [ ] **Step 3: Hints.** `tool_hint` returns these strings (every tool now has one):
  - Navigate: "Left or right drag orbits · middle drag pans · wheel zooms".
  - Lasso: "Draw with left drag · orbit with right drag · release to add the shape".
  - Plane, by picks: 0 "Click the first point"; 1 "Click a second point"; 2 "Click a third point off this line"; 3 "Drag the thickness to adjust, or click to start again".
  - Transform: "Edit Move, Rotate and Pivot in the Inspector".
  - Clip box: "Edit Min and Max in the Inspector".
  - Measure: no pick "Click the first point"; pending "Click the second point · Esc cancels"; missed "No displayed point there · click again".
  - Inspect: "Click a displayed point".
- [ ] **Step 4: Options bar.**
  - Lasso: a radio group "Replace", "Add (Shift)", "Subtract (Alt)" bound to `select_mode`, and an "Invert" button (`SELECTION_INVERSE` icon, tooltip "Invert  Ctrl I") that runs `Command::InvertSelection`.
  - Plane: "N of 3 points" and "Thickness ±" with its `DragValue` inside `with_mono_numbers` (the field keeps today's tolerance value and range).
- [ ] **Step 5: Plane overlay.**
  - Remove the plane picks from `marks`; pass them as `plane_picks`.
  - Each pick is a filled `PENDING` disc of radius 7 with its number (1, 2, 3) in mono 11 in `VIEWPORT`.
  - While fewer than 3 picks exist, consecutive picks are joined by a dashed `GUIDE` line (`egui::Shape::dashed_line`, 1.5 wide, dash 6, gap 4).
  - The slab keeps its `PENDING` outline.
- [ ] **Step 6: Snapshots.** Refresh `lasso_tool`. Add `plane_tool` (key `P`). Capture `--tool lasso` and `--tool plane` with the fixture and read both.
- [ ] **Step 7: Log rows:**
  - Lasso Depth ("All points inside" or "Front surface only") is not built (`missing feature`, `defer`).
  - The lasso outline clears on release, because a screen-space outline is wrong after an orbit (`behaviour`).
  - Plane: the preview does not follow the cursor (it needs hover picking) and the slab has no fill (`missing feature`, `defer`).
- [ ] **Step 8: Run the gate and the snapshots.** Commit `feat: lasso modes and plane overlays`.

### Task 5: Transform and Clip box

**Files:**
- Modify: `crates/cirrus-app/src/app/panels.rs` (Inspector Transform and Clip box sections, `options_bar`)
- Modify: `crates/cirrus-app/tests/ui_snapshots.rs` (new `clip_tool`), `docs/design/divergences.md`, `PROGRESS.md`

**Interfaces:**
- Consumes: `scene.preview_clip`, `scene.commit_preview`, `Command::ResetClip`, `run_command`.

- [ ] **Step 1: Always editable** (design-system principle 3 and section 6, row F).
  - Remove the `add_enabled_ui(tool == …)` wrappers and the "Select the … tool to edit." lines from the Transform and Clip box sections.
  - Keep opening the section when its tool is chosen (`open_with`), and keep the preview, commit and Esc-cancel logic unchanged.
- [ ] **Step 2: Clip box options bar.**
  - "Keep inside" and "Keep outside" radios bound to the selected cloud's `clip.keep_inside`. A change calls `preview_clip` then `commit_preview`, so it is one undo step.
  - A "Reset" button runs `Command::ResetClip`.
  - Disabled reasons: "Select a cloud first", or "Turn on the clip box in the Inspector" when the cloud has no clip.
  - Remove the Inside and Outside radios from the Inspector; it keeps the Clip checkbox, Min and Max.
- [ ] **Step 3: Snapshot** `clip_tool` (key `C`, no cloud: radios disabled). Capture `--tool clip` and `--tool transform` with the fixture and read them: `SKY` clip edges and pivot, and Inspector fields enabled.
- [ ] **Step 4: Log rows:**
  - Transform: no axis gizmo with X, Y and Z letters, no delta label, and no Move/Rotate, Space or Snap settings (`missing feature`, `defer`).
  - Clip box: no face handles, no "+X face · 0.84 m" label, no dimming of clipped points while the tool is open, and no "Fit to selection" (`missing feature`, `defer`).
- [ ] **Step 5: Run the gate and the snapshots.** Commit `feat: keep transform and clip editable`.

### Task 6: Measure label and inspect card

**Files:**
- Modify: `crates/cirrus-app/src/measurements.rs` (`measure_label`, `delta_text`), `crates/cirrus-app/src/app.rs` (marks use `measure_label`), `crates/cirrus-app/src/viewport.rs` (`paint_measurements` label, `inspect_card`), `crates/cirrus-app/src/app/panels.rs` (`measurements_section` delta line)
- Modify: `docs/design/divergences.md`, `PROGRESS.md`

**Interfaces:**
- Produces, in `measurements.rs`:
  - `pub fn measure_label(number: usize, ends: [DVec3; 2], selected: bool) -> String`. `number` is 1-based, matching the Measures list.
  - `pub fn delta_text(delta: DVec3) -> String`.

- [ ] **Step 1: Write the failing test** `measure_label_formats`:
  - `delta_text(DVec3::new(3.0, 4.0, 0.0))` is "Δx 3.00 · Δy 4.00 · Δz 0.00".
  - `measure_label(3, [DVec3::ZERO, DVec3::new(3.0, 4.0, 0.0)], false)` is "#3 · 5.000".
  - With `selected` true it is "#3 · 5.000\nΔx 3.00 · Δy 4.00 · Δz 0.00".
- [ ] **Step 2: Run** `cargo test -p cirrus-app measure_label`. Expected: FAIL.
- [ ] **Step 3: Implement**, then use the new label on the viewport:
  - Draw it in mono 12 `viewport_text()` on a `VIEWPORT` rounded rect (radius 4, 4 × 2 padding) so it reads over bright points.
  - The line and picks keep `MEASURE`, or `SKY` when highlighted.
  - The Measures list Δ line uses `delta_text`.
- [ ] **Step 4: Inspect card** (design-system section 9):
  - `popover_frame()`, `POPOVER_WIDTH`, still pinned at the viewport's bottom left at `VIEWPORT_INSET`.
  - A two-column grid of name and mono value: X, Y and Z (3 decimals, world), RGB, Intensity, Class, Cloud. Class is the `classification` extra's code plus the class name when `scene.classes` has that code. Leave out rows the hit lacks.
  - Other extras and the normal follow as rows.
  - Footer in small `INK_3`: "Node <name> record <n>", and the existing loaded-detail disclaimer.
- [ ] **Step 5: Capture** `--tool measure` and `--tool inspect` with the fixture and read them.
- [ ] **Step 6: Log rows:**
  - Measure: no unit suffix, because units are the source's and unknown (`data`).
  - Measure: no "± 4 mm at this zoom" line, no live dashed length to the cursor, no Snap to setting, no framing on row click, no Del for the highlighted measure, and no "Copy as CSV" or "Delete all" (`missing feature`, `defer`).
  - Inspect: no Pin button, and the card does not follow the pick (`missing feature`, `defer`).
- [ ] **Step 7: Run the gate.** Commit `feat: restyle measure labels and inspect card`.

### Task 7: View cube and viewport context menu

**Files:**
- Modify: `crates/cirrus-app/src/view_cube.rs` (size, inset, labels), `crates/cirrus-app/src/theme.rs` (constants), `crates/cirrus-app/src/viewport.rs` (`ViewportFrame::response`), `crates/cirrus-app/src/app.rs` (`context_pixel`, menu wiring, tests), `crates/cirrus-app/src/app/panels.rs` (`viewport_menu`, `viewport_action`)
- Modify: `docs/design/divergences.md`, `PROGRESS.md`

**Interfaces:**
- Produces, in `theme.rs`: `VIEW_CUBE_SIZE: f32 = 74.0` and `VIEW_CUBE_INSET: f32 = 14.0`, replacing `SIZE` and `MARGIN` in `view_cube.rs`.
- Produces: `ViewportFrame::response: Option<egui::Response>`, the viewport's response, `None` without an engine.
- Produces, on `CirrusApp`:
  - `context_pixel: Option<[u32; 2]>`: the physical pixel of the last right click without drag.
  - `pub(super) enum ViewportAction { InspectPoint, MeasureFrom, ClearSelection }`.
  - `pub(super) fn viewport_action(&mut self, ctx: &egui::Context, action: ViewportAction, pixel: [u32; 2])`.

- [ ] **Step 1: Write the failing tests.**
  - `view_cube.rs`: `face_labels_match_design`: Top "TOP", Bottom "BTM", Front "FRONT", Back "BACK", Left "L", Right "R".
  - `app.rs`: `measure_from_here_starts_fresh`: with `app_harness`, set `tool = Measure` and `measure.pending = Some(endpoint)`, then call `viewport_action(MeasureFrom, [10, 10])`. Expect `measure.pending` to be `None` and `tool` to be `Measure`. The harness has no engine, so no pick is requested.
- [ ] **Step 2: Run** `cargo test -p cirrus-app face_labels measure_from_here`. Expected: FAIL.
- [ ] **Step 3: View cube.** Use the new size, inset and labels. Labels are Inter SemiBold 11 (`theme::SEMIBOLD`) in `viewport_text()`; keep the 11 pt cap and the 80 % face-width fit.
- [ ] **Step 4: Context menu.** `viewport::show` stores the response. The app records `context_pixel` when `response.secondary_clicked()` and calls `response.context_menu(|ui| self.viewport_menu(ui, ctx))`. Items, in design order:
  - "Inspect point" (shortcut text `I`).
  - "Measure from here" (`M`).
  - "Clear selection" (`Esc`), disabled with its `command_state` reason.
- [ ] **Step 5: Implement `viewport_action`.**
  - `InspectPoint`: `run_command(Tool(Inspect))`, then `inspector.request(engine, pixel)` when an engine exists.
  - `MeasureFrom`: `run_command(Tool(Measure))`, `measure.cancel()`, `measure_missed = false`, then the same request.
  - `ClearSelection`: `run_command(ClearSelection)`.
  - Close the menu after any item.
- [ ] **Step 6: Log row:** "Set pivot here" and "Fit to this area" (`missing feature`, `defer`).
- [ ] **Step 7: Run the gate.** Capture `--tool navigate` with the fixture as `.shots/plan03-cube.png` and read it: cube 74 px, 14 px from the corner. Commit `feat: resize view cube and add viewport menu`.

### Task 8: Check

- [ ] **Step 1: Captures.** For each tool `navigate, lasso, plane, transform, clip, measure, inspect`, run `cargo run -p cirrus-app -- --open C:/Users/eugenio.moreira/cirrus-data/tja-drone.octree --tool <tool> --screenshot .shots/plan03-<tool>.png`. Add one empty capture without `--open`. Read every image.
- [ ] **Step 2: Compare** each capture and the refreshed snapshots against design-system sections 2, 6 (row E, view bar, Display popover, view cube), 8, 9 and 11, and boards 02 (Selection) and 09 (Tools). Log every difference a user would see as a row, with causes and decisions per the Global Constraints.
- [ ] **Step 3: Real-app list.** Update the "Owner real-app checklist" in `divergences.md` with what captures cannot show. These need a person at the mouse:
  - Lasso drag and release.
  - Three plane picks and the slab.
  - A pending selection with the selection bar refining.
  - Measure picks and the highlighted label.
  - The inspect card on a hit.
  - The Display popover.
  - Right click versus right drag in the viewport.
  - Hover on the view cube.
  - 150 % scaling.
- [ ] **Step 4: Revise design.** Where the app is right and the design is wrong or impossible in egui, mark the row `revise design` and edit `design-system.md` in the same commit.
- [ ] **Step 5: Run the gate and the snapshots.** Commit `docs: plan 03 check`.

### Task 9: Checkpoint (primary agent)

The owner has asked the controller to run this plan autonomously. The controller decides each row, and the owner reviews the decisions afterwards.

- [ ] **Step 1: Decide every open row** whose plan is 03, every row this plan created, and D-050, which is held for a re-ruling.
  - Give each row a decision: `fix app`, `revise design`, `defer` or `won't fix`.
  - Write it in the row's Decision cell.
  - Add one line per row under a new `## Plan 03 rulings` heading at the end of `divergences.md`, in the form `- Ruling: D-0NN — <decision> — <one-sentence reason>. Controller, <date>; owner review pending.`
  - D-050 (Conversion section in the Inspector): design-system section 1 homes these settings in the Open dialog > Advanced, which is plan 04. The recommended ruling keeps it `defer` to plan 04, so the controls move once.
- [ ] **Step 2: Apply the decisions.**
  - `fix app` rows small enough for this plan get one fix commit (gate, snapshots); larger ones become `defer` to plan 04 or 05.
  - `revise design` rows edit `design-system.md`; the primary agent updates the design artifact (`fff3f9b1-4f4e-4f08-8091-befe5c8b3703`).
  - Fill each closed row's Commit cell.
- [ ] **Step 3: Commit** `docs: close plan 03 review` with the PROGRESS row. Do not delegate this task. Report the rulings to the owner for review, with the captures from Task 8.
