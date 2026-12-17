# Plan 04 — Register tool Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** A Register tool that takes a user from two open clouds to an applied, recorded registration: choose the clouds, pick point pairs (instant pair solve with per-pair errors), optionally draw a region, refine in the background with progress and cancel, review both results against the never-worse guard, and apply as one undo step.

**Architecture:** `crates/cirrus-app/src/register_tool.rs` holds the session model with no egui: picks as point references, the pair solve computed on demand, the region read from the target's pending selection, the refinement kept with the `Setup` it ran on (stale when the inputs change), the background `RefineJob` around `cirrus_core::register::refine`, and `apply`. `crates/cirrus-app/src/app/register_panel.rs` draws it: the panel that replaces the Inspector, the step bar, the Show control, and the glue into the frame loop (picks, display overrides, Esc, Del, job row). The preview never touches the scene: the moving cloud's transform, the tints and the hidden clouds are overrides of the `CloudView`s sent to the renderer while the tool is active.

**Tech Stack:** Rust; egui/eframe 0.33.3, `egui_kittest` (unit UI tests and ignored snapshots), glam f64, `cirrus_core::register` (plan 02), `RegistrationRecord` (plan 03). No new dependency in this plan.

**Spec:** [registration-design.md](../../../specs/done/round-05/registration-design.md) §7.1–7.2 (tool and steps), §7.3 (overlay), §8.2 (pair solve), §8.8 (guard), §9.2 (`reference`), §9.3 (record), §11.1 (UI targets), §12 "UI", §14 and the builder-check answers. Engine: `crates/cirrus-core/src/register/`. Record and report: `crates/cirrus-app/src/registration.rs`. Repo rules: [AGENTS.md](../../../../AGENTS.md).

## Decisions for the owner

Calls made while writing; each is the smallest reading of the spec that still delivers the workflow.

