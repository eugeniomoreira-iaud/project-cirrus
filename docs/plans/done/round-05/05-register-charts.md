# Plan 05 — Registration charts, residual map, design pass and release prep Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Finish registration for the v0.2.0 release: the charts window and the Refine step's live convergence plot, Review's "Charts…", "Export report…" and "Colour by residual" with the residual colour map, the plan 04 interface gaps a user would hit, a bounded `--screenshot` capture, and the design-system and release docs.

**Architecture:** Charts reuse plan 03's `report::Chart`: a new `app/charts_window.rs` draws any `Chart` with `egui_plot` from `Chart::axes()`, so screen and SVG agree. The residual map adds one display-only `ColorMode::Scalar { limit }` to the renderer: a fifth per-point vertex attribute (`f32`, NaN for none) filled on the read workers by a per-cloud scalar overlay, the twin of the class overlay. The app keeps the `ResidualField` that `refine` already returns and installs an overlay for the moving cloud at the shown result only while Review shows a current refinement with "Colour by residual" on. Everything else is small fixes in existing code.

**Tech Stack:** Rust; egui/eframe 0.33.3, `egui_plot` 0.34.1 (new), wgpu 27 (WGSL), `egui_kittest`; `cirrus_core::register` (plan 02), `registration.rs` and `report.rs` (plan 03), `register_tool.rs` and `app/register_panel.rs` (plan 04).

**Spec:** [registration-design.md](../../../specs/done/round-05/registration-design.md) §2 goal 7, §7.2.4–7.2.5 (Refine, Review), §7.5 (design system), §8.10 (residual map), §10.3 (charts), §11.1 (residual map target), §12, builder-check 6. Design: [design-system.md](../../../design/design-system.md), [divergences.md](../../../design/divergences.md). Parked items: [PROGRESS.md](PROGRESS.md) plans 01 to 04. Repo rules: [AGENTS.md](../../../../AGENTS.md).

## Decisions for the owner

Calls made while writing; each is the smallest reading of the spec that ships.

