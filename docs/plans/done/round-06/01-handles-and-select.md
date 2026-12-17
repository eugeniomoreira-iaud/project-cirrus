# Plan 01 — Transform handles and cloud selection Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Select clouds by clicking them in the viewport and Shift or Ctrl clicking Scene rows, and move or rotate the selected clouds with viewport handles (arrows and rings), each drag one undo step and one history step per cloud.

**Architecture:** The scene's single `selected_cloud` becomes an ordered set `selected_clouds`; `Scene::selected()` keeps its name but now means "the one selected cloud" and returns `None` for none or several, so every single-cloud consumer stays correct without per-site rules. A group drag is one new undo command, `EditCommand::Group`, staged through the existing preview path (`Scene::preview_transforms`) and committed by `commit_preview_as(StepSource::Move | Rotate, None)`, which records a history step per cloud. Handle geometry and drag math are a pure module (`handles.rs`) tested without a GPU; the app glue (`app/transform_handles.rs`) turns egui pointer input into drag calls and hands the viewport a `GizmoView` to paint after navigation, so the gizmo never lags the camera.

**Tech Stack:** Rust; egui/eframe 0.33.3, `egui_kittest` 0.33.3, wgpu 27, glam `DVec3`/`DQuat`; `cirrus_render::{Camera, Transform, PickHit}`; round 05 plan 06's transform history (`transform_steps.rs`, `Scene::commit_preview_as`).