- **Split.** This plan is the core workflow end to end. The charts window and the Refine step's live convergence plot, Review's "Charts…", "Export report…" and "Colour by residual", the residual colour map, the design-system docs pass and the acceptance-laptop measurements are plan 05, listed in PROGRESS.md and not written yet.
- **`egui_plot`.** `egui_plot = "0.34.1"` is the release paired with egui 0.33 (its manifest requires `egui ^0.33.0`; 0.35 moved to egui 0.34). Plan 05 adds it with the charts; this plan adds no dependency.
- **Display-only preview.** Spec 7.2.2 says Preview goes "through the scene's transform preview". That path would save the previewed transform with the scene, merge with Inspector edits, and be committed by Ctrl Z or a tool switch. Instead, while the tool is active the moving cloud is drawn at `moved(base, delta)` and the scene keeps the base transform until Apply. The user sees the same thing. Known gap: measurement markers on the moving cloud stay at the base transform while a preview shows.
- **Overrides only while active.** Hidden clouds, the Show mode, the tints and the preview apply only while the tool is active. Leaving the tool keeps the session; `R` restores the view.
- **The target is the selected cloud.** Starting a session or changing "To" selects the target, so the existing lasso, the Plane and Clip box tools, and the pending selection all act on it unchanged. As today, selecting another cloud in the scene panel clears the pending selection.
- **One pair of options.** "Keep vertical axis" and "Estimate scale" are a single setting shared by the pair solve and Refine (`Params` fields; `PairOptions` is derived from them). They appear in both steps.
- **Pick precision.** σ = the hit node's level spacing (`metadata.level_spacing(name length − 1)`) × cloud scale / 2 (builder-check 4). The renderer's drawn spacing, which grows for partly drawn nodes, is not used. σ is therefore a lower bound, which can only make the guard stricter.
- **No stored solve.** The pair solve takes microseconds and is recomputed whenever it is needed, so it never goes stale. A refinement is kept with the `Setup` it ran on and counts only while that `Setup` equals the current one. Otherwise it is "out of date": it gets no tick, Review offers only the pair result, and a note says so.
- **Pair rows.** At 280 px a row holds the number, the error and the error after refine. The six coordinates go to the row's hover text. `Del` removes the selected pair; there is no row button.
- **Reference.** The Reference combo sets the scene reference directly. "Use as reference" lives in the cloud row's context menu only, not as a panel button.
- **"To" order.** The reference comes first, then clouds with a current record (CHECK glyph), then the rest.
- **Apply applies what is shown.** Apply uses the Review "Show" choice; a rejected refine locks the choice to the pair result. After Apply or Discard a fresh session starts at Clouds with the next unaligned cloud, and the tool stays active.
- **Copy.** The Clouds note says "replaces it on Apply" (the button's name), not "on Accept". The guard sentence is the spec's when the score got worse. When the pair-precision rule rejects instead, the sentence names the pair RMSE.
- **Review scale** is the absolute scale the cloud gets (base × similarity), with σ scaled the same way, as in the Inspector headline.
- **Residual field** returned by `refine` is dropped in this plan; plan 05 keeps it for the map.
- **`RefineJob`** copies `ExportJob`'s 40-line poll and drop pattern instead of refactoring the export into a generic job (surgical-changes rule).
- **Threads.** The job runs on a plain thread using the global rayon pool, as the filter jobs do. Its thread count is not limited until the acceptance laptop measures orbit p95 (plan 05).
- **Activity progress.** Reading fills 0–30 %, the levels fill 30–100 %.
- **Session end.** The session ends when the scene is replaced or a pair cloud closes; a status line says why.
- **Plan 03 leftovers.** A one-point Line, Dashed or Step series draws as a dot (r 3) in the SVG; plan 05 uses the same rule in `egui_plot`. A target that is unresolved (missing on disk or still opening) gets no "removed" note. A report request whose record was replaced says so. The `load` hierarchy-walk time on 2B points is read from the report timings in the plan 05 acceptance run.
- **Tints** (data colours, recorded in the design-system data colour table in Task 4): target `#D4D4D8`, moving `#A78BFA`. Pair-disc numbers are white. Plan 05's ramp must avoid both tints and the pair colours.
- **Divergences for plan 05** to log against board 07 and the spec (design-system section 15 is still "out of scope", so this plan writes no rows): five steps; the panel replaces the Inspector; "Apply to <cloud>"; pair rows without coordinates; no panel "Use as reference" button; no Charts, Export report or Colour by residual in Review and no convergence plot in Refine until plan 05; Del as the only way to remove a pair.

## Global Constraints

- New files: `crates/cirrus-app/src/register_tool.rs` (`pub mod register_tool;` in `lib.rs`), `crates/cirrus-app/src/app/register_panel.rs` (`mod register_panel;` in `app.rs`), snapshots `crates/cirrus-app/tests/snapshots/register_*.png`.
- egui/eframe 0.33.3 and wgpu 27 pins stay; no new dependency.
- The session is never saved. Only `Scene.reference` and the records go into the scene file (version stays 4).
- Hints in the options bar are at most 70 characters and never start with the tool label (`tool_hints_are_short_and_unprefixed`).
- `{mm}` = `registration::mm` (metres × 1000, one decimal; make it `pub(crate)`). Percent `{:.0} %`.
- Copy (exact; `{target}` and `{moving}` are cloud names):
  - Tool `Register`, key `R`, glyph `egui_phosphor::regular::INTERSECT`, Tools menu after Inspect. Disabled reason `Register needs two clouds`. Hint with no session `Open two clouds first`.
  - Step bar `Clouds · Pairs · Region (optional) · Refine · Review`.
  - Hints: Clouds `Choose the cloud to align and the cloud to align it to`; Pairs `Click a target point, then the same feature on the moving cloud`, while a match is awaited `Click the match for pair {n} · Esc cancels`; Region `Left drag draws a lasso on the target · Shift adds · Alt subtracts`; Refine `Run refines the pair result on the shared part`, while running `Refining · Cancel stops it`; Review `Apply moves the cloud as one undo step`.
  - Clouds: caps `CLOUDS`; labels `Reference`, `Align`, `To`; reference entries `{name} (reference)`; aligned entries `{CHECK} {name}`; `{moving} is already registered to {record target} ({utc_date}). A new run replaces it on Apply.`; `{target} is not aligned yet. {moving} will follow it, not the reference.`; button `Next: pick pairs`.
  - Pairs: caps `POINT PAIRS`, right `3 needed, 4+ better`; row `{n}` · `{mm} mm` · `{mm} mm` or `—`; missing slot `pick…`; flag `Check this pair` in `ERROR`; hover `Target {x:.2} {y:.2} {z:.2} · Moving {x:.2} {y:.2} {z:.2}`; `Keep vertical axis (no tilt)` + `Pairs imply tilt {t:.2}°`; `Estimate scale` + `Pairs imply scale {s:.4} ({ppm_text})`; footer `Pair RMSE {mm} mm · pick precision ±{mm} mm` (precision = RMS of √(σm² + σt²)), or the engine's refusal text in `WARNING` once 3 pairs are complete; buttons `Preview` (toggle), `Next`. Status after a pick `Picked ±{mm} mm at this zoom · zoom in to refine`; miss `No displayed point there.`; other cloud `Pick on {target} or {moving}.`.
  - Region: caps `REGION`, right `optional · whole clouds if empty`; `Use the pending selection on {target} ({n} shape|shapes)`, else the line `No pending selection on {target}`; `Use the clip box of {target}`, disabled with hover `{target} has no clip box`; the selection count line (`selection_count()`); buttons `Skip`, `Next`.
  - Refine: caps `REFINE`; `Estimate scale` + `bound ±` field (%); `Keep vertical axis`; collapsing `Advanced`: `Max start distance (m)`, `Levels`, `Iterations / level`, `Sample (points per cloud)`, `Anchor weight (%)` with the `Params::validate` ranges; buttons `Skip refine`, `Run`, while running `Cancel`. Progress lines `Reading points · {p:.0} %` and `Level {l} of {L} · iteration {i} · threshold {mm} mm · RMSE {mm} mm · overlap {o:.0} %` (1-based). Job row name `Register {moving} to {target}`, messages `Reading points` / `Level {l} of {L} · iteration {i}`, after cancel request `Cancelling refine`. Status `Refine cancelled.` / `Refine failed: {reason}`. Stale note `Refine is out of date: the pairs, region or options changed since it ran.`
  - Review: caps `RESULT`, column heads `Pairs`, `Refined`; rows `Score (truncated RMS, {d_eval mm} mm cut)`, `RMSE (point-to-plane, {d_final mm} mm threshold)`, `Overlap (moving points within {d_final mm} mm)`, `Pair RMSE`, `Scale` (`{s:.4}`, refined `{s:.4} ± {σ:.4}` when σ exists). Hover definitions: Score `Root mean square of the point-to-plane residuals of the moving samples, each capped at the cut; a sample with no planar target within the cut counts as the cut.`; RMSE `Root mean square of the accepted point-to-plane residuals within the threshold.`; Overlap `Share of the moving samples with an accepted correspondence within the threshold.`; Pair RMSE `Root mean square distance between the picked pairs after the transform.`; Scale `Scale the moving cloud gets; ± is 1σ from a spatial block bootstrap ({draws} draws).` Rejected: `Refine made the fit worse (score {mm} mm to {mm} mm). Keeping the pair result.` or `Refine moved the pairs more than their pick precision (pair RMSE {mm} mm to {mm} mm, allowed {mm} mm). Keeping the pair result.` (allowed = `max(quality_pairs.pair_rmse, pair_slack)`); warnings `! {text}` in `WARNING`; radio `Show` `Pairs result` / `Refined result`; buttons `Discard`, `Apply to {moving}`; status `Applied to {moving}. Ctrl Z undoes it.`
  - Show control: `Both`, `Target`, `Moving` (hover `Tab cycles`), checkbox `Tint`. Session end `Registration ended: {name} was closed.`
  - Enter, Assign to and New class from selection while registering: `The selection is the registration region`; Del with no pair selected: `Select a pair first`.
- Gate per AGENTS.md: `cargo fmt --all --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace`. Snapshots: `UPDATE_SNAPSHOTS=1 cargo test -p cirrus-app register_panel -- --ignored`, then look at each PNG before committing it. Each task commit sets its PROGRESS row to `done`; the SHAs go in a final docs commit, as in plans 01 to 03.

## Review Focus

- A pick on a cloud that is neither the target nor the moving cloud must be refused with a reason and fill no slot — `picks_fill_slots_in_either_order` (Task 2).
- A refinement whose inputs changed after it ran (pairs, region, options, or an undone transform) must never be applied as current — `results_go_stale_when_inputs_change` (Task 2), `stale_refine_applies_the_pair_result` (Task 6).
- Saving the scene while a preview shows must save the base transform — `preview_moves_only_the_drawn_cloud` (Task 5).
- Del and Enter while registering must never delete or classify the region — `del_and_enter_leave_the_region_alone` (Task 4).
- Closing a pair cloud or replacing the scene mid-refine must stop the job and clear its Activity row — `closing_a_pair_cloud_ends_session_and_job` (Task 6).

---

### Task 1: Reference cloud and plan 03 leftovers

**Files:**
- Modify: `crates/cirrus-app/src/scene.rs`, `scene_file.rs`, `registration.rs`, `report.rs`, `app/panels.rs` (row menu, notes call), `app/export_dialog.rs`; `Scene { .. }` literals in `app.rs`, `view_cube.rs`, `tests/scene_roundtrip.rs`; `SceneFileV1 { .. }` literals.

**Interfaces:**
- Produces: `Scene.reference: Option<u64>`; `Scene::reference_id(&self) -> Option<u64>` (the stored ID while a cloud with it is open, else the first open cloud's ID); `Scene::set_reference(&mut self, id: u64)` (marks dirty on change); `SceneFileV1.reference: Option<u64>` with `#[serde(default)]`, written only when that ID is among the saved clouds (open or unresolved), refused by validation as `reference: no cloud with ID {id}`; `RegistrationRecord::notes(&self, scene: &Scene, unresolved: &[u64]) -> Vec<String>` (no "removed" note for an ID in `unresolved`; the Inspector passes the IDs of `unresolved_clouds`); `RowAction::Reference` with the menu item `Use as reference` (disabled on the reference).

- [ ] **Step 1: Write failing tests**
  - scene.rs `reference_defaults_to_the_first_open_cloud`: `two_cloud_scene()`: `reference_id() == Some(1)`; `set_reference(2)` → `Some(2)` and `is_dirty()`; `remove_cloud(key 2)` → `Some(1)`.
  - scene_file.rs `reference_round_trips_and_is_validated`: a version 3 JSON without `reference` opens with `None`; save with reference 2 and reopen → `Some(2)`; a file with `"reference": 9` is refused with an error containing `reference: no cloud with ID 9`.
  - registration.rs `notes_skip_unresolved_targets`: a record whose target ID is not open gives `["{target} was removed after this alignment"]` with `&[]` and `[]` with `&[target id]`.
  - dialogs.rs `report_of_a_replaced_record_says_so`: `save_registration_report(99, folder)` with no record 99 → `transient_error == Some("Report not saved: registration #99 no longer exists.")`.
  - report.rs `one_point_line_series_draws_a_dot`: a chart with a Line series `[(1, 5)]` → its SVG holds one `<circle` with `r="3"` in `#0072B2` and no `<polyline`.
- [ ] **Step 2: Run** `cargo test -p cirrus-app reference notes_skip report_of_a_replaced one_point` — Expected: compile FAIL (no `reference`, wrong `notes` arity).
- [ ] **Step 3: Implement** per Interfaces. In `report.rs` draw circles when `s.kind == Kind::Points || s.points.len() == 1`.
- [ ] **Step 4: Run** the gate — Expected: PASS.
- [ ] **Step 5: Commit** `feat: store the reference cloud and finish plan 03 leftovers` with the PROGRESS row.

### Task 2: The registration session

**Files:**
- Create: `crates/cirrus-app/src/register_tool.rs`
- Modify: `crates/cirrus-app/src/lib.rs`, `registration.rs` (`mm` → `pub(crate)`)

**Interfaces:**
- Consumes: `Scene::reference_id` (Task 1); `register::{solve_pairs, Pair, PairOptions, PairSolve, Params, Refinement, Region, Setup, Similarity, Which}`; `RegistrationRecord`, `RecordCloud::of`, `PickRef`, `TransformDto`.
- Produces (`crate::register_tool`):
  - `#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)] pub enum Step { Clouds, Pairs, Region, Refine, Review }` with `pub const ALL: [Step; 5]` and `pub fn label(self) -> &'static str`.
  - `pub struct Pick { pub at: PickRef, pub sigma: f64 }`; `#[derive(Default)] pub struct PairPicks { pub target: Option<Pick>, pub moving: Option<Pick> }`. Only the last pair may be incomplete.
  - `pub struct Session { pub moving: u64, pub target: u64, pub step: Step, pub furthest: Step, pub pairs: Vec<PairPicks>, pub selected: Option<usize>, pub params: Params, pub use_selection: bool, pub use_clip: bool, pub preview: bool, pub refinement: Option<(Setup, Refinement)>, pub which: Which }` (persistent cloud IDs; defaults `Params::default()`, `use_selection` true, `which` Pairs).
  - `Session::new(scene: &Scene) -> Option<Session>` — `None` below two clouds; target = `reference_id()`; moving = the selected cloud if it is not the reference, else the first non-reference cloud without a current record, else the first non-reference cloud.
  - `set_clouds(&mut self, moving: u64, target: u64)` — on change, clears pairs, selection, preview and refinement.
  - `pick(&mut self, scene: &Scene, point: &cirrus_render::PointRef) -> Result<usize, String>` — returns the 1-based pair number. The cloud must be the target or the moving cloud; with a selected pair, the pick replaces that pair's slot for its cloud; else it fills or replaces the last incomplete pair's slot; else it starts a pair. σ from `pick_sigma`.
  - `cancel_pick(&mut self) -> bool` (drops an incomplete last pair); `remove_selected(&mut self) -> bool`; `awaiting(&self) -> Option<usize>` (number of an incomplete last pair).
  - `pairs(&self, scene: &Scene) -> Vec<Pair>` — complete pairs in world coordinates through the scene (base) transforms.
  - `solve(&self, scene: &Scene) -> Result<PairSolve, String>` — `solve_pairs` with `PairOptions { keep_vertical: params.keep_vertical, estimate_scale: params.estimate_scale }`, `Error::to_string` on refusal.
  - `region(&self, scene: &Scene) -> Result<Region, String>` — `ops` = the pending selection's ops when `use_selection` and the selection's cloud is the target (else empty); a `LayerKind::Filter` op refuses with `A region takes lasso and plane shapes only.`; `clip` = the target's clip `(min, max, keep_inside)` when `use_clip`.
  - `setup(&self, scene: &Scene) -> Result<Setup, String>` (region, pairs, solve, `params.clone()`).
  - `refined(&self, scene: &Scene) -> Option<&Refinement>` — only while the stored `Setup == setup(scene)`.
  - `finished(&mut self, setup: Setup, refinement: Refinement)` — stores both, `which = offered`, goes to Review.
  - `done(&self, step: Step, scene: &Scene) -> bool` (Clouds always; Pairs: solve Ok; Region: `furthest > Region`; Refine: `refined` is some; Review never); `can_enter(&self, step: Step, scene: &Scene) -> bool` (`step <= furthest` and, after Pairs, solve Ok); `go(&mut self, step: Step)` (sets `step`, raises `furthest`).
  - `which(&self, scene: &Scene) -> Which` — Refined only when `self.which` is Refined and `refined()` is current with `offered == Refined`.
  - `shown(&self, scene: &Scene) -> Option<Similarity>` — Review: refined result for Refined, else the solve; other steps: the solve when `preview`; else `None`.
  - `apply(&self, scene: &mut Scene) -> Result<u64, String>` — computes the transform with `moved` for `which(scene)` (the solve for Pairs), takes `RecordCloud::of` both clouds, calls `set_transform`, then builds the record with `result = TransformDto::from(&moving.view.transform)` **read back from the scene**, `picks` `[moving, target]` per complete pair, `setup`, `refinement = refined().cloned()`, `applied = which`, `created` = Unix seconds now, `software = env!("CARGO_PKG_VERSION")`, and returns `add_registration`'s ID.
  - `pub fn moved(transform: &Transform, offset: [f64; 3], delta: &Similarity) -> Transform` — same pivot; `rotation = q(delta) · R`, `scale = s_delta · s`, `translation = delta.apply(offset + pivot + t) − offset − pivot`.
  - `pub fn pick_sigma(cloud: &CloudState, node: &str) -> f64` — `level_spacing(node.len() − 1) · transform.scale / 2`.

- [ ] **Step 1: Write failing tests** (unit, `register_tool.rs`, scene from `two_cloud_scene()`; cloud 1 is the target, cloud 2 the moving cloud, point refs with node `r`, local = world − offset):
  - `new_needs_two_clouds_and_picks_defaults`: a one-cloud scene → `None`; two clouds → `target == 1`, `moving == 2`, `step == Clouds`.
  - `picks_fill_slots_in_either_order`: target then moving → `pairs[0]` complete, returns 1; moving then target → pair 2 complete; a pick on a third cloud (clone of cloud 2 with key and ID 3) → `Err("Pick on cloud 1 or cloud 2.")` and still 2 pairs; with `selected = Some(0)`, a target pick replaces `pairs[0].target`; `cancel_pick` after a lone target pick removes pair 3 and returns true, then false; σ of node `r0` on cloud 1 is `0.25`.
  - `three_pairs_solve_and_collinear_pairs_are_refused`: three pairs whose moving worlds are the targets plus `(0.5, 0, 0)` → `solve` Ok, `transform.translation ≈ (−0.5, 0, 0)` within 1e-9; three collinear targets → `Err("Pairs lie almost on one line. Add a pair off that line.")`.
  - `moved_composes_on_the_left`: transform (translation `(5, −2, 0.5)`, rotation XYZ `(0.4, −1.1, 2.0)` rad, pivot `(1, 2, 3)`, scale 1.3), offset `[1e6, 2e6, 50]`, delta (rotation 0.3 rad about `(1, 2, −1)`, translation `(3, −1, 7)`, scale 1.02): for three local points, `moved(..).local_to_world(l) == delta.apply(t.local_to_world(l))` within 1e-6, and the pivot is unchanged.
  - `region_takes_shapes_and_the_clip_box`: after `scene.select(key 1, plane op from plane_in_cloud, true)` → `region` holds that op; with `use_clip` and a clip on cloud 1 → `clip == Some((min, max, true))`; after adding `SelectOp::Add(LayerKind::Filter(FilterSpec::StatisticalOutlier { k: 8, n: 2.0 }))` → `Err("A region takes lasso and plane shapes only.")`.
  - `results_go_stale_when_inputs_change`: with 3 pairs, `finished(setup(scene), refinement)` (the `registration_record(true).refinement`) → `refined` is some, `done(Refine)`; toggling `params.keep_vertical` → `refined` is none and `which == Pairs`; toggling back → some; moving cloud 2's base transform by 1 mm → none.
  - `apply_is_one_undo_step_and_current`: with 3 pairs, `apply` → `history.undo_len() == 1`, one record whose `is_current(&cloud2.view.transform)`, `applied == Pairs`, and each moving pick maps onto its target within 1e-9; `scene.undo()` → base transform back and `notes(&scene, &[])` holds `Not current: the transform changed since`.
- [ ] **Step 2: Run** `cargo test -p cirrus-app register_tool::` — Expected: compile FAIL (no module).
- [ ] **Step 3: Implement** per Interfaces.
- [ ] **Step 4: Run** the gate — Expected: PASS.
- [ ] **Step 5: Commit** `feat: model the registration session` with the PROGRESS row.

### Task 3: Refine as a background job

**Files:**
- Modify: `crates/cirrus-app/src/register_tool.rs`, `edits.rs`, `scene.rs`, `test_support.rs`

**Interfaces:**
- Consumes: `Session::setup` and `finished` (Task 2); `register::{refine, CloudInput, Event, IterationRow}`; `export::local_to_world`.
- Produces:
  - `edits::eligible_mask(stack: &EditStack, cloud: u64, visible: &HashSet<ClassIndex>, clip: Option<([f64; 3], [f64; 3], bool)>, node: &str, data: &NodeData) -> Vec<bool>` — `select::eligible` per point over `stack.effective(cloud, node, &base_classes(data))`.
  - `Scene::visible_classes(&self) -> Vec<ClassIndex>`, extracted from `refresh_selection` (which then calls it).
  - `pub struct RefineInput { pub octree: Arc<Octree>, pub local_to_world: [[f64; 4]; 4], pub cloud: u64, pub visible: HashSet<ClassIndex>, pub clip: Option<([f64; 3], [f64; 3], bool)> }`.
  - `pub enum RefineEvent { Progress(Event), Finished(Box<Refinement>), Failed(String), Cancelled }`.
  - `pub struct RefineJob` with `start(moving: RefineInput, target: RefineInput, setup: Setup, stack: EditStack, wake: impl Fn() + Send + Sync + 'static) -> Result<RefineJob, String>`, `cancel(&self)`, `poll(&mut self) -> Vec<RefineEvent>` (a thread that died without a final event yields `Failed("Refine stopped unexpectedly")` once); dropping it cancels and joins (as `ExportJob`).
  - `Session` gains private `job: Option<RefineJob>`, `run_setup: Option<Setup>`, `live_at: Option<Instant>`, and `pub live: Option<Similarity>`, `pub last_row: Option<IterationRow>`, `pub read: Option<(u64, u64)>`:
    - `run(&mut self, scene: &Scene, octrees: &HashMap<CloudKey, Arc<Octree>>, wake: impl Fn() + Send + Sync + 'static) -> Result<(), String>` — builds both inputs (base `local_to_world`, `visible_classes`, own clip), `setup(scene)?`, `{name} is still loading` without an octree.
    - `running(&self) -> bool`; `cancel(&self)`.
    - `poll(&mut self, now: Instant) -> Option<String>` — `Read` sets `read`; `Iteration(row, sim)` sets `last_row` and sets `live = Some(sim)` when 250 ms have passed since the last update; `Finished` → `finished(run_setup, r)`; `Cancelled` → `Some("Refine cancelled.")`; `Failed(e)` → `Some("Refine failed: {e}")`; any end clears the job, `live`, `read` and `last_row`.
    - `progress(&self, scene: &Scene) -> Option<(f32, String)>` while running — the fraction (reading `0.3 · done/total`; iterations `0.3 + 0.7 · min(1, (level + (iteration + 1) / iterations) / levels)`) and the job row message.
    - `shown` while running: `live`, else the solve.
  - `test_support::corner_lattice() -> Vec<[f64; 3]>` and `test_support::lattice_offset() -> Similarity` (the lattice and the `off` of `build_record`, which now calls both) and `test_support::lattice_cloud(dir: &Path, id: u64, points: &[[f64; 3]]) -> (CloudState, Arc<Octree>)` — writes an ASCII PLY, `cirrus_core::convert` (`threads: Some(1)`, no spacing or budget), opens it, and builds the `CloudState` like `scene::tests::cloud` but with the octree's metadata, name `cloud {id}`, key `{ id, generation: 0 }` and `Transform::identity(default_pivot(&metadata))`.

- [ ] **Step 1: Write failing tests**
  - edits.rs `eligible_mask_drops_hidden_classes_and_clipped_points`: node data with positions `[0,0,0], [1,1,1], [5,5,5]` and classes `[2, 6, 2]`; visible `{2}`, clip `([−1; 3], [2; 3], true)` → `[true, false, false]`.
  - register_tool.rs `job_refines_two_lattices`: target `lattice_cloud(1, corner_lattice())`, moving `lattice_cloud(2, corner_lattice() through lattice_offset())`, setup `registration_record(false).setup` → polled within 60 s, at least one `Progress(Event::Read { .. })`, then exactly one final event, `Finished`.
  - `cancel_ends_the_job_within_500_ms`: same inputs, `cancel()` right after `start` → the final event is `Cancelled`, within 500 ms of `cancel()`.
  - `session_poll_throttles_the_preview_and_lands_in_review`: a session with the four lattice pairs, `run` on the lattices, then `poll(t0)` with one fixed `t0` until the job ends → `live` was set at most once while running (later estimates wait for 250 ms); at the end `step == Review`, `refined(scene)` is some, `running()` is false, `live` is none.
- [ ] **Step 2: Run** `cargo test -p cirrus-app eligible_mask register_tool::` — Expected: compile FAIL (no `RefineJob`).
- [ ] **Step 3: Implement** per Interfaces. The thread builds `CloudInput { octree: &input.octree, local_to_world, eligible: &|node, data| eligible_mask(..) }` for both clouds and calls `refine`; `Error::Cancelled` → `Cancelled`.
- [ ] **Step 4: Run** the gate — Expected: PASS.
- [ ] **Step 5: Commit** `feat: run refine as a background job` with the PROGRESS row.

### Task 4: The Register tool and its Clouds step

**Files:**
- Create: `crates/cirrus-app/src/app/register_panel.rs`
- Modify: `crates/cirrus-app/src/app.rs` (`Tool::Register`, field `register: Option<Session>`, `replace_scene`, `update`, `command_state`, `run_command`, `tool_hint`), `commands.rs` (label, `R`, icon, `KEYED`, Tools menu, palette tests), `app/panels.rs` (`TOOLS` gains Register last, disabled rail state, options-bar step bar, selection bar skipped while registering), `scene.rs` (`fit` → `pub`), `theme.rs` (`TINT_TARGET`, `TINT_MOVING`), `register_tool.rs`, `docs/design/design-system.md` (data colour rows `Registration tint, target | #D4D4D8 | Target cloud while registering, Tint on.` and `Registration tint, moving | #A78BFA | Moving cloud while registering, Tint on.`).

**Interfaces:**
- Consumes: `Session` (Tasks 2 and 3).
- Produces:
  - `register_tool::Show { Both, Target, Moving }` with `next(self)`. `Session` gains `pub show: Show` (Both), `pub tint: bool` (true), `cameras: [Option<Camera>; 3]`.
  - `Session::display(&self, scene: &Scene, views: &mut [CloudView])` — hides every cloud but the pair and the one hidden by `show`; with `tint`, `color = ColorMode::Uniform` of the tint (`c as f32 / 255.0`); the moving view's transform = `moved(base, offset, shown)` when `shown` is some.
  - `Session::set_show(&mut self, show: Show, camera: &mut Camera) -> bool` — stores `camera` under the old mode and restores the new mode's camera; returns true when the new mode has none yet (the caller fits).
  - `Session::shown_bounds(&self, scene: &Scene) -> Option<Aabb>` — union of the shown clouds' `transformed_bounds`; the moving box's 8 corners go through `shown`.
  - App (`register_panel.rs`): `register_panel(&mut self, ui)`, `step_bar(&mut self, ui)` (current: filled `ACCENT` disc with its number; done: `CHECK` in `OK`; else outlined number; clickable when `can_enter` and not running), `show_control(&mut self, ctx, viewport: egui::Rect)` (Area at top centre, `view_bar_frame`), `register_fit(&mut self)`, `register_escape(&mut self)` (`cancel_pick`, else `set_tool(Navigate)`), `poll_register(&mut self)` (Task 6 adds the job; here it ends the session with `Registration ended: {name} was closed.` when a pair cloud is gone).
  - Frame loop: `poll_register` runs after `poll_export`; `set_tool(Register)` creates the session if none and selects the target; `replace_scene` sets `register = None`; the right panel calls `register_panel` instead of `inspector` while the tool is active; `cloud_views` pass through `display`; `show_control` is drawn with the view bar; `Tab` cycles Show (fitting when `set_show` returns true); `F` runs `register_fit`; Esc runs `register_escape` (the pending selection stays); `DeleteSelection` in Register removes the selected pair (`Select a pair first` without one); `AssignLastClass`, `AssignClass` and `NewClassFromSelection` refuse with `The selection is the registration region`.

- [ ] **Step 1: Write failing tests**
  - register_tool.rs `display_hides_others_tints_and_previews`: three clouds → the third view hidden, both pair views `Uniform` tints; `show = Target` hides cloud 2; with `preview` and 3 pairs, cloud 2's view transform == `moved(base, ..)` while `scene.clouds[1].view.transform` is unchanged.
  - register_tool.rs `each_show_mode_keeps_its_camera`: Both → Target returns true; changing the camera then going back to Both restores the first camera; Target again restores the changed one.
  - register_panel.rs (kittest, `app_harness` with `two_cloud_scene`, `startup_error` cleared):
    - `r_needs_two_clouds`: one cloud, press `R` → tool unchanged, `edit_tool.message == Some("Register needs two clouds")`.
    - `r_opens_the_clouds_step_and_resumes`: press `R` → `CLOUDS` and `Next: pick pairs` shown, `Info` not shown, selected cloud is cloud 1; click `Next: pick pairs` → step Pairs; Esc → Navigate and `Info` shown; `R` → step still Pairs.
    - `clouds_step_warns_about_chains_and_old_records`: three clouds, `registration_record(true)` with its target set to `RecordCloud::of(cloud 3)` added, cloud 2 selected, `R` → `cloud 2 is already registered to cloud 3 (12 Dec 2026). A new run replaces it on Apply.`; choose To = cloud 3 → `cloud 3 is not aligned yet. cloud 2 will follow it, not the reference.`
    - `tab_cycles_show`: Tab three times → Target, Moving, Both.
    - `del_and_enter_leave_the_region_alone`: a pending selection on cloud 1, press Del and Enter in Register → `scene.selection` unchanged, no edit layer added, message `The selection is the registration region` after Enter.
    - add `Tool::Register` to `tool_hints_are_short_and_unprefixed`.
    - `#[ignore] snapshot_register_clouds` → `register_clouds.png`.
- [ ] **Step 2: Run** `cargo test -p cirrus-app register` — Expected: compile FAIL (no `Tool::Register`).
- [ ] **Step 3: Implement** per Interfaces and the Clouds copy. Changing Align or To calls `set_clouds` and selects the target. The Reference combo calls `set_reference` and then `set_clouds` with the moving cloud moved off the new reference; Align lists every cloud but the reference; To lists every cloud but the moving one in the Decisions order. Create the snapshot and look at it.
- [ ] **Step 4: Run** the gate — Expected: PASS.
- [ ] **Step 5: Commit** `feat: add the Register tool and its Clouds step` with the PROGRESS row.

### Task 5: Pairs and Region steps

**Files:**
- Modify: `crates/cirrus-app/src/app/register_panel.rs`, `app.rs` (pick routing, pick request, lasso enabling, marks), `viewport.rs` (`PickMark`, `show` parameter, painter), `register_tool.rs`, `theme.rs` (`PAIR_COLOURS`)

**Interfaces:**
- Consumes: `Session::{pick, cancel_pick, remove_selected, awaiting, solve, region, display}`.
- Produces:
  - `theme::PAIR_COLOURS: [Color32; 3]` = `#4D7C0F`, `#DB2777`, `#0F766E` (design-system data colours).
  - `viewport::PickMark { pub world: DVec3, pub number: usize, pub colour: egui::Color32, pub label: Option<String> }` (`Clone, Debug, PartialEq`); `viewport::show` takes `pair_marks: &[PickMark]` after `plane_picks` and paints each like a plane pick (`PICK_RADIUS` disc, number in `SURFACE`), with a dashed ring of radius `PICK_RADIUS + 4` and the label beside it (measure-label style) when `label` is some.
  - `Session::marks(&self, scene: &Scene) -> Vec<PickMark>` — one per filled slot of a shown cloud, at its world position through the displayed transform; colour `SKY` for the selected pair, else `PAIR_COLOURS[(n − 1) % 3]`; label `Click the match for pair {n}` on the slot of the awaited pair.
  - App: `register_pick(&mut self, hit: Option<PickHit>)` (status per Copy); viewport clicks request a pick in the Pairs step; `RenderEvent::Pick` goes to `register_pick` while the tool is active; the lasso is enabled in the Region step (`apply_lasso` already uses the selected cloud, the target).
- [ ] **Step 1: Write failing tests**
  - register_tool.rs `marks_number_colour_and_await`: pair 1 complete and selected, pair 2 target only → pair 1's two marks in `SKY` numbered 1; pair 2's mark in `PAIR_COLOURS[1]` with label `Click the match for pair 2`; `show = Moving` → only pair 1's moving mark.
  - register_panel.rs:
    - `pairs_step_lists_pairs_and_solves`: four `register_pick` calls building two pairs → `3 needed, 4+ better` and rows 1 and 2, no `Pair RMSE`; a third pair → `Pair RMSE` line and `Pairs imply tilt` shown, `Next` enabled; status starts with `Picked ±500.0 mm at this zoom` (node `r`, spacing 1.0).
    - `del_removes_the_selected_pair_and_esc_cancels_a_pick`: click row 2, press Del → 2 pairs left; one more target pick then Esc → still Register, 2 pairs; Esc again → Navigate.
    - `preview_moves_only_the_drawn_cloud`: three pairs offset by `(0.5, 0, 0)`, click `Preview` → the views from `display` move cloud 2 by `(−0.5, 0, 0)`, while `scene.clouds[1].view.transform` and `snapshot(..)`'s saved transform for cloud 2 equal the base.
    - `region_step_uses_the_targets_selection`: in Region, `scene.select(target, plane op, true)` → `Use the pending selection on cloud 1 (1 shape)` shown and `region()` holds the op; untick it → `region().ops` empty; `Use the clip box of cloud 1` disabled without a clip.
    - `#[ignore] snapshot_register_pairs` (three pairs, the third awaited) and `snapshot_register_region`.
- [ ] **Step 2: Run** `cargo test -p cirrus-app register` — Expected: FAIL (no `PickMark`, no rows).
- [ ] **Step 3: Implement** per Interfaces and the Pairs and Region copy. Rows are one `selectable_label` each (`{n}  {error}  {after}`); a click selects the pair. Region shows `region()`'s refusal in `WARNING` and disables `Next`. Create the snapshots and look at them.
- [ ] **Step 4: Run** the gate — Expected: PASS.
- [ ] **Step 5: Commit** `feat: pick point pairs and the region in the Register tool` with the PROGRESS row.

### Task 6: Refine, Review and Apply

**Files:**
- Modify: `crates/cirrus-app/src/app/register_panel.rs`, `app.rs` (`REGISTER_JOB`, `cancel_job`, `poll_register` call and repaint), `app/panels.rs` and `app/states.rs` (open-job filters)

**Interfaces:**
- Consumes: `Session::{run, running, cancel, poll, progress, refined, which, apply}`.
- Produces:
  - `const REGISTER_JOB: u64 = u64::MAX - 1` in `app.rs`. The `jobs` row exists exactly while `Session::running()`, and `poll_register` rewrites it each frame from `progress`. `cancel_job(REGISTER_JOB)` calls `Session::cancel` and sets `Cancelling refine`. The scene panel's open-job list and `state_cards` take only IDs below `REGISTER_JOB`. While running, `update` requests a repaint every 250 ms (as for the export).
  - Refine step: `Run` calls `run` with a wake that requests a repaint, or puts its error in `edit_tool.message`. Inputs and the step bar are disabled while running. `Skip refine` → Review.
  - Review: the table per Copy (Pairs column only `Pair RMSE` and `Scale` when there is no current refinement); a rejected refine (`offered == Pairs`) draws the Refined column in `INK_3` with its sentence and disables `Refined result`. `Apply to {moving}` → `apply`, then a fresh `Session::new` with the target selected, and the status line set; `Discard` → a fresh session.
- [ ] **Step 1: Write failing tests** (register_panel.rs; the lattice harness puts `lattice_cloud(1, corner_lattice())`, `lattice_cloud(2, the lattice through lattice_offset())` and their octrees into `app_harness`)
  - `run_refines_lattices_and_apply_is_one_undo_step`: four pairs (the `build_record` targets; moving = `lattice_offset().apply(target)`; picks with local = world − offset) → Next, Skip, Run → the `REGISTER_JOB` row named `Register cloud 2 to cloud 1` appears; run frames until it is gone (≤ 60 s) → step Review; click `Apply to cloud 2` → `history.undo_len() == 1`, one current record, each moving pick within 2 mm of its target, step Clouds; Ctrl Z → `Not current: the transform changed since` in `notes`.
  - `cancel_closes_the_job_row`: Run then `cancel_job(REGISTER_JOB)` → within 500 ms the row is gone, `edit_tool.message == Some("Refine cancelled.")`, step Refine.
  - `closing_a_pair_cloud_ends_session_and_job`: Run then `scene.remove_cloud(key 1)` → next frame `register` is none, no `REGISTER_JOB` row, message `Registration ended: cloud 1 was closed.`
  - `review_shows_a_rejected_refine_and_applies_pairs` (`two_cloud_scene`, 3 pairs, `finished` with `registration_record(true).refinement` changed to `offered = Pairs` and `quality_refined.score = quality_pairs.score + 0.0005`): the sentence `Refine made the fit worse (score {a} mm to {b} mm). Keeping the pair result.` shown, `Refined result` disabled; Apply → record `applied == Pairs`.
  - `stale_refine_applies_the_pair_result`: after `finished` with `offered = Refined`, toggle `Keep vertical axis` → Review shows the stale note; Apply → `applied == Pairs`, `refinement` is none.
  - `#[ignore] snapshot_register_refine` (idle, Advanced open), `snapshot_register_review`, `snapshot_register_review_rejected`.
- [ ] **Step 2: Run** `cargo test -p cirrus-app register` — Expected: FAIL (no `REGISTER_JOB`).
- [ ] **Step 3: Implement** per Interfaces and the Refine and Review copy. Create the snapshots and look at them.
- [ ] **Step 4: Run** the gate, and `cargo test --workspace -- --ignored` for the snapshots — Expected: PASS.
- [ ] **Step 5: Commit** `feat: refine, review and apply registrations` with the PROGRESS row; then a final docs commit fills the SHAs and records any rulings in PROGRESS.md.