- **Scope.** Everything PROGRESS.md deferred to plan 05 except owner-hardware acceptance (listed under "Owner acceptance" in PROGRESS.md), plus the plan 04 gaps a user hits: Undo enabled but inert, the Preview toggle stuck on, Review parsing engine wording, "Assign selection here" enabled but inert while registering, and timing-flaky cancel tests. Left parked: reading progress filling twice, the job row one frame late, Select All and Invert editing the region (they edit the region on purpose), per-pair undo, the plan 04 cleanups.
- **One dependency.** `egui_plot = "0.34.1"` (its manifest requires `egui 0.33.0`, default features off); 0.35 needs egui 0.34.
- **Chart tabs.** The window shows one tab per chart `registration::charts()` returns: Convergence, Overlap, Residuals, Pairs, and Scale when scale was estimated. Spec 7.2.5 names four tabs; Overlap is kept because the report already has it and dropping it is extra code. Without a current refinement only Pairs shows.
- **Charts follow the session.** The window draws the current setup and current refinement each frame (no frozen copy), and closes when the session ends. Plots in the window zoom and drag; double click resets to `Chart::axes()`. The live Refine plot is fixed (no zoom or drag).
- **Live plot.** The Refine step plots the running job's rows (`Session.log`). The log is kept after a cancel or failure, so the user sees how far it got, and cleared by the next Run or a finished run (whose log lives in the refinement).
- **Report before Apply.** "Export report…" writes record ID 0 ("not applied yet", already handled by `registration::report`), built when the folder is picked from what Apply would store. A session changed while the picker is open writes the changed state.
- **Scalar storage (cost).** `GpuPoint` grows from 36 to 40 bytes for every resident point, so a given GPU budget holds about 10 % fewer points, whether the map is on or not. Spec §13 hoped to allocate scalars only while the map is on; a separate per-node scalar buffer would have to join the chunked upload, staging and reservation code in `gpu.rs`, the riskiest code to touch before a release. Revisit with a per-node buffer if the owner's acceptance run shows the loss.
- **No-value test.** WGSL `x != x` can be folded away by some shader compilers, so the shader tests the exponent bits (`bitcast<u32>`) for NaN and infinity.
- **Ramp.** ColorBrewer RdYlBu, 5 classes, reversed (colour-blind safe, light middle): `#2C7BB6` at −limit, `#ABD9E9`, `#FFFFBF` at 0, `#FDAE61`, `#D7191C` at +limit; no match `#8A939E`. Interpolated in sRGB like Elevation, clamped at ±d_final. It avoids the tints (`#D4D4D8`, `#A78BFA`) and the pair colours. Sign: positive (red) is a moving point on the outer side of the target surface (the engine orients normals away from the target samples' centroid).
- **Residual values** are `f32` metres, not quantised. They are computed with the shown result (pair or refined) when Review shows a current refinement, and recomputed on each Pairs/Refined flip (builder-check 6); never while a refine runs. "Colour by residual" defaults to on (the spec's Review mock shows it ticked) and draws over the Tint.
- **Legend** sits at the viewport's bottom left. There is no scale bar to sit above (D-059, deferred).
- **Refusal reason.** The engine stores its refusal sentence in a new `Refinement.refusal: Option<String>` (serde default, so saved records still load) and still lists it in `warnings` (spec 9.3: the texts Review shows). Review prints `refusal` and every warning not equal to it, with no wording checks. The pair-precision sentence moves to the engine and gains the allowed figure (the plan 04 panel copy).
- **Stale note copy** becomes "… the pairs, region, options or visible points changed since it ran." (plan 04 parked).
- **Undo** reads disabled exactly when Ctrl Z would do nothing: one predicate serves `undo` and `command_state`.
- **Preview** stays clickable while on, so it can be turned off after the pairs stop solving.
- **Cancel tests.** The product target (500 ms) stays. The job-level test takes the best of three attempts, so one scheduler stall on a loaded CI runner cannot fail it while a real regression (all three slow) still does. The panel test checks behaviour (row gone, message, step) without a clock, since its time includes debug-build UI frames the real app does not wait for. The release benchmark `register_performance` keeps its timed cancels.
- **Capture.** `--screenshot` re-asks for the frame every second and gives up after 60 s with exit code 2, so it never hangs; a capture run prints startup errors instead of opening a modal dialog. `--open` becomes repeatable so a capture can open two clouds. Any environment workaround found for remote desktop is documented in AGENTS.md, not coded.
- **Release.** The workspace version becomes `0.2.0` in this plan, and README and the viewer guide describe registration. Tagging `v0.2.0` stays with the owner, after acceptance.
- **Divergences.** Rows are logged with controller rulings ("owner review pending"), as in round 04. Board 07 is updated after the owner decides them.

## Global Constraints

- egui/eframe 0.33.3 and wgpu 27 pins stay. One new dependency: `egui_plot = "0.34.1"` in `crates/cirrus-app/Cargo.toml`; commit `Cargo.lock` (CI runs `--locked`).
- New file: `crates/cirrus-app/src/app/charts_window.rs` (`mod charts_window;` in `app.rs`). Snapshots go in `crates/cirrus-app/tests/snapshots/register_*.png`.
- No colour literals outside `theme.rs` (`tests/conformance.rs`): app code turns data colours into `Color32` with `theme::rgb`.
- `ColorMode::Scalar` is display-only: never stored in `CloudState.view`, never offered in menus, the palette or the Display popover.
- Scene file version stays 4. `Refinement.refusal` is `#[serde(default)]`.
- `{mm}` = `registration::mm`. `−` is U+2212, `…` is U+2026.
- Copy (exact):
  - Review: buttons `Charts…`, `Export report…` (own row above `Discard` and `Apply to {moving}`); checkbox `Colour by residual` (own line below the Show radio, only while the map can show).
  - Stale note: `Refine is out of date: the pairs, region, options or visible points changed since it ran.`
  - Engine refusals: `Refine made the fit worse (score {mm} mm to {mm} mm). Keeping the pair result.` and `Refine moved the pairs more than their pick precision (pair RMSE {mm} mm to {mm} mm, allowed {mm} mm). Keeping the pair result.` (allowed = `max(pair RMSE of the pair result, pair_slack)`).
  - Charts window: title `Registration charts` (`dialog_title` with `icons::CHART_LINE`), one selectable tab per chart title, button `Close`; Esc closes it.
  - Legend: the ramp bar, then `−{mm} mm … +{mm} mm` (mono, `mm(d_final)`), then `grey: no match`.
  - Draft report errors: `Report not saved: the registration session has ended.`; a refused record (pairs do not solve) gives `Report not saved: {reason}`.
  - Capture give-up (stderr, exit 2): `Screenshot not taken: no frame reached the screen within 60 s.`
- Gate per AGENTS.md: `cargo fmt --all --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace`. Rendering tasks also run `cargo test --workspace -- --ignored` (this machine has an adapter). Snapshots: `UPDATE_SNAPSHOTS=1 cargo test -p cirrus-app register_panel -- --ignored`, then look at each PNG before committing it.
- Each task commit sets its PROGRESS row to `done`; a final docs commit fills the SHAs and records rulings, as in plans 01 to 04.

## Review Focus

- Leaving Review (untick, Esc, Apply) or flipping the shown result must leave no stale residual overlay or Scalar colour on the moving cloud — `colour_by_residual_installs_and_clears` (Task 5).
- A refinement that went out of date must not feed the charts, the residual map or the draft report as current — `charts_window_follows_the_session` (Task 2), `residual_map_follows_the_shown_result` (Task 5), `record_is_what_apply_stores` (Task 3).
- A point with no match must draw grey on every backend, including compilers that fold NaN compares — `scalar_overlay_colours_points` (Task 4).
- A capture run must end on its own: a PNG and exit 0, or exit 2 with a reason within 60 s of `--screenshot-after` — `capture_retries_then_gives_up` (Task 6).
- Exporting before Apply with no session, or with pairs that no longer solve, must say why and write nothing — `draft_report_needs_a_session` (Task 3).

---

### Task 1: Plan 04 leftovers

**Files:**
- Modify: `crates/cirrus-core/src/register/align.rs` (the guard, `Refinement`), `crates/cirrus-core/tests/register.rs`, `crates/cirrus-app/src/app.rs` (`undo`, `command_state`), `app/register_panel.rs` (Review, Pairs, tests), `app/class_tree.rs` (`can_assign`), `register_tool.rs` (cancel test)

**Interfaces:**
- Produces: `Refinement.refusal: Option<String>` (`#[serde(default)]`): the guard's sentence when `offered == Pairs`, else `None`; the same text is still the last entry of `warnings`. `CirrusApp::undo_pops_selection(&self) -> bool` (private): a pending selection exists and the tool is not Register or the session is in the Region step.

- [ ] **Step 1: Write failing tests**
  - core `guard_rejects_a_drifting_corridor`: add `refusal.as_deref() == warnings.last().map(String::as_str)` and `refusal` starts with `Refine `; `guard_accepts_an_improvement`: add `refusal.is_none()`.
  - register_panel.rs: rewrite `review_shows_a_rejected_refine_and_applies_pairs` so the refinement has `offered = Pairs`, `refusal = Some("Refusal worded anyhow.")` and `warnings = ["Refusal worded anyhow.", "Weak along X."]` → exactly one label `Refusal worded anyhow.`, one `! Weak along X.`, `Refined result` disabled, Apply → `applied == Pairs`.
  - `stale_refine_applies_the_pair_result`: expect the new stale copy.
  - `undo_reads_disabled_when_it_would_do_nothing`: `pairs_harness`, a plane op selected on cloud 1, empty history → `command_state(Command::Undo) == Err("Nothing to undo")` in Pairs; `go(Step::Region)` → `Ok(())`.
  - `preview_can_be_turned_off_when_pairs_stop_solving`: three pairs, click `Preview` → `preview`; select row 3, Del → the `Preview` button is enabled; click → `!preview`; the button is now disabled.
  - `assign_here_is_disabled_while_registering`: Register with a pending selection on cloud 1, secondary click the first class row → the `Assign selection here` item is disabled.
- [ ] **Step 2: Run** `cargo test -p cirrus-core guard && cargo test -p cirrus-app -- register_panel class_tree` — Expected: compile FAIL (no `refusal`).
- [ ] **Step 3: Implement.** Engine: set `refusal` from `refused` and use the pair-precision copy above. Review: print `refusal` (WARNING) when rejected, then `! {w}` for each warning `!= refusal`; delete the panel's own sentence formatting and the `ends_with` filter. `undo` and the `Command::Undo` guard in `command_state` both use `undo_pops_selection`. Preview: `add_enabled(solve.is_ok() || session.preview, ..)`. `can_assign` = `command_state(Command::AssignClass(..)).is_ok()`.
- [ ] **Step 4: Make the cancel tests robust.** `register_tool::cancel_ends_the_job_within_500_ms`: up to three attempts (fresh `lattice_scene` and job each, `cancel()` then `drain`), each must end `Cancelled`; pass on the first attempt under 500 ms, else fail listing all three durations. `register_panel::cancel_closes_the_job_row`: drop the duration assertion; keep row gone, `Refine cancelled.` and step Refine (the 60 s `wait_for_the_job` guard stays).
- [ ] **Step 5: Run** the gate — Expected: PASS.
- [ ] **Step 6: Commit** `fix: finish the plan 04 register leftovers` with the PROGRESS row.

### Task 2: Charts window and the live convergence plot

**Files:**
- Create: `crates/cirrus-app/src/app/charts_window.rs`
- Modify: `crates/cirrus-app/Cargo.toml`, `Cargo.lock`, `report.rs`, `registration.rs`, `theme.rs`, `register_tool.rs`, `app.rs` (field, window call), `app/register_panel.rs` (Review button, Refine plot)

**Interfaces:**
- Consumes: `Chart`, `Chart::axes`, `Kind`, `SERIES_COLOURS`; `registration::charts`; `Session::{setup, refined, poll, run}`.
- Produces:
  - `report::Series::path(&self) -> Vec<[f64; 2]>` — the points, with `Kind::Step` held as stairs (`[x0,y0],[x1,y0],[x1,y1],…`); `svg()` uses it.
  - `report::MARKER_COLOUR: [u8; 3]` (`pub`, was a `&str`; the SVG prints `hex(MARKER_COLOUR)`, output unchanged).
  - `theme::rgb(c: [u8; 3]) -> Color32` (`pub const fn`).
  - `registration::convergence(log: &[IterationRow]) -> Chart` — the Convergence chart with its level-start markers; `charts()` uses it.
  - `Session.log: Vec<IterationRow>` (pub): rows of the running job; cleared by `run`, extended by each polled `Iteration`, cleared on `Finished`, kept on `Cancelled` and `Failed`.
  - `charts_window::plot_chart(ui: &mut egui::Ui, id: &str, chart: &Chart, height: f32, interactive: bool)` — `egui_plot::Plot` with the chart's axis labels, a `Legend`, `default_x_bounds`/`default_y_bounds` from `axes()` (plus `.reset()` and no zoom, drag or scroll when not interactive). Series `i` in `theme::rgb(SERIES_COLOURS[i % 3])`: Line and Step as `Line` of `path()` (width 1.5), Dashed with `LineStyle::Dashed { length: 6.0 }`, Points and any one-point series as `Points` (radius 3); markers as `VLine`s named by the marker label in `MARKER_COLOUR`, `LineStyle::Dashed { length: 2.0 }`; the band as a `Polygon` across the x range filled with series 1 at alpha 0.15.
  - `CirrusApp.charts: Option<String>` — the open window's selected tab title; `CirrusApp::charts_window(&mut self, ctx: &egui::Context)` — `filter_dialog`'s window style (`dialog_frame`, no title bar), inner width 560, tabs, the selected chart (first when the title is gone) at height 300, `Close`; sets `charts = None` when the session ends.
- [ ] **Step 1: Write failing tests**
  - report.rs `step_path_holds_each_y`: Step points `[[0,1],[1,2],[2,0]]` → path `[[0,1],[1,1],[1,2],[2,2],[2,0]]`; Line points come back unchanged.
  - report.rs `one_point_line_series_draws_a_dot`: now two `<circle` with `r="3"` (the point and its legend swatch), no `<polyline`.
  - registration.rs `convergence_is_the_first_report_chart`: for `registration_record(true)`, `charts(..)[0] == convergence(&refinement.log)`.
  - register_tool.rs `session_poll_throttles_the_preview_and_lands_in_review`: while running, `log.len()` equals the `Iteration` events polled so far; after `Finished`, `log` is empty.
  - register_panel.rs `charts_window_follows_the_session`: `pairs_harness(&TRIANGLE)`, go Review, click `Charts…` → `Registration charts` shown with tab `Pairs` only; `finished` with `registration_record(true).refinement` → tabs `Convergence`, `Overlap`, `Residuals`, `Pairs`; toggle `keep_vertical` → only `Pairs`; `Close` → `charts.is_none()`; reopen, `register = None` → closed next frame.
  - register_panel.rs `refine_step_plots_the_log`: Refine step with `log` = the record's refinement log → CheckBox legend entries `RMSE` and `Threshold` shown; with an empty log, neither.
  - `#[ignore] snapshot_register_charts` (Convergence tab) and `snapshot_register_refine_log`.
- [ ] **Step 2: Run** `cargo test -p cirrus-app -- report registration register` — Expected: compile FAIL (no `path`, no `convergence`).
- [ ] **Step 3: Implement** per Interfaces. `cargo add -p cirrus-app egui_plot@0.34.1`. Review gets `Charts…` (opens with the first tab); the Refine step draws `plot_chart(ui, "refine_convergence", &convergence(&session.log), 120.0, false)` below the progress line while `log` is non-empty. Create the snapshots and look at them.
- [ ] **Step 4: Run** the gate — Expected: PASS.
- [ ] **Step 5: Commit** `feat: chart registrations in the app` with the PROGRESS row.

### Task 3: Export a report before Apply

**Files:**
- Modify: `crates/cirrus-app/src/register_tool.rs`, `registration.rs` (`DRAFT`), `app/export_dialog.rs`, `app/register_panel.rs`

**Interfaces:**
- Consumes: `Session::{setup, which, refined}`, `moved`, `RecordCloud::of`, `registration::report`.
- Produces:
  - `Session::record(&self, scene: &Scene) -> Result<RegistrationRecord, String>` — what Apply would store: `id` 0, `result = TransformDto::from(&moved(base, offset, delta))`, the rest as `apply` builds it today.
  - `Session::apply` calls `record`, sets `Transform::from(&record.result)` on the moving cloud, overwrites `result` with the transform read back (plan 03 rule), and adds the record.
  - `registration::DRAFT: u64 = 0`. `save_registration_report(DRAFT, folder)` writes `report(&session.record(scene)?)`, with the copy above when there is no session or `record` fails.
- [ ] **Step 1: Write failing tests**
  - register_tool.rs `record_is_what_apply_stores`: `picked(&scene, &TRIANGLE)`; `draft = record(&scene)` → `id == 0`; after `apply`, the stored record has the draft's `picks`, `setup`, `applied` and `refinement`, and `Transform::from(&draft.result)` equals cloud 2's transform within 1e-12 per component; with a stale refinement (`finished` with `registration_record(true).refinement`, then toggle `keep_vertical`) → `record(..).refinement.is_none()` and `applied == Pairs`.
  - register_panel.rs `draft_report_needs_a_session`: `pairs_harness(&TRIANGLE)` in Review, `save_registration_report(DRAFT, dir)` → `report.md` contains `not applied yet` and `cloud 2`; with `register = None` → `transient_error == Some("Report not saved: the registration session has ended.")` and a second empty folder stays empty.
- [ ] **Step 2: Run** `cargo test -p cirrus-app -- record_is_what draft_report` — Expected: compile FAIL.
- [ ] **Step 3: Implement** per Interfaces. Review's `Export report…` calls `start_picker(ctx, DialogKind::RegistrationReport { id: DRAFT })`.
- [ ] **Step 4: Run** the gate — Expected: PASS.
- [ ] **Step 5: Commit** `feat: export a registration report before Apply` with the PROGRESS row.

### Task 4: Scalar colour mode in the renderer

**Files:**
- Modify: `crates/cirrus-core/src/reader/node_data.rs`; `crates/cirrus-render/src/types.rs`, `lib.rs`, `streaming.rs`, `engine.rs`, `gpu.rs`, `points.wgsl`, `budget.rs`, `tests/gpu.rs`; the exhaustive `ColorMode` matches in `crates/cirrus-app/src/scene.rs` (`color_supported` → false), `commands.rs` (label `Residual`), `scene_file.rs` (→ `ColorDto::Rgb`, unreachable in practice)

**Interfaces:**
- Produces:
  - `NodeData.scalar: Option<Vec<f32>>` — one display value per record from the scalar overlay, NaN where a point has none; `decode` sets `None`; never read from or written to files.
  - `ColorMode::Scalar { limit: f32 }` — the ramp clamped at ±`limit`; mode 5 in `flags[0]`, `limit` in `intensity_range[2]`.
  - `cirrus_render::SCALAR_RAMP: [[u8; 3]; 5]` = `[0x2C,0x7B,0xB6]`, `[0xAB,0xD9,0xE9]`, `[0xFF,0xFF,0xBF]`, `[0xFD,0xAE,0x61]`, `[0xD7,0x19,0x1C]`; `cirrus_render::SCALAR_NONE: [u8; 3]` = `[0x8A,0x93,0x9E]`.
  - `pub type ScalarOverlay = Arc<dyn Fn(&str, &NodeData) -> Option<Vec<f32>> + Send + Sync>;` in `streaming.rs` (exported), its own per-cloud map next to the class overlays; the read worker sets `data.scalar` after the class overlay. `ViewerEngine::set_scalar_overlay(&mut self, cloud: CloudKey, overlay: Option<ScalarOverlay>)` (`detach` clears it, as for classes). Callers reload with `reload_nodes(cloud, &loaded_nodes(cloud))`.
  - `GpuPoint.scalar: f32` (40 bytes), vertex attribute `@location(4)` `Float32`; `pack_node_range` writes `scalar[index]`, else NaN.
  - WGSL: six module constants written `vec3<f32>(44.0, 123.0, 182.0) / 255.0` and so on (the five stops and `SCALAR_NONE`), blended by segment with `mix` (no dynamic indexing of a const array, which naga's SPIR-V output handles poorly). Mode 5: when the exponent bits of `scalar` are not all ones (`(bitcast<u32>(scalar) & 0x7f800000u) != 0x7f800000u`), `t = clamp(scalar / limit, -1.0, 1.0)` maps piecewise-linearly over the five stops (sRGB, as `elevation_gradient`); else `SCALAR_NONE`. `limit <= 0` gives `SCALAR_NONE`.
  - `budget.rs` per-point estimate adds 4 bytes for `scalar`, like `class_override`.
- [ ] **Step 1: Write failing tests**
  - gpu.rs `pack_node_range_copies_scalar`: data with `scalar = Some([0.5, NaN, -2.0])` → each packed point's `scalar` equals `scalar[record_index]` (NaN-aware); with `None` → all NaN.
  - gpu.rs `scalar_mode_sets_flag_five_and_limit`: `Uniforms::new` with `Scalar { limit: 0.018 }` → `flags[0] == 5`, `intensity_range[2] == 0.018`.
  - gpu.rs `scalar_ramp_matches_the_shader`: `include_str!("points.wgsl")` contains `vec3<f32>({r}.0, {g}.0, {b}.0)` for each of `SCALAR_RAMP` and `SCALAR_NONE`.
  - tests/gpu.rs `gpu_record_has_exact_budgeted_size`: 40.
  - tests/gpu.rs `#[ignore] scalar_overlay_colours_points` (after `class_palette_colours_and_hides_points`'s overlay section): one node in `Scalar { limit: 0.01 }`; overlay returning `0.01` for every point, reload → pixels ≈ `SCALAR_RAMP[4]`; `-0.02` → `SCALAR_RAMP[0]`; `0.0` → `SCALAR_RAMP[2]`; NaN → `SCALAR_NONE`; overlay `None`, reload → `SCALAR_NONE`; the `0.01` overlay in `Rgb` mode → the node's RGB. Compare as `read_colors` does (sRGB, tolerance 2).
- [ ] **Step 2: Run** `cargo test -p cirrus-render` — Expected: compile FAIL (no `Scalar`).
- [ ] **Step 3: Implement** per Interfaces. Fix every test that assumed 36 bytes.
- [ ] **Step 4: Run** the gate and `cargo test -p cirrus-render -- --ignored` — Expected: PASS.
- [ ] **Step 5: Commit** `feat: draw a per-point scalar with a diverging ramp` with the PROGRESS row.

### Task 5: Residual colour map in Review

**Files:**
- Modify: `crates/cirrus-app/src/register_tool.rs`, `app.rs` (field, sync call, legend call), `app/register_panel.rs`, `theme.rs`

**Interfaces:**
- Consumes: `ScalarOverlay`, `set_scalar_overlay`, `reload_nodes`, `loaded_nodes`, `ColorMode::Scalar`, `SCALAR_RAMP`, `SCALAR_NONE` (Task 4); `ResidualField::residuals(&self, local: &[[f32; 3]], local_to_world: &[[f64; 4]; 4]) -> Vec<f32>`; `export::local_to_world`; `moved`.
- Produces:
  - `RefineEvent::Finished(Box<Refinement>, Arc<ResidualField>)`; the job sends `refine`'s field.
  - `Session.residual_map: bool` (pub, default true); private `residuals: Option<Arc<ResidualField>>`, cleared by `finished` and `set_clouds`, set by `poll` right after `finished`.
  - `pub struct ResidualMap { pub cloud: CloudKey, pub shown: Similarity, pub limit: f64, pub local_to_world: [[f64; 4]; 4], pub field: Arc<ResidualField> }`.
  - `Session::can_colour_by_residual(&self, scene: &Scene) -> bool` — step Review, not running, `refined(scene)` some, `residuals` some, the moving cloud open. `Session::residual_map_view(&self, scene: &Scene) -> Option<ResidualMap>` — when that holds and `residual_map`: `shown = self.shown(scene)`, `limit = d_final`, `local_to_world` of `moved(base, offset, shown)`.
  - `display` colours the moving view `ColorMode::Scalar { limit: limit as f32 }` while `residual_map_view` is some (over the Tint).
  - `theme::RESIDUAL_RAMP: [Color32; 5]` and `theme::NO_MATCH: Color32` from `SCALAR_RAMP` and `SCALAR_NONE` (no second copy of the values); `theme::ramp_colour(t: f32) -> Color32` for `t` in −1..=1, piecewise-linear over the stops.
  - `CirrusApp.residual_shown: Option<(CloudKey, Similarity)>`; `CirrusApp::sync_residual_map(&mut self)` — wanted = `residual_map_view` while the tool is Register, else none; when `(cloud, shown)` differs from `residual_shown`: clear the old cloud's overlay and reload its loaded nodes, install the new overlay (`Some(field.residuals(&data.positions, &local_to_world))`) and reload, store the pair. Engine calls are skipped without an engine (headless tests). Called in `update` right before the cloud views are built.
  - `CirrusApp::residual_legend(&self, ctx: &egui::Context, viewport: egui::Rect)` — while `residual_shown` is some: an `Area` pivoted `LEFT_BOTTOM` at `viewport.left_bottom() + (VIEWPORT_INSET, −VIEWPORT_INSET)`, `view_bar_frame` with `view_bar_style` (light text, as the Show control), a 160 × 10 ramp of 32 `ramp_colour` slices, then the legend copy. Drawn next to `show_control`.
  - Review: checkbox `Colour by residual` bound to `residual_map`, shown while `can_colour_by_residual`.
- [ ] **Step 1: Write failing tests**
  - theme.rs `ramp_colour_hits_the_stops`: `ramp_colour(-1.0) == RESIDUAL_RAMP[0]`, `(0.0) == [2]`, `(1.0) == [4]`, `(2.0) == [4]`; `(0.25)` is the per-channel midpoint of `[2]` and `[3]` (±1).
  - register_tool.rs `residual_map_follows_the_shown_result` (lattice job run to Review): `residual_map_view` is some with the moving cloud's key, `shown == session.shown(scene).unwrap()` and `limit == refined.d_final`; `display` gives cloud 2 `Scalar { limit }`; `which = Pairs` → `shown == solve.transform`; `residual_map = false` → none and cloud 2 back to `TINT_MOVING`; on again, toggle `keep_vertical` (stale) → none; `go(Step::Refine)` → none.
  - register_panel.rs `colour_by_residual_installs_and_clears` (`refine_harness`, run to Review): `residual_shown == Some((key 2, shown))`, `Colour by residual` checked, `grey: no match` and a label starting `−` and containing ` mm … +` shown; set `which = Which::Pairs` → after a frame `residual_shown` holds `solve.transform`; untick → none and no legend; tick → some; Esc → none; `R` → some; `Apply to cloud 2` → none.
  - `#[ignore] snapshot_register_review` refreshed (Charts…, Export report… row).
- [ ] **Step 2: Run** `cargo test -p cirrus-app -- ramp_colour residual` — Expected: compile FAIL.
- [ ] **Step 3: Implement** per Interfaces. Create the snapshot and look at it.
- [ ] **Step 4: Run** the gate and `cargo test --workspace -- --ignored` — Expected: PASS.
- [ ] **Step 5: Commit** `feat: colour the moving cloud by residual in Review` with the PROGRESS row.

### Task 6: Bounded real-app capture

**Files:**
- Modify: `crates/cirrus-app/src/app.rs` (`poll_screenshot`, the `screenshot` field, `launch`), `main.rs`, `diagnostics.rs` (`--open`), `AGENTS.md` (the real-app check line)

**Interfaces:**
- Produces: `pub(crate) enum Capture { Wait, Request, GiveUp }` and `pub(crate) fn capture_step(now: Instant, at: Instant, requested: Option<Instant>) -> Capture` in `app.rs` — `Wait` before `at`; `GiveUp` from `at + 60 s`; `Request` when never requested or the last request is 1 s old; else `Wait`. The `screenshot` field holds `(PathBuf, Instant, Option<Instant>)`. `LaunchOptions.open: Vec<PathBuf>` (`--open` repeatable; each path is submitted as today; the acceptance report follows the first).
- [ ] **Step 1: Write failing tests**
  - app.rs `capture_retries_then_gives_up`: with `t0 = Instant::now() + 10 s` and `at = t0`: `t0 − 1 s` → `Wait`; `t0`, `None` → `Request`; `t0 + 0.5 s`, `Some(t0)` → `Wait`; `t0 + 1 s`, `Some(t0)` → `Request`; `t0 + 60 s`, `Some(t0 + 59.5 s)` → `GiveUp`.
  - diagnostics.rs `open_is_repeatable`: `LaunchOptions::try_parse_from(["cirrus", "--open", "a", "--open", "b"])` → `open == ["a", "b"]`.
- [ ] **Step 2: Run** `cargo test -p cirrus-app -- capture_retries open_is_repeatable` — Expected: compile FAIL.
- [ ] **Step 3: Implement** per Interfaces. `GiveUp` prints the give-up copy with the path and exits 2. `report_startup_error` skips the dialog when `--screenshot` was given. Run the gate.
- [ ] **Step 4: Make two small clouds** (from the worktree root; `.shots/` is ignored):

  ```bash
  mkdir -p .shots/screen
  awk 'BEGIN{n=0;for(i=0;i<=200;i++)for(j=0;j<=200;j++)p[n++]=i*0.05" "j*0.05" 0";for(i=0;i<=200;i++)for(k=0;k<=60;k++){p[n++]=i*0.05" 0 "k*0.05;p[n++]="0 "i*0.05" "k*0.05};print "ply\nformat ascii 1.0\nelement vertex "n"\nproperty double x\nproperty double y\nproperty double z\nend_header";for(m=0;m<n;m++)print p[m]}' > .shots/screen/target.ply
  awk 'NR<=7{print;next}{a=0.05236;printf "%.4f %.4f %.4f\n",cos(a)*$1-sin(a)*$2+0.5,sin(a)*$1+cos(a)*$2+0.3,$3+0.1}' .shots/screen/target.ply > .shots/screen/moving.ply
  for c in target moving; do cargo run --release -p cirrus-core --bin cirrus-convert -- .shots/screen/$c.ply -o .shots/screen/$c.octree --force; done
  ```
- [ ] **Step 5: Diagnose, at most three runs.** `cargo build --release -p cirrus-app` first, so the time limit covers only the run. Run `RUST_LOG=warn,egui_wgpu=info timeout 120 target/release/cirrus-app --open .shots/screen/target.octree --open .shots/screen/moving.octree --tool register --screenshot .shots/register_real.png --screenshot-after 10` and keep stderr. Read it: repeated `Dropped frame with error: … Timeout` means surface acquire times out (remote desktop or occluded window); no frame at all means startup failed; `Screen can't be captured` means an unsupported surface format. For a timeout, retry once with `WGPU_DX12_USE_FRAME_LATENCY_WAITABLE_OBJECT=none` and once with `WGPU_BACKEND=vulkan`. If a variant captures, put it in AGENTS.md's real-app check line. Record the cause and the exit code of each run in PROGRESS.md rulings either way; do not change renderer or eframe setup code here.
- [ ] **Step 6: Capture, if a run worked.** Look at `.shots/register_real.png` (Clouds step: both clouds tinted, the Show control, the step bar, the panel) and add what differs from design-system section 15 and the snapshots to the Task 7 divergence list. If no run worked, add "Check the Register tool in the real app" to PROGRESS.md's owner list.
- [ ] **Step 7: Commit** `fix: end screenshot runs that never get a frame` with the PROGRESS row.

### Task 7: Design-system pass and release prep

**Files:**
- Modify: `docs/design/design-system.md` (sections 2, 5, 9, 13, 15), `docs/design/divergences.md`, `README.md` (Status), `docs/desktop-viewer.md`, `Cargo.toml` (`version = "0.2.0"`), `Cargo.lock`, `docs/plans/done/round-05/PROGRESS.md`

- [ ] **Step 1: Design system.**
  - Section 2, data colour table: rows `Residual ramp, −limit` … `+limit` (the five stops, "Moving cloud with Colour by residual; interpolated, clamped at ±d_final") and `Residual, no match | #8A939E`.
  - Section 5: `reg` row → `egui_phosphor::regular::INTERSECT`, note "Two overlapping shapes: two clouds brought together."
  - Section 9: overlay rows `Registration pair markers | pair data colours by (n − 1) mod 3; selected pair SKY` and `Awaited pair slot | dashed ring in the pair colour with "Click the match for pair n"`; the Register tool row: options bar = icon and name, step bar, hint; on canvas = pair markers, Show control, lasso in Region, residual legend in Review.
  - Section 13: a Rules bullet "In the Register tool, `Tab` cycles the Show control (Both, Target, Moving); it is a tool key, not a command, so the sheet does not list it." (A table row would fail `keyboard_map_is_bound_or_logged`, which looks keys up in `commands.rs`.)
  - Section 15: replace "out of scope" with the rules as built: tool (rail position, `R`, glyph, disabled reason), step bar and its three states, revisiting steps, the panel replacing the Inspector at 280 with one caps header per step, pair markers, the Show control and per-mode cameras, tints and hidden clouds, Refine (Advanced, progress line, live plot), Review (label line with two value columns, hover definitions, `INK_3` rejected column, `WARNING` sentences, Show radio, Colour by residual, the two button rows), the charts window, the residual ramp and legend, the Inspector Registration section. Values from the plan 04 and plan 05 copy.
- [ ] **Step 2: Divergences** (next IDs from D-105, Plan cell `05`, board "Registration (design-system section 15)"), each with a ruling line under a new "Round 05 plan 05 rulings" heading ("Controller, {date}; owner review pending"):
  - Split viewport → one viewport with the Show control (`defer`, spec 7.3).
  - Four steps "Choose clouds, Pick point pairs, Refine (ICP), Apply" → five with Region optional and Review (`revise design`).
  - "Align (3 pairs)" → "Apply to <cloud>", panel title per step (`revise design`).
  - The Register panel takes the Inspector's place (`revise design`).
  - Pair rows show number and errors; coordinates are in the hover (`revise design`).
  - No panel "Use as reference" button; the Reference combo and the cloud row menu set it (`revise design`).
  - Del is the only way to remove a pair (`revise design`).
  - Review: each label on its own line with the two values below; Show radio and Colour by residual on their own lines and hidden without a current refinement; Charts… and Export report… on a row above Discard and Apply (`revise design`).
  - Guard, stale and warning sentences in `WARNING` (`revise design`).
  - Residual legend at the bottom left with no scale bar under it (`defer`, with D-059).
  - Anything Task 6's capture showed. If board 07 is readable (artifact link at the top of design-system.md), compare the `register_*` snapshots with it and add a row per further visible difference; else add "Compare the Register snapshots with board 07" to the owner list.
  - Also: D-028 and D-036 → `fix app`, commit `f6c2edc` (R and the rail button exist); D-063 "App does" names Move, Rotate, Scale and Pivot.
- [ ] **Step 3: Release prep.** `version = "0.2.0"` and `cargo build` to refresh `Cargo.lock`; README Status: one paragraph on rounds 03 to 05 (classes and edits, LAS export and reports, registration) and the v0.2.0 release; `docs/desktop-viewer.md`: a "Registration" section (the five steps, Show and Tab, Refine, Review with the guard, Charts…, Export report…, Colour by residual, Apply and Ctrl Z, the Inspector Registration section). Fix any test that embeds the version.
- [ ] **Step 4: Run** the gate — Expected: PASS (`tokens_match_design_system` and `keyboard_map_is_bound_or_logged` included).
- [ ] **Step 5: Commit** `docs: registration design pass and v0.2.0 prep` with the PROGRESS row; then the final docs commit fills the SHAs and records rulings and the owner list.