**Spec:** No separate spec; the owner request (in this plan's Decisions) plus [design-system.md](../../../design/design-system.md) section 9 (Transform row: "Axis gizmo with letters. Delta label. One undo step per drag."), section 2 (`AXIS_X`/`AXIS_Y`/`AXIS_Z`, `SKY`), [toolbars.md](../../../specs/done/round-06/toolbars.md) rev 2 sections 2.2 and 3 (click-select lives in Navigate; `TransformMode(Move)`/`TransformMode(Rotate)` command ids), [tool-icons.md](../../../design/tool-icons.md) (Move `ARROWS_OUT_CARDINAL`, Rotate `ARROW_CLOCKWISE` kept), [divergences.md](../../../design/divergences.md) D-063. Repo rules: [AGENTS.md](../../../../AGENTS.md).

## Decisions for the owner

Owner request: Transform tool viewport handles (arrows move along X/Y/Z, rings rotate about the pivot, pivot visible), each drag one undo step and one history step (`Move`/`Rotate`), screen-constant size, axis colours, hover highlight, Esc cancels, optional modifier snapping, Inspector fields keep working; click a cloud to select it (Navigate), click empty space clears, Shift-click adds or removes, Shift-click on Scene rows (Ctrl if cheap), a viewport highlight and a minimal multi-cloud Inspector; handles move or rotate every selected cloud as a group about the selection centroid, one undo step, one history step per cloud. Calls made:

- **Two modes, not one combined gizmo.** Move shows the three arrows, Rotate the three rings, as toolbars.md section 2.2 already planned. `Command::TransformMode(Move | Rotate)` exists now (labels `Move`, `Rotate`, icons `ARROWS_OUT_CARDINAL`, `ARROW_CLOCKWISE`, no keys, Tools menu after Transform); the options bar shows a two-button segmented control. The toolbars plan turns them into flyout members. T keeps the last mode.
- **World axes only.** The design's Space (World, Cloud) toggle is left out; arrows and rings follow scene X, Y, Z. Logged as a divergence.
- **Snap is Ctrl held while dragging, steps 0.1 scene units and 5°.** No Snap checkbox. The board's 0.01 m is sub-pixel at site zoom, so it would look like no snap. Shift stays free for selection. Logged as a divergence.
- **Hover highlight is width, not colour.** A hovered or dragged handle draws 4 px instead of 2 px in its own axis colour, so X/Y/Z colour and letter keep their meaning (DS principle 8).
- **Screen-constant size.** Arrow 90 px, ring radius 70 px (logical), hit radius 6 px; an arrow whose projected length is under 20 % of 90 px (axis nearly toward the eye) is neither drawn nor hit.
- **Move tracks the cursor exactly** (closest point between the pixel ray and the axis line, so perspective is exact); **Rotate uses the screen angle** swept around the projected centre (robust when a ring is edge-on).
- **Group centre** is the mean of the selected visible clouds' world pivots (`pivot_world`); one cloud rotates about its own pivot, so its translation does not change. The pivot cross stays the existing `SKY` crosshair; with several clouds it marks the group centre. Pivot dragging is not added (the Inspector Pivot field covers it).
- **Hidden selected clouds stay out of the group**: they are not moved and do not count toward the centre.
- **Selection model.** `Scene.selected_clouds: Vec<CloudKey>` in click order. `Scene::selected()` returns the cloud only when exactly one is selected. Scene selection is not undoable and not saved (as today).
- **Click-select works in Navigate and Transform** (a click that is not on a handle). A plain click on a cloud selects only it; Shift or Ctrl click toggles it; a plain click on empty space clears; Shift or Ctrl click on empty space does nothing. Scene rows: plain click selects only that row, Shift or Ctrl click toggles it.
- **Changing the selected cloud still drops a pending point selection** (existing `sync_selection` rule, which already applied to row clicks). With several clouds selected there is no one cloud for point selection, so it drops too.
- **Viewport highlight** is a dashed 1 px `SKY` box (the cloud's bounding box under its transform) around each selected visible cloud, drawn in Navigate and Transform only. No GPU tint or outline: it costs a shader change and would fight the colour modes and the registration tints.
- **Inspector with several clouds**: a summary only (`{n} clouds selected`, the names, one note). No common fields, no History. With none selected while clouds are open it says `Select a cloud to view its properties`.
- **Single-cloud copy** becomes `Select one cloud first` everywhere it was `Select a cloud first` (true for none and for several).
- **Undo of a group** is one `EditCommand::Group`. Closing one of its clouds drops the whole group command from the undo stack (like a closed cloud's own commands today); undo of the others' move is lost in that rare case.
- **Scene file version stays 4.** `StepSource` gains `Move` and `Rotate`; older builds cannot read a scene with those steps, as with plan 06's fields.
- **Shortcuts other than Esc do not run during a handle drag**, so Ctrl Z or a tool key cannot land mid-drag.

### Single-cloud consumers with several clouds selected

Every consumer of the old `selected_cloud` and its rule after this plan. "One" means it reads `Scene::selected()` and treats several like none.

| Consumer | Rule with several selected |
|---|---|
| Transform handles (new) | Group: every selected visible cloud |
| Fit selected (F, row double-click) | Fits the union of the selected visible clouds |
| Inspector (Info, Transform, Clip box, Registration, History) | Summary only; fields need one cloud |
| Reset transform, Reset clip, Color by, Display popover, palette uniform colour | One; disabled `Select one cloud first` |
| Select all, Invert, Lasso, Plane (point selection) | One; Lasso and Plane say `Select one cloud to edit.` |
| Clip tool options bar | One; `Select one cloud first` |
| Filters dialog | One; `Select one cloud first` |
| Align by pairs, Fine align (`Session::new`, `select_session_cloud`) | Unchanged: falls back to its own moving-cloud choice; entering selects only the session cloud |
| Row actions (Fit, Rebuild cache, Use as reference, Remove from scene) | Act on the clicked row; Rebuild and Reference first select only that row (as today) |
| Pending point selection (`sync_selection`) | Dropped when the one selected cloud changes or becomes several |
| Error card dismiss (`states.rs`), `selected_cloud_error` | One |
| Measure, Inspect point, Export LAS/LAZ, Export report, Delete selection (Del), Undo/Redo | Unaffected (they never used the selected cloud for their target) |
| Scene load (`scene_file.rs`), `add_cloud`, `remove_cloud` | Load selects the first cloud when none; adding selects only the new cloud; removing a selected cloud keeps the others, and selects the first cloud when none is left |

## Global Constraints

- egui/eframe 0.33.3 and wgpu 27 pins stay. No new dependency.
- New files: `crates/cirrus-app/src/handles.rs` (`pub mod handles;` in `lib.rs`), `crates/cirrus-app/src/app/transform_handles.rs` (`mod transform_handles;` in `app.rs`).
- No colour literals outside `theme.rs` (`tests/conformance.rs`). New `theme.rs` constants (logical px): `HANDLE_ARROW: f32 = 90.0`, `HANDLE_RING: f32 = 70.0`, `HANDLE_HEAD: f32 = 10.0`, `HANDLE_WIDTH: f32 = 2.0`, `HANDLE_HOVER_WIDTH: f32 = 4.0`, `HANDLE_HIT: f32 = 6.0`, `SELECTION_BOX_WIDTH: f32 = 1.0`. Handle colours `AXIS_X`, `AXIS_Y`, `AXIS_Z` by axis index 0, 1, 2; selection box `SKY` dashed with `GUIDE_DASH`/`GUIDE_GAP`.
- Viewport geometry is in physical pixels (as `project_segment`); multiply the logical constants by `ctx.pixels_per_point()`.
- Snap: `handles::MOVE_SNAP = 0.1`, `handles::ROTATE_SNAP_DEGREES = 5.0`, applied to the drag amount (the delta), not the absolute value. Modifier: `Modifiers::command` (Ctrl).
- `−` is U+2212, `°` U+00B0, `Δ` U+0394, `·` U+00B7.
- Copy (exact):
  - Commands: `Move`, `Rotate`.
  - Hints (≤ 70 chars): Navigate `Click selects (Shift adds) · drag orbits · middle pans · wheel zooms`; Transform with no visible selected cloud `Select a cloud first to transform it`; Move `Drag an arrow to move · Ctrl snaps to 0.1 · Esc cancels`; Rotate `Drag a ring to rotate · Ctrl snaps to 5° · Esc cancels`.
  - Delta label: Move `Δx +0.250` / `Δy −1.300` (three decimals); Rotate `Rz +12.5°` (one decimal). Sign is `+` or `−`; zero prints `+0.000` / `+0.0°`.
  - History step labels `Move`, `Rotate`.
  - Inspector: several `{n} clouds selected`, then each name, then `Move or rotate them together with the Transform tool (T). Select one cloud to edit its values.`; none selected with clouds open `Select a cloud to view its properties`; no clouds `Open a cloud to view its properties` (unchanged).
  - Single-cloud reason `Select one cloud first` (replaces `Select a cloud first` in `app.rs` `NO_CLOUD`, `app/panels.rs` Clip options and Display popover, `app/filter_dialog.rs`); `Scene::set_color_mode` error `Select one cloud first.`; Lasso/Plane message `Select one cloud to edit.`
  - Scene row hover, last line: `Shift or Ctrl click adds or removes · double-click fits · right-click for more`.
- Gate per AGENTS.md: `cargo fmt --all --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace`. Tasks 1, 2 and 5 also run `cargo test --workspace -- --ignored`; refresh a changed snapshot with `UPDATE_SNAPSHOTS=1 cargo test -p cirrus-app <name> -- --ignored` and look at each PNG before committing it.
- Each task commit sets its row in [PROGRESS.md](PROGRESS.md) to `done` with the short SHA; a final docs commit fills the SHAs and records rulings, as in round 05.

## Review Focus

- Esc during a drag must put every cloud of the group back, add no undo step, and leave the next Inspector edit working (the Inspector's own Escape handler must not set `edit_cancelled` for a handle drag) — `escape_cancels_a_drag_and_keeps_inspector_edits` (Task 5).
- A cloud closed or replaced while a group preview is pending must not leave the other clouds moved with nothing to undo — `removing_a_cloud_cancels_a_group_preview` (Task 3).
- Hidden selected clouds must not move and must not shift the gizmo centre — `hidden_clouds_stay_out_of_the_group` (Task 5).
- Survey coordinates (offsets near 5e6) must rotate about the group centre without losing precision: points within 1e-6 — `rotate_about_at_survey_offsets` (Task 4).
- With several clouds selected no single-cloud command may act on one of them silently — `several_clouds_disable_single_cloud_commands` (Task 1).

---

### Task 1: Cloud selection set, Scene rows and the Inspector summary

**Files:**
- Modify: `crates/cirrus-app/src/scene.rs`, `scene_file.rs` (literal, load), `view_cube.rs` (literal), `app.rs` (literal, `NO_CLOUD`, `select`, `plane_pick`, `rebuild_selected_cloud`, `selected_cloud_error`, `click_modifiers`), `app/panels.rs` (`scene_panel`, `inspector`, Clip options, Display popover), `app/states.rs`, `app/filter_dialog.rs`, `app/register_panel.rs` (`select_session_cloud`), every test that writes `selected_cloud` (`app.rs`, `app/dialogs.rs`, `app/history_panel.rs`, `app/panels.rs`, `app/register_panel.rs`, `scene.rs`, `tests/scene_roundtrip.rs`)

**Interfaces:**
- Produces:
  - `Scene.selected_clouds: Vec<CloudKey>` (replaces `selected_cloud`), click order, no duplicates.
  - `Scene::selected(&self) -> Option<&CloudState>` — the cloud when exactly one is selected, else `None`.
  - `Scene::is_selected(&self, key: CloudKey) -> bool`.
  - `Scene::selected_states(&self) -> Vec<&CloudState>` — selected clouds in scene order.
  - `Scene::select_only(&mut self, key: CloudKey)`, `Scene::toggle_selected(&mut self, key: CloudKey)`, `Scene::clear_cloud_selection(&mut self)` — each calls `commit_preview()` first when the set changes.
  - `add_cloud` → `select_only` the new cloud; `remove_cloud` drops the key and, when the set becomes empty because of it, selects the first remaining cloud; `scene_from_file` selects the first loaded cloud when the set is empty.
  - `Scene::fit_selected` fits the union of `transformed_bounds` of the selected visible clouds.
  - `pub(super) fn click_modifiers(ctx: &egui::Context) -> egui::Modifiers` in `app.rs` — the modifiers of this frame's last primary-button release event, else `input.modifiers` (kittest's `click_modifiers` resets the modifiers within the same frame).

- [ ] **Step 1: Write failing tests**
  - scene.rs `cloud_selection_selects_toggles_and_clears` (`two_cloud_scene`, `key(1)`, `key(2)`): `select_only(key(1))` → `selected()` is cloud 1; `toggle_selected(key(2))` → `selected()` is `None`, `is_selected` both, `selected_states()` names `["cloud 1", "cloud 2"]`; `toggle_selected(key(1))` → `selected()` is cloud 2; `clear_cloud_selection()` → empty; `select_only(key(2)); remove_cloud(key(2))` → `selected()` is cloud 1; `add_cloud(cloud(3, 5.0, 6.0, Vec::new()))` → only cloud 3 selected; `toggle_selected(key(1))`, `remove_cloud(key(1))` → only cloud 3 selected.
  - scene.rs `fit_selected_fits_every_selected_cloud`: both selected, `fit_selected([800, 600])` → `camera.target` within 1e-9 of `(1, 1, 1)` (union of `[-1, 1]³` and `[1, 3]³`); hide cloud 2 → target `(0, 0, 0)`.
  - app.rs `several_clouds_disable_single_cloud_commands` (harness, `two_cloud_scene`, both selected): `command_state` of `ResetTransform`, `ColorBy(ColorMode::Elevation)`, `Filter(0)`, `SelectAll`, `InvertSelection` is `Err("Select one cloud first")`; `FitSelected` is `Ok(())`.
  - app/panels.rs `shift_and_ctrl_click_rows_select_several_clouds` (harness, `two_cloud_scene`): click `cloud 1` → only cloud 1 selected; `click_modifiers(Modifiers::SHIFT)` on `cloud 2` → both, and the Inspector shows `2 clouds selected`; `click_modifiers(Modifiers::COMMAND)` on `cloud 1` → only cloud 2, Inspector header `cloud 2`; plain click on `cloud 1` → only cloud 1; clearing the set → `Select a cloud to view its properties`.
  - Update existing tests that expect `Select a cloud first` (`display_controls_without_cloud`) to the new copy.
- [ ] **Step 2: Run** `cargo test -p cirrus-app -- cloud_selection fit_selected_fits several_clouds shift_and_ctrl` — Expected: compile FAIL (`selected_clouds`).
- [ ] **Step 3: Implement** per Interfaces and the consumer table. Scene rows: `row.clicked()` with `shift || command` in `click_modifiers` → `toggle_selected`, else `select_only`; every selected row gets the `SELECTED` fill and SemiBold name. Inspector: several → the summary copy (header `NAME_TEXT` SemiBold, names `INK_2`, note small `INK_3`) and return.
- [ ] **Step 4: Run** the gate and `cargo test --workspace -- --ignored` — Expected: PASS; refresh and look at any snapshot whose text changed.
- [ ] **Step 5: Commit** `feat: select several clouds from the scene panel` with the PROGRESS row.

### Task 2: Click-select in the viewport and the selection box

**Files:**
- Modify: `crates/cirrus-app/src/app.rs` (pick request and routing, `tool_hint`), `scene.rs` (`selection_edges`), `viewport.rs` (`show` parameter, dashed painting)

**Interfaces:**
- Consumes: Task 1's `select_only`, `toggle_selected`, `clear_cloud_selection`, `selected_states`, `click_modifiers`.
- Produces:
  - `CirrusApp::click_select(&mut self, hit: Option<PickHit>, modifiers: egui::Modifiers)` — `Some(hit)`: `shift || command` → `toggle_selected(hit.point.cloud)`, else `select_only`; `None`: plain → `clear_cloud_selection`, with Shift or Ctrl → nothing.
  - Pick request: in `update`, the click branch also requests a pick for `Tool::Navigate | Tool::Transform` and stores `click_modifiers(ctx)` in `edit_tool.pick_modifiers`; `poll_engine_events` routes `RenderEvent::Pick` for those tools to `click_select` when `inspector.is_current(request)`.
  - `scene::selection_edges(cloud: &CloudState) -> Vec<[DVec3; 2]>` — the 12 world edges of `metadata.bounding_box` corners mapped as `transformed_bounds` maps them (`local_to_world(global − offset, offset)`).
  - `viewport::show` gains `selection_edges: &[[DVec3; 2]]`, painted dashed `SKY` at `SELECTION_BOX_WIDTH` before the measurement marks; the app passes the edges of every selected visible cloud in Navigate and Transform, else empty.

- [ ] **Step 1: Write failing tests**
  - app.rs `click_select_follows_picks` (harness, `two_cloud_scene`; `PickHit` on cloud 2 built as in `viewport.rs` tests): hit 2 plain → only 2; hit 1 Shift → both; hit 1 Ctrl → only 2; `None` Shift → still only 2; `None` plain → none.
  - scene.rs `selection_edges_follow_the_transform`: cloud 1 at identity → 12 edges, every endpoint coordinate in `{-1, 1}`; after `set_transform` translating `(1, 0, 0)` every x in `{0, 2}`.
  - Extend `tool_hints_are_short_and_unprefixed`: Navigate hint equals the Global Constraints copy.
- [ ] **Step 2: Run** `cargo test -p cirrus-app -- click_select selection_edges tool_hints` — Expected: FAIL.
- [ ] **Step 3: Implement** per Interfaces.
- [ ] **Step 4: Run** the gate and `cargo test --workspace -- --ignored` — Expected: PASS. Real-app check: `cargo run -p cirrus-app -- --open <octree> --screenshot .shots/select.png --screenshot-after 8` shows the dashed box around the opened (selected) cloud.
- [ ] **Step 5: Commit** `feat: click a cloud in the viewport to select it` with the PROGRESS row.

### Task 3: Group transform commands with Move and Rotate steps

**Files:**
- Modify: `crates/cirrus-app/src/undo.rs`, `scene.rs` (`preview_transforms`, `stage`, `commit_preview_as`, `apply`, `remove_cloud`), `transform_steps.rs` (`StepSource`)

**Interfaces:**
- Produces:
  - `EditCommand::Group(Vec<EditCommand>)` (inner commands are `Transform`); `EditCommand::touches(&self, key: CloudKey) -> bool` replaces `key()` (a group touches every inner key); `UndoStack::remove_cloud` drops every command that touches the key.
  - `StepSource::Move` and `StepSource::Rotate`, labels `Move` and `Rotate`.
  - `Scene::preview_transforms(&mut self, values: &[(CloudKey, Transform)]) -> Result<(), String>` — validates every value (`valid_transform`) and key before changing any cloud; sets them; stages `Group` of `Transform { key, before, after, steps: default }`. A staged `Group` with the same keys in the same order merges (first `before`s, latest `after`s); anything else commits the pending preview first, as `stage` does today.
  - `commit_preview_as(source, rms)` on a `Group`: changed when any inner `before != after`; each inner command whose `cloud_matrix` changed records its steps exactly as a single `Transform` does today (move that block into a private helper both paths call); one command is pushed.
  - `apply` on a `Group`: inner commands in reverse order for undo, in order for redo.
  - `remove_cloud`: a pending preview that touches the cloud is cancelled (`cancel_preview`) instead of dropped.

- [ ] **Step 1: Write failing tests** (scene.rs, `two_cloud_scene`, `t(x)` = identity at the cloud's pivot translated by `(x, 0, 0)`)
  - `group_drag_is_one_undo_step_with_a_step_per_cloud`: `preview_transforms` both to `t(1)`, then to `t(2)`, `commit_preview_as(StepSource::Move, None)` → `history.undo_len() == 1`; `steps(1)` and `steps(2)` labels `["Start", "Move"]`; `undo()` → both identity, no steps; `redo()` → both `t(2)`, steps back.
  - `group_preview_validates_before_changing_anything`: one value with `scale = 0.0` → `Err`, both clouds unchanged, `preview` is `None`.
  - `cancelled_group_preview_restores_every_cloud`: preview both to `t(1)`, `cancel_preview()` → both identity, no undo.
  - `removing_a_cloud_cancels_a_group_preview`: preview both to `t(1)`, `remove_cloud(key(1))` → cloud 2 identity, `preview` `None`; then a committed group of cloud 2 and a new third cloud, `remove_cloud` of the third → `history.can_undo() == false`.
  - `inspector_edit_after_a_group_preview_commits_the_group`: preview group, then `preview_transform(key(1), t(5))` → the group is on the undo stack (`undo_len() == 1`) and cloud 2 keeps `t(1)`.
  - transform_steps.rs: `label` of `Move` and `Rotate`; a step with `Rotate` round-trips through `serde_json`.
- [ ] **Step 2: Run** `cargo test -p cirrus-app -- group_ removing_a_cloud inspector_edit_after transform_steps` — Expected: compile FAIL (`Group`, `Move`).
- [ ] **Step 3: Implement** per Interfaces; fix every `key()` caller and exhaustive `StepSource` match.
- [ ] **Step 4: Run** the gate — Expected: PASS.
- [ ] **Step 5: Commit** `feat: move several clouds as one undo step` with the PROGRESS row.

### Task 4: Handle geometry and drag math

**Files:**
- Create: `crates/cirrus-app/src/handles.rs`
- Modify: `crates/cirrus-app/src/lib.rs`, `theme.rs` (handle constants)

**Interfaces:**
- Produces (all `pub` in `handles.rs`; pixels are physical, origin top-left, as `project_segment`):
  - `#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)] enum TransformMode { #[default] Move, Rotate }`.
  - `#[derive(Clone, Copy, Debug, PartialEq, Eq)] enum Handle { Arrow(usize), Ring(usize) }` — axis 0, 1, 2 = X, Y, Z.
  - `struct GizmoView { pub center: DVec3, pub mode: TransformMode, pub active: Option<Handle>, pub label: Option<String>, pub captured: bool }`.
  - `fn pixel_ray(camera: &Camera, viewport: [u32; 2], pixel: DVec2) -> (DVec3, DVec3)` — world origin and unit direction: invert `camera.view_projection(viewport)`, unproject the pixel at two NDC depths, add `camera.origin()` back.
  - `fn world_per_pixel(camera: &Camera, viewport: [u32; 2], center: DVec3) -> f64` — distance between the points of the rays through `center`'s pixel and one pixel to its right that are closest to `center` (right for perspective and orthographic).
  - `fn handle_lines(camera: &Camera, viewport: [u32; 2], center: DVec3, mode: TransformMode, pixels_per_point: f32) -> Vec<(Handle, Vec<DVec2>)>` — Move: per axis `[base, tip]` of the world segment `center → center + axis · HANDLE_ARROW · ppp · world_per_pixel`, left out when its projected length is under `0.2 · HANDLE_ARROW · ppp`; Rotate: per axis a closed 65-point loop of the circle of radius `HANDLE_RING · ppp · world_per_pixel` in the plane normal to the axis. Points through `project_segment`; a line with an unprojectable point is left out.
  - `fn hit(lines: &[(Handle, Vec<DVec2>)], pixel: DVec2, radius: f64) -> Option<Handle>` — the handle whose polyline is nearest to `pixel`, if within `radius`.
  - `fn move_amount(camera: &Camera, viewport: [u32; 2], center: DVec3, axis: usize, press: DVec2, now: DVec2) -> Option<f64>` — along-axis parameter of the closest point on the line `center + s · axis` to the ray through `now`, minus the same for `press`; `None` when either ray is within 1e-6 of parallel to the axis.
  - `fn rotate_angle(camera: &Camera, viewport: [u32; 2], center: DVec3, axis: usize, press: DVec2, now: DVec2) -> Option<f64>` — radians: the signed screen angle swept from `press` to `now` around `center`'s pixel (counter-clockwise on screen positive, y up), negated when the axis points away from the viewer (`axis · ray_dir_at_center > 0`); `None` when either pixel is within 1 px of the centre pixel.
  - `fn rotate_about(transform: Transform, offset: DVec3, center: DVec3, rotation: DQuat) -> Transform` — `rotation' = rotation_delta · rotation`; `translation' = center + rotation_delta · (offset + pivot + translation − center) − offset − pivot`; pivot and scale unchanged.
  - `fn snap(value: f64, step: f64) -> f64` = `(value / step).round() * step`; `const MOVE_SNAP: f64 = 0.1`; `const ROTATE_SNAP_DEGREES: f64 = 5.0`.
  - `fn delta_label(handle: Handle, amount: f64) -> String` — Global Constraints copy; `amount` is scene units for arrows, radians for rings.
  - `fn group_center(clouds: &[&CloudState]) -> Option<DVec3>` — mean of `scene::pivot_world`, `None` when empty.

- [ ] **Step 1: Write failing tests** (in `handles.rs`; `top()` = `Camera::fit(Aabb::new([-1.0; 3], [1.0; 3]), 800.0 / 600.0)` with yaw `−π/2`, pitch `π/2` as `Scene::top`, viewport `[800, 600]`, `px(p)` = `project_segment(&cam, vp, p, p).unwrap()[0]`)
  - `pixel_ray_passes_through_the_projected_point`: perspective and orthographic `top()`; for `p = (0.3, −0.2, 0.1)` the ray through `px(p)` passes within 1e-6 of `p`.
  - `move_tracks_the_cursor_along_the_axis`: `move_amount(.., ZERO, 0, px(ZERO), px(DVec3::X * 0.75))` within 1e-6 of `0.75` (perspective and orthographic); axis 2 in `top()` → `None`.
  - `rotate_angle_is_right_handed`: `rotate_angle(.., ZERO, 2, px(X · 0.5), px(Y · 0.5))` within 1e-6 of `+π/2`; with pitch set to `−π/2` (looking up from below, the screen mirrored) the same drag is still `+π/2`, because the sign follows the axis, not the screen.
  - `move_handles_skip_the_axis_toward_the_eye_and_hit_the_tip`: `handle_lines(top(), .., Move, 1.0)` has `Arrow(0)` and `Arrow(1)` only; `Arrow(0)`'s length within 1 px of 90; `hit` at its tip with radius 6 → `Arrow(0)`; 20 px from every line → `None`. With `pixels_per_point = 2.0` the length is within 2 px of 180.
  - `rings_are_screen_constant`: Rotate → three loops of 65 points; `Ring(2)` in `top()` stays within 1 px of radius 70 around `px(ZERO)` for perspective at two camera distances.
  - `rotate_about_keeps_the_pivot_and_turns_points`: `rotate_about(t, offset, pivot_world, q)` of a scaled, rotated `t` leaves `translation` within 1e-12; about another centre `c`, every local point maps to `c + q · (old_world − c)` within 1e-9.
  - `rotate_about_at_survey_offsets`: offset `(5e6, 4e6, 100)`, centre at the cloud's world pivot plus `(10, 0, 0)`, `q` = 30° about Z → local `(3, 4, 5)` maps within 1e-6 of `c + q · (old_world − c)`.
  - `snap_and_labels`: `snap(1.04, 0.1)` within 1e-12 of `1.0`; `snap(−0.26, 0.1)` of `−0.3`; `delta_label(Arrow(0), 0.25) == "Δx +0.250"`, `(Arrow(1), −1.3) == "Δy −1.300"`, `(Ring(2), 12.5°) == "Rz +12.5°"`, `(Arrow(2), 0.0) == "Δz +0.000"`.
  - `group_center_is_the_mean_pivot`: `two_cloud_scene` → `(1, 1, 1)`; empty → `None`.
- [ ] **Step 2: Run** `cargo test -p cirrus-app -- handles::` — Expected: compile FAIL (no module).
- [ ] **Step 3: Implement** per Interfaces.
- [ ] **Step 4: Run** the gate — Expected: PASS.
- [ ] **Step 5: Commit** `feat: handle geometry and drag math` with the PROGRESS row.

### Task 5: Handles in the Transform tool

**Files:**
- Create: `crates/cirrus-app/src/app/transform_handles.rs`
- Modify: `crates/cirrus-app/src/app.rs` (`handles` field, `mod`, `update` order, `escape_idle`, shortcuts skip, `run_command`, `tool_hint`, pivot overlay), `commands.rs` (`TransformMode`, labels, icons, Tools menu, command tests), `app/panels.rs` (options bar, Inspector Escape guard), `viewport.rs` (`gizmo` parameter, capture, painting)

**Interfaces:**
- Consumes: Task 4's `handles::*`; Task 3's `preview_transforms`, `StepSource::{Move, Rotate}`; Task 1's `selected_states`.
- Produces:
  - `handles::HandleState { pub mode: TransformMode, pub hover: Option<Handle>, pub drag: Option<Drag>, pub cancelled: bool }` (`Default`) and `handles::Drag { pub handle: Handle, pub press: DVec2, pub center: DVec3, pub start: Vec<(CloudKey, Transform, DVec3)>, pub amount: f64 }` (start: key, transform, offset); `CirrusApp.handles: HandleState`.
  - `Command::TransformMode(TransformMode)` — runs `self.handles.mode = mode` then `set_tool(Tool::Transform)`; in the Tools menu after Transform.
  - In `transform_handles.rs`:
    - `fn gizmo_group(&self) -> Vec<&CloudState>` — `Tool::Transform` only: selected visible clouds.
    - `pub(super) fn begin_handle_drag(&mut self, handle: Handle, press: DVec2)` — records `group_center` and the group's start transforms; no-op for an empty group.
    - `pub(super) fn drag_handle_to(&mut self, pixel: DVec2, snap: bool)` — `amount` from `move_amount` or `rotate_angle` (keep the last amount on `None`), snapped when `snap`; `preview_transforms` of start transforms translated by `axis · amount` or `rotate_about(.., center, DQuat::from_axis_angle(axis, amount))`; on `Err` cancel the drag and set `transient_error`.
    - `pub(super) fn end_handle_drag(&mut self)` — `commit_preview_as(Move | Rotate, None)`, `drag = None`.
    - `pub(super) fn cancel_handle_drag(&mut self)` — `cancel_preview()`, `drag = None`, `cancelled = true`.
    - `pub(super) fn update_handles(&mut self, ctx: &egui::Context, rect: egui::Rect) -> Option<GizmoView>` — per frame, before `viewport::show`, with the previous frame's viewport rect: Escape while dragging → `cancel_handle_drag`, checked first and independent of `rect` (headless harnesses have an empty rect); hover from `hit(handle_lines(..), pointer, HANDLE_HIT · ppp)` when not dragging; primary press over a handle → `begin_handle_drag`; held → `drag_handle_to(pointer, modifiers.command)`; release → `end_handle_drag`; `cancelled` clears on release; cursor `Grab` on hover, `Grabbing` while dragging. `captured` is true from the press on a handle through the frame of its release (and while `cancelled`). `label` = `delta_label` while dragging. Centre = drag centre (moved by `axis · amount` in Move) or `group_center`. `None` when the group is empty.
  - `viewport::show` gains `gizmo: Option<&GizmoView>`: while `captured`, navigation gets `left_down = false` and `wheel = 0`, and `frame.clicked` is false; after navigation it paints `handle_lines` with the current camera (axis colour, `HANDLE_WIDTH`, `HANDLE_HOVER_WIDTH` for `active`, a filled `HANDLE_HEAD` triangle at each arrow tip, the axis letter beyond the tip or at the topmost ring point, `label` on a plate beside the centre via `paint_label`).
  - `update`: `handle_shortcuts` is skipped while `handles.drag` is some; `escape_idle` also needs `handles.drag.is_none()`; the click-select pick (Task 2) is not requested on a captured frame; with two or more selected visible clouds in Transform the pivot overlay is `Some((group centre, Vec::new()))`.
  - Inspector Escape: `edit_cancelled = preview.is_some() && !finished && self.handles.drag.is_none()`.
  - Options bar under `Tool::Transform`: separator, then `selectable_value` buttons `Move` and `Rotate` on `handles.mode`. Hints per Global Constraints.

- [ ] **Step 1: Write failing tests** (app/transform_handles.rs, harness with `two_cloud_scene`, both selected, `Tool::Transform`, `scene.top()`, `viewport = [800, 600]`, `px` as Task 4)
  - `arrow_drag_moves_the_group_as_one_step`: `begin_handle_drag(Arrow(0), px(c))`, `drag_handle_to(px(c + X · 1.04), true)` with `c = (1, 1, 1)` → both clouds translated `(1.0, 0, 0)` within 1e-9; `end_handle_drag` → `undo_len() == 1`, both last steps `Move`; `undo()` restores both.
  - `ring_drag_rotates_about_the_group_centre`: `Rotate`, `Ring(2)` from `px(c + X · 0.5)` to `px(c + Y · 0.5)` (`snap` true) → `pivot_world` of cloud 1 within 1e-6 of `(2, 0, 0)` and cloud 2 of `(0, 2, 2)`; last steps `Rotate`.
  - `single_cloud_rotates_about_its_pivot`: only cloud 2 selected (pivot `(2, 2, 2)`), `Ring(2)` from `px(p + X · 0.5)` to `px(p + Y · 0.5)` with `snap` → its `translation` unchanged within 1e-12, rotation within 1e-9 of 90° about Z.
  - `escape_cancels_a_drag_and_keeps_inspector_edits`: only cloud 1 selected, begin and drag an arrow, `harness.key_press(Escape)` and run → cloud 1 identity, `can_undo()` false, `drag` none, `edit_cancelled` false, tool still `Transform`.
  - `hidden_clouds_stay_out_of_the_group`: both selected, cloud 2 hidden → `gizmo_group` is cloud 1 only, an arrow drag leaves cloud 2 identity and no cloud-2 step.
  - commands.rs: `TransformMode(Move)` and `TransformMode(Rotate)` in `every_command_in_one_menu` and the variant count (37); running `TransformMode(Rotate)` sets `Tool::Transform` and `Rotate`.
  - Extend `tool_hints_are_short_and_unprefixed` with both modes, with and without a selection.
- [ ] **Step 2: Run** `cargo test -p cirrus-app -- transform_handles commands tool_hints` — Expected: compile FAIL.
- [ ] **Step 3: Implement** per Interfaces.
- [ ] **Step 4: Run** the gate and `cargo test --workspace -- --ignored` — Expected: PASS. Real-app check: `cargo run -p cirrus-app -- --open <octree> --tool transform --screenshot .shots/handles.png --screenshot-after 8` shows the X and Y arrows with letters at the cloud's pivot over the dashed box; then by hand: drag an arrow and a ring, Ctrl snaps, Esc cancels, Ctrl Z undoes, the History section lists `Move` and `Rotate`.
- [ ] **Step 5: Commit** `feat: move and rotate handles in the viewport` with the PROGRESS row.

### Task 6: Design system, divergences and the viewer guide

**Files:**
- Modify: `docs/design/design-system.md` (sections 6 row D, 9 Transform and Navigate rows, 15 history step labels), `docs/design/divergences.md`, `docs/desktop-viewer.md`, `docs/plans/done/round-06/PROGRESS.md`

- [ ] **Step 1: Design system** (additions only, no rule silently changed): section 6 left panel rows — Shift or Ctrl click adds or removes a cloud, every selected row filled; section 9 Navigate row — click selects, Shift or Ctrl click adds or removes, empty click clears, dashed `SKY` box around selected clouds; Transform row on-canvas — Move arrows and Rotate rings with letters, sizes from Global Constraints, hover width, delta label copy, group drag about the mean pivot; Inspector — the several-clouds summary; section 15 step labels add `Move`, `Rotate`.
- [ ] **Step 2: Divergences** (next IDs, Plan `round 06 plan 01`), each with a ruling line under a new "Round 06 plan 01 rulings" heading ("Controller, {date}; owner review pending"): D-063 "App does" now names the handles, modes and Ctrl snap (decision left to the owner); new rows: Space toggle missing, world axes only (`missing feature`); Snap is Ctrl with 0.1 and 5° instead of a "Snap 0.01 m" checkbox (`behaviour`); selection highlight and multi-cloud Inspector are on no board (`missing feature`).
- [ ] **Step 3: Viewer guide.** `docs/desktop-viewer.md`: selecting clouds (viewport click, Shift and Ctrl, rows, what needs one cloud), Transform handles (modes, Ctrl snap, Esc, undo, history steps, group centre, hidden clouds stay).
- [ ] **Step 4: Run** the gate — Expected: PASS (`tokens_match_design_system` and `keyboard_map_is_bound_or_logged` included).
- [ ] **Step 5: Commit** `docs: handles and cloud selection in the design system` with the PROGRESS row; then the final docs commit fills the SHAs and records rulings.
