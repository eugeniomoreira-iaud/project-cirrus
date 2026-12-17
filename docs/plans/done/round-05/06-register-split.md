# Plan 06 — Register split and transform history Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Split the Register tool into Align by pairs (a floating pairs dialog) and Fine align (ICP from the moving cloud's current transform, with optional anchors), and give every cloud a persisted transform history with revert, inverse, copy, paste, a typed 4×4 matrix and CSV export.

**Architecture:** History is a flat `Scene.transform_steps` list (one `TransformStep` per committed matrix change, keyed by persistent cloud ID), written at the one choke point every committed transform passes, `Scene::commit_preview`, and carried by `EditCommand::Transform` as a `StepChange` so undo and redo move the steps with the transform. Matrix math and text live in a new pure module `transform_steps.rs`. The two tools reuse `register_tool::Session` with a `Kind` (`Pairs` or `Fine`) and keep one session each (`CirrusApp.align`, `CirrusApp.register`); the panel glue reaches the active one through `session()`/`session_mut()`. Fine align feeds the unchanged engine an identity start and, when wanted, the moving cloud's recorded picks as anchors; the engine changes only its no-pair start threshold and its refusal copy.

**Tech Stack:** Rust; egui/eframe 0.33.3, `egui_kittest`, glam `DMat4`; `cirrus_core::register` (plan 02), `registration.rs` (plan 03), `register_tool.rs` and `app/register_panel.rs` (plans 04 and 05).

**Spec:** [registration-split.md](../../../specs/done/round-05/registration-split.md), which wins over [registration-design.md](../../../specs/done/round-05/registration-design.md) where they differ. Design: [design-system.md](../../../design/design-system.md), [divergences.md](../../../design/divergences.md). Rulings so far: [PROGRESS.md](PROGRESS.md). Repo rules: [AGENTS.md](../../../../AGENTS.md).

## Decisions for the owner

Calls made while writing; each is the smallest reading of the request that ships. The addendum's section 9 lists the design calls (keys, dialog place, Skip refine gone, no-anchor threshold, anchor source, staleness, matrix semantics, Start step, undo rule, file version, CSV only, paste into a cell, short labels); these are the plan's own:

- **One session type, two slots.** `Session` gains `kind`; `CirrusApp.align` holds the Align by pairs session and `CirrusApp.register` the Fine align one. Splitting `Session` into two types would duplicate pick, display, marks, Show and camera code.
- **`Tool::Register` stays** as the code name of Fine align; `Tool::AlignPairs` is new. Renaming would touch about 40 lines for no behaviour.
- **History at the choke point.** Every committed transform passes `Scene::commit_preview`; it becomes `commit_preview_as(source, rms)`, and only callers with another source (reset, the two Applies, the matrix dialog, inverse) pass one. No caller can forget to record.
- **"Changed" means the cloud matrix changed** by more than 1e-9 in any entry (metres at survey offsets carry ~1e-10 noise), so pivot moves stay out of the history.
- **Steps are scene data, not undo data.** The undo stack is bounded at 128 and not saved, so it cannot hold the history; it only carries the change (`added`, `dropped`) to replay.
- **Matrix cells** are plain text fields printed with `{}` (shortest round-trip), so a pasted or typed value survives exactly until Apply.
- **CSV export** uses the existing save-file picker pattern (`DialogKind::TransformHistory { cloud }`, like `SaveReport`).
- **Old combined records** (start ≠ identity) keep the point-pair Method paragraph; Fine records (start = identity) get the Start paragraph. No record format change.
- **Job row** keeps "Register {moving} to {target}"; only the tool names change.
- **Snapshots** of the old Pairs step and old step bar are replaced, not kept.

## Global Constraints

- egui/eframe 0.33.3 and wgpu 27 pins stay. No new dependency.
- New files: `crates/cirrus-app/src/transform_steps.rs` (`pub mod transform_steps;` in `lib.rs`), `crates/cirrus-app/src/app/history_panel.rs` (`mod history_panel;` in `app.rs`).
- Scene file version stays 4; `SceneFileV1.transform_steps` is `#[serde(default)]`; `TransformStep.rms` is `#[serde(default)]`.
- No colour literals outside `theme.rs` (`tests/conformance.rs`).
- Matrix text: four lines, row-major, four numbers formatted `{:.12}` separated by one space, each line ending `\n`.
- `{mm}` = `registration::mm`; `−` is U+2212, `…` U+2026, `×` U+00D7, `·` U+00B7.
- Copy (exact):
  - Tools: names `Align by pairs` (`R`, `CROSSHAIR`) and `Fine align (ICP)` (`Shift R`, `INTERSECT`); disabled `Align by pairs needs two clouds`, `Fine align needs two clouds`.
  - Pairs dialog: caps header `Point pairs` with note `3 needed, 4+ better`; column heads `#`, `Reference x y z`, `Moving x y z`, `Residual`; residual `{mm} mm`, `off`, or empty; flagged hover `Check this pair`; re-pick hover `Re-pick: click the new point on either cloud`; remove hover `Remove pair (Del)`; implied text `tilt {:.2}°` and `{scale:.4} ({ppm})` after the two checkboxes; `Pair RMSE {mm} mm · pick precision ±{mm} mm`; buttons `Clear all`, `Preview`, `Discard`, `Apply to {moving}`. Hint while a row is selected: `Click the new point for pair {n} on either cloud`. Apply message: `Applied to {moving}. Ctrl Z undoes it · Shift R refines it.`
  - Fine align: step labels `Clouds`, `Region (optional)`, `Refine`, `Review`; Clouds button `Next`; Refine hint `Run refines the current alignment on the shared part`; checkbox `Hold {n} point pairs as anchors`, disabled as `Hold point pairs as anchors` with hover `No point-pair alignment of {moving} to {target}`; Review heads `Before`, `Refined`; radio `Before`, `Refined result`; Apply disabled hover `Apply needs a current refined result`; stale `Refine is out of date: the clouds, region, options or visible points changed since it ran.`
  - Engine refusals end `Keeping the current alignment.` (both sentences, otherwise unchanged). Report guard text ends `The alignment it started from was kept.`; residual series `Before`; Method start paragraph `Start. The fine alignment started from {moving}'s transform at the time, holding {n} picked pairs from its point-pair alignment as weighted anchors.` or `Start. The fine alignment started from {moving}'s transform at the time, with no anchors.`
  - Step labels: `Start`, `Transform`, `Reset`, `Pairs`, `ICP`, `Matrix`, `Inverse of {n}`. History row `{n}  {label} · {date time}` plus ` · RMS {mm} mm` when it has one; empty `No transform changes yet`; buttons `Copy`, `Revert to here` (disabled hover `This is the current step`; hover `Moves {name} back to this step and drops the later steps. Ctrl Z restores them.`), `Apply inverse` (hover `Applies the inverse of this step's change on top of the current matrix, as a new step.`), `Matrix…`, `Export CSV…`. Messages `Reverted {name} to step {n}. Ctrl Z undoes it.`, `Matrix copied`, `Saved {path}`, `History not saved: {error}`.
  - Matrix dialog: title `Cloud matrix`, subtitle `{name}: source coordinates to scene coordinates`, hint `Type values or paste a 4×4 matrix into any cell.`, checkbox `Apply on top of the current matrix` (hover `As CloudCompare's Apply transformation: the new matrix is this one times the current one.`), buttons `Invert`, `Copy`, `Cancel`, `Apply`; message `Applied the matrix to {name}. Ctrl Z undoes it.`
  - Matrix refusals: `A matrix is 16 numbers, four per row.`, `Not a number: {token}`, `The last row must be 0 0 0 1.`, `The matrix must be a rotation with one uniform scale (no shear, no mirror).`
  - File: `transform_steps[{i}].cloud: no cloud with ID {id}`; transform fields as for clouds under `transform_steps[{i}].transform.…`.
- Gate per AGENTS.md: `cargo fmt --all --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace`. Tasks 4 to 6 also run `cargo test --workspace -- --ignored` (snapshots and the lattice runs). Snapshots: `UPDATE_SNAPSHOTS=1 cargo test -p cirrus-app <name> -- --ignored`, then look at each PNG before committing it.
- Each task commit sets its PROGRESS row to `done`; a final docs commit fills the SHAs and records rulings, as in plans 01 to 05.

## Review Focus

- The last history step must equal the cloud's transform after any mix of Inspector edits, Applies, reset, revert, undo, redo, save and open — `history_matches_the_cloud_through_undo_and_save` (Task 2).
- A CloudCompare matrix at survey coordinates (translations near 5e6, 12 decimals, rotation entries rounded so `RᵀR` is off by ~1e-12) must apply without a refusal and place points within 1 µm — `cloudcompare_matrix_at_survey_offsets_applies` (Task 1).
- A Fine refinement must go out of date when either cloud moves after it ran (undo, revert, matrix, a pairs Apply) and Apply must then be disabled — `refinement_goes_stale_when_a_cloud_moves` (Task 5).
- Switching between the two tools must keep each tool's session and draw only the active tool's markers, tints and preview — `each_tool_keeps_its_own_session` (Task 4).
- Disabled or unfinished pairs must never reach the solve, the record or later anchors — `disabled_pairs_leave_the_solve_and_the_record` (Task 4).

---

### Task 1: Transform steps and the matrix text format

**Files:**
- Create: `crates/cirrus-app/src/transform_steps.rs`
- Modify: `crates/cirrus-app/src/lib.rs`, `crates/cirrus-app/src/registration.rs` (`utc_date_time`)

**Interfaces:**
- Produces (all `pub` in `transform_steps.rs`):
  - `#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)] struct TransformStep { cloud: u64, transform: TransformDto, source: StepSource, created: i64, #[serde(default)] rms: Option<f64> }` — `created` is UTC seconds, `rms` metres.
  - `#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)] enum StepSource { Initial, Transform, Reset, Pairs, Fine, Matrix, Inverse(u32) }` with `fn label(&self) -> String` (the step labels above; `Inverse(n)` → `Inverse of {n}`).
  - `fn cloud_matrix(transform: &Transform, offset: [f64; 3]) -> DMat4` = `local_to_world_matrix(offset) * DMat4::from_translation(-offset)`.
  - `fn transform_for(matrix: DMat4, pivot: DVec3, offset: [f64; 3]) -> Result<Transform, String>` — spec section 4: last row within 1e-9 of `0 0 0 1`; `det > 0`; `R = A / cbrt(det)` with every entry of `RᵀR − I` within 1e-6; `rotation = DQuat::from_mat3(&R).normalize()`; `translation = t_M − (o + p) + s · (rotation * (o + p))`.
  - `fn matrix_text(matrix: DMat4) -> String`; `fn parse_matrix(text: &str) -> Result<DMat4, String>` (tokens split on whitespace, `,`, `;`; row-major; non-finite counts as not a number).
  - `fn change(steps: &[&TransformStep], index: usize, offset: [f64; 3]) -> DMat4` — `M_index · M_(index−1)⁻¹`, identity before the first step.
  - `fn steps_csv(steps: &[&TransformStep], offset: [f64; 3]) -> String` — spec section 5 header; `created_utc` as `utc_date_time`; `rms_m` empty when none; numbers with `{}`.
  - `registration::utc_date_time(secs: i64) -> String` — `utc_date` plus ` HH:MM` (`13 Dec 2026 14:02`).

- [ ] **Step 1: Write failing tests** (in `transform_steps.rs`, offset `O = [1e6, 2e6, 50.0]` unless stated)
  - `cloud_matrix_is_identity_at_rest`: `Transform::identity(DVec3::new(1.0, 2.0, 3.0))` at `O` → every entry within 1e-9 of `DMat4::IDENTITY`.
  - `cloud_matrix_round_trips_at_survey_offsets`: `t` = translation `(5, −2, 0.5)`, rotation `from_euler(XYZ, 0.4, −1.1, 2.0)`, pivot `(1, 2, 3)`, scale 1.3; `back = transform_for(cloud_matrix(&t, O), t.pivot, O)` → translation within 1e-8, `rotation.angle_between` < 1e-12, scale within 1e-12; for local `(0.5, −1, 2)`: `cloud_matrix(&t, O).transform_point3(O + l)` within 1e-8 of `t.local_to_world(l, O)`.
  - `cloudcompare_matrix_at_survey_offsets_applies`: take `cloud_matrix` of a rotated, scaled `t` at `O`, print with `matrix_text`, parse back → `transform_for` is `Ok` and maps local `(3, 4, 5)` within 1e-6 of `t`.
  - `matrix_text_is_four_rows_cloudcompare_reads`: `matrix_text(DMat4::IDENTITY)` equals four lines like `1.000000000000 0.000000000000 0.000000000000 0.000000000000\n`; `parse_matrix(&matrix_text(m)) == m` for the round-trip matrix within 1e-12 relative.
  - `parse_matrix_takes_cloudcompare_text_and_refuses_the_rest`: `"1 0 0 10\n0 1 0 20\n0 0 1 30\n0 0 0 1\n"` and `"1,0,0,10; 0,1,0,20; 0,0,1,30; 0,0,0,1"` → translation column `(10, 20, 30)`; 15 numbers → `A matrix is 16 numbers, four per row.`; a token `x` → `Not a number: x`.
  - `transform_for_refuses_shear_mirror_and_projective`: entry (0, 1) = 0.2 → the shear refusal; `diag(−1, 1, 1, 1)` → same; last row `0 0 0.1 1` → `The last row must be 0 0 0 1.`; a rotation scaled by 2 → `Ok` with scale 2 within 1e-12.
  - `change_and_csv` (offset `[0; 3]`): steps `Initial` identity, `Transform` translate `(1, 0, 0)`, `Pairs` translate `(1, 2, 0)` with rms 0.004 → `change(.., 2, ..)` is translate `(0, 2, 0)`, `change(.., 0, ..)` identity; `steps_csv` has the exact header, three rows, row 3 starts `3,Pairs,` and contains `,0.004,`.
  - registration.rs `utc_date_time_formats`: `0` → `1 Jan 1970 00:00`; `31_586_520` → `1 Jan 1971 14:02`.
- [ ] **Step 2: Run** `cargo test -p cirrus-app -- transform_steps utc_date_time` — Expected: compile FAIL (no module).
- [ ] **Step 3: Implement** per Interfaces.
- [ ] **Step 4: Run** the gate — Expected: PASS.
- [ ] **Step 5: Commit** `feat: cloud matrices as CloudCompare text` with the PROGRESS row.

### Task 2: History in the scene, undo and the scene file

**Files:**
- Modify: `crates/cirrus-app/src/undo.rs`, `scene.rs`, `scene_file.rs`, every `Scene { .. }` and `EditCommand::Transform { .. }` literal (`app.rs` tests, `test_support.rs`)

**Interfaces:**
- Consumes: Task 1's `TransformStep`, `StepSource`, `cloud_matrix`.
- Produces:
  - `undo::StepChange { pub added: Vec<TransformStep>, pub dropped: Vec<TransformStep> }` (`Clone, Debug, Default, PartialEq`); `EditCommand::Transform { key, before, after, steps: StepChange }`.
  - `Scene.transform_steps: Vec<TransformStep>`; `Scene::steps(&self, cloud: u64) -> Vec<&TransformStep>` (that cloud's steps in order).
  - `Scene::commit_preview_as(&mut self, source: StepSource, rms: Option<f64>)` — as `commit_preview` today, and when a `Transform` command's `cloud_matrix` changed by more than 1e-9 in any entry: `added` = (an `Initial` step holding `before` when the cloud has no steps) + one step holding `after` with `source`, `rms`, `created` = now; appended to `transform_steps` and stored in the command. `commit_preview()` = `commit_preview_as(StepSource::Transform, None)`.
  - `Scene::set_transform_as(&mut self, key: CloudKey, value: Transform, source: StepSource, rms: Option<f64>) -> Result<(), String>`; `set_transform` = `set_transform_as(.., Transform, None)`; `reset_transform` passes `Reset`.
  - `Scene::revert_transform(&mut self, key: CloudKey, index: usize) -> Result<bool, String>` — commits any preview; `false` when `index` is the last step; else sets the transform of step `index`, removes the later steps and pushes one `EditCommand::Transform` with `steps.dropped` = those steps.
  - `Scene::apply` for `Transform`: undo removes the cloud's last `added.len()` steps and appends `dropped`; redo removes the last `dropped.len()` and appends `added`.
  - `SceneFileV1.transform_steps: Vec<TransformStep>` (`#[serde(default)]`); `snapshot` keeps steps whose cloud is in the saved clouds (open or unresolved), as for records; `scene_from_file` copies them; `validate` checks each step's cloud and runs the cloud transform checks, moved into `fn check_transform(at: &str, transform: &TransformDto) -> Result<(), String>`.

- [ ] **Step 1: Write failing tests**
  - scene.rs `history_follows_undo_and_revert` (`two_cloud_scene`, cloud 2): `set_transform` to translate `(1, 0, 0)` → steps `[Initial (identity), Transform]`; `set_transform_as(.., t2, Pairs, Some(0.004))` → 3 steps, last `rms == Some(0.004)`; `revert_transform(key, 1) == Ok(true)` → transform = translate `(1, 0, 0)`, 2 steps; `revert_transform(key, 1) == Ok(false)`; `undo` → `t2`, 3 steps with the `Pairs` step back; `redo` → 2 steps; `undo`, `undo` → 2 steps `[Initial, Transform]`; `undo` → no steps, identity.
  - scene.rs `pivot_moves_and_unchanged_commits_add_no_step`: `set_transform(move_pivot(t, p))` and `set_transform(current)` leave the step count unchanged.
  - scene.rs `reset_records_a_reset_step`: after a move, `reset_transform` → last step source `Reset`.
  - scene.rs `history_matches_the_cloud_through_undo_and_save`: run set, set_as `Pairs`, Inspector-style `preview_transform` ×3 then `commit_preview`, revert 1, undo, redo, reset, undo, undo; after each, steps are empty or `Transform::from(&last.transform) == cloud transform`; then `snapshot` → JSON → `scene_from_file` holds the same steps.
  - scene_file.rs `transform_steps_round_trip_and_older_scenes_open_empty`: round trip equal; JSON with `transform_steps` removed parses to empty; a removed cloud's steps are not in the snapshot; a step for cloud 9 → `transform_steps[0].cloud: no cloud with ID 9`; a step with scale 0 → an error naming `transform_steps[0].transform.scale`.
- [ ] **Step 2: Run** `cargo test -p cirrus-app -- history_ pivot_moves reset_records transform_steps_round_trip` — Expected: compile FAIL.
- [ ] **Step 3: Implement** per Interfaces. Fix every literal the new fields break.
- [ ] **Step 4: Run** the gate — Expected: PASS.
- [ ] **Step 5: Commit** `feat: record each cloud's transform history` with the PROGRESS row.

### Task 3: History section, matrix dialog and CSV export

**Files:**
- Create: `crates/cirrus-app/src/app/history_panel.rs`
- Modify: `crates/cirrus-app/src/app.rs` (fields, `mod`, `DialogKind::TransformHistory`, picker branch and result, dialog call next to `charts_window`), `app/panels.rs` (call after the Transform section)

**Interfaces:**
- Consumes: Tasks 1 and 2.
- Produces:
  - `CirrusApp.history_row: Option<(u64, usize)>` (cloud ID, step index; ignored when it does not match); `CirrusApp.matrix: Option<MatrixDialog>`.
  - `pub(super) struct MatrixDialog { pub cloud: u64, pub cells: [String; 16], pub on_top: bool, pub error: Option<String> }` — cells row-major, printed with `{}`.
  - `CirrusApp::history_section(&mut self, ui: &mut egui::Ui, key: CloudKey)` — spec 3.1, `CollapsingHeader::new("History")` closed by default; rows as `selectable_label` in mono; matrix as `egui::Grid` of 4 columns (`{:.6}` for columns 0–2, `{:.3}` for column 3).
  - `CirrusApp::apply_inverse(&mut self, key: CloudKey, index: usize) -> Result<(), String>` — `transform_for(change(..).inverse() * current_matrix, pivot, offset)` then `set_transform_as(.., Inverse(index + 1), None)`.
  - `CirrusApp::matrix_dialog(&mut self, ctx: &egui::Context)` — spec 3.2, `filter_dialog` window style; after drawing the grid, a cell whose text holds a separator and parses with `parse_matrix` fills all cells. `Invert` replaces the cells with the inverse; `Copy` calls `ctx.copy_text(matrix_text(m))`; Esc and `Cancel` close; closes when the cloud is gone.
  - `CirrusApp::apply_matrix(&mut self) -> Result<(), String>` — the cells joined by spaces through `parse_matrix`; with `on_top` `m * current`; `transform_for(m, pivot, offset)`; `set_transform_as(.., Matrix, None)`; closes the dialog on success, else stores `error`.
  - `DialogKind::TransformHistory { cloud: u64 }` — `rfd` save file, filter `CSV` / `csv`, name `{cloud name} transforms.csv`; `CirrusApp::save_transform_history(&mut self, cloud: u64, path: &Path)` writes `steps_csv` and sets the message.
- [ ] **Step 1: Write failing tests** (harness as in `panels.rs` tests, `two_cloud_scene`, cloud 2 selected)
  - `history_lists_steps_and_reverts`: translate `(1, 0, 0)` via `set_transform`, then `set_transform_as(.., translate (1, 2, 0), Pairs, Some(0.0041))`; open History → labels containing `1  Start · `, `2  Transform · `, `3  Pairs · ` and ` · RMS 4.1 mm`; click row 2 → grid shows `1.000` (translation x); `Revert to here` → transform translate `(1, 0, 0)`, two rows, message `Reverted cloud 2 to step 2. Ctrl Z undoes it.`; Ctrl Z → three rows. Row 3 selected → `Revert to here` disabled.
  - `apply_inverse_adds_a_step`: steps Start, translate `(1, 0, 0)`, translate `(1, 2, 0)`; select row 2, `Apply inverse` → translation `(0, 2, 0)`, last source `Inverse(2)`, a row containing `4  Inverse of 2`.
  - `matrix_dialog_pastes_applies_and_refuses`: `Matrix…` → cell 0 reads `1` (cloud 2 untouched); set cell 0 to `"1 0 0 10\n0 1 0 20\n0 0 1 30\n0 0 0 1\n"`, run a frame → cell 3 reads `10`; `Apply` → cloud matrix translation `(10, 20, 30)` within 1e-6, last source `Matrix`, dialog closed; reopen, cell 1 `0.2`, `Apply` → label `The matrix must be a rotation with one uniform scale (no shear, no mirror).`, transform unchanged; cells of translate `(1, 0, 0)` with `Apply on top of the current matrix` → translation `(11, 20, 30)` within 1e-6.
  - `export_writes_the_history_csv`: `save_transform_history(2, tmp/"h.csv")` → file starts with the header line and has one row per step; message `Saved …`.
  - `#[ignore] snapshot_history_section` (three steps, row 2 selected) and `snapshot_matrix_dialog`.
- [ ] **Step 2: Run** `cargo test -p cirrus-app -- history_lists apply_inverse matrix_dialog export_writes` — Expected: compile FAIL.
- [ ] **Step 3: Implement** per Interfaces. Create the snapshots and look at them.
- [ ] **Step 4: Run** the gate — Expected: PASS.
- [ ] **Step 5: Commit** `feat: transform history and matrix dialog in the Inspector` with the PROGRESS row.

### Task 4: Two tools and the floating pairs dialog

**Files:**
- Modify: `crates/cirrus-app/src/register_tool.rs`, `app.rs` (`Tool`, `align`, `session`, pick routing, `undo_pops_selection`, `command_state`, `run_command`, hint, Escape, views and marks, scene replace), `app/panels.rs` (`set_tool`, rail, options bar, `Tab`), `app/register_panel.rs`, `commands.rs` (labels, keys, icons, `KEYED`, menus, tool lists), `docs/design/design-system.md` (section 5 `pairs` row with `CROSSHAIR`; section 13 rows `R` Align by pairs and `Shift R` Fine align (ICP), so `keyboard_map_is_bound_or_logged` passes)

**Interfaces:**
- Consumes: `Scene::set_transform_as`, `StepSource::Pairs` (Task 2).
- Produces:
  - `register_tool::Kind { Pairs, Fine }` (`Clone, Copy, Debug, PartialEq, Eq`); `Session.kind: Kind` (pub); `Session::new(scene: &Scene, kind: Kind) -> Option<Session>` — `Pairs` starts with `step` and `furthest` at `Step::Pairs`.
  - `Session::steps(&self) -> &'static [Step]` — `Pairs`: `[Pairs]`; `Fine`: `[Clouds, Region, Refine, Review]`. `step_bar` draws `steps()` numbered from 1 and runs only for `Tool::Register`.
  - `PairPicks.disabled: bool` (pub); `Session::pairs` skips disabled pairs; `record` stores the picks of enabled complete pairs; `marks` colours disabled pairs `theme::MUTED`.
  - `Session::remove_pair(&mut self, index: usize) -> bool` (`remove_selected` uses it); `Session::clear_pairs(&mut self)` — no pairs, no selection, preview off.
  - `Session::region` returns `Ok(Region::default())` for `Kind::Pairs`.
  - `Session::apply` with `Kind::Pairs` calls `set_transform_as(key, t, StepSource::Pairs, Some(record.setup.start.rmse))`.
  - `Tool::AlignPairs` (before `Register` in every tool list and on the rail); `CirrusApp.align: Option<Session>`; `CirrusApp::session(&self) -> Option<&Session>` and `session_mut(&mut self) -> Option<&mut Session>` — `align` under `AlignPairs`, `register` under `Register`, else `None`. Every glue site that served Register (picks, Del, `F`, `Tab`, Esc, hint, `undo_pops_selection`, `display`, `marks`, Show control) uses them; `poll_register`, `cancel_job`, refine, charts and the residual map stay on `register`. Under Fine align `Del` is refused with `The selection is the registration region`.
  - `CirrusApp::start_align(&mut self)` — keeps or creates the `Pairs` session and selects its moving cloud (so the Inspector shows its History).
  - `CirrusApp::cloud_choice(&mut self, ui: &mut egui::Ui)` — the Reference, Align and To grid and its two notes, moved out of `clouds_step`, acting on `session_mut()`.
  - `CirrusApp::pairs_dialog(&mut self, ctx: &egui::Context, viewport: egui::Rect)` — while the tool is `AlignPairs`: an `Area` pivoted `LEFT_TOP` at `viewport.left_top() + (VIEWPORT_INSET, VIEWPORT_INSET)`, not movable, `theme::dialog_frame()`, laid out as spec 2.1 with an `egui::Grid` for the rows (coordinates `{:.3}` mono from `Session::pairs` world points), icon buttons `CROSSHAIR_SIMPLE` (sets `selected`) and `TRASH` (`remove_pair`). Drawn next to `show_control`. Apply: `apply`, the message, a fresh `Pairs` session.
- [ ] **Step 1: Write failing tests**
  - register_tool.rs: change `picked` and other `Session::new(&scene)` calls to pass `Kind::Pairs` (or `Kind::Fine` where a test refines; Task 5 finishes those).
  - register_tool.rs `disabled_pairs_leave_the_solve_and_the_record`: `picked` with `TRIANGLE` and `[3, 3, 0]`; `pairs[3].disabled = true` → `pairs(&scene).len() == 3`, `solve(..).errors.len() == 3`, `record(..).picks.len() == 3`, pair 4's marks are `MUTED`.
  - register_tool.rs `clear_and_remove_pairs`: `remove_pair(0)` → 2 pairs; `preview = true; selected = Some(0); clear_pairs()` → empty, `None`, `!preview`.
  - register_tool.rs `pairs_apply_records_a_pairs_step`: with a plane selection on cloud 1, `Kind::Pairs` session picked `TRIANGLE`, `apply` → cloud 2's last step is `Pairs` with `rms == Some(solve.rmse)`, the record's `refinement` is `None` and `setup.region` is `Region::default()`.
  - register_panel.rs (rewrite `pairs_harness` to press `R` and pick, no Clouds step): `r_opens_the_pairs_dialog_and_shift_r_the_fine_tool`: `R` → `Tool::AlignPairs`, `POINT PAIRS` and `Info` shown; `Shift R` → `Tool::Register`, `CLOUDS` shown, `Info` gone; one cloud → `R` gives `Align by pairs needs two clouds`.
  - `each_tool_keeps_its_own_session`: `R`, pick two pairs; `Shift R` → `register` has no pairs and the frame's pair marks are empty; `R` → two pairs still listed.
  - `pairs_dialog_rows_toggle_repick_delete_clear`: four pairs; untick row 2 → its residual reads `off` and the solve has 3 errors; click row 1's re-pick → `selected == Some(0)` and the hint `Click the new point for pair 1 on either cloud`; row 3's remove → 3 pairs; `Clear all` → 0 pairs.
  - `apply_from_the_dialog_moves_the_cloud`: `pairs_harness(&TRIANGLE)`, `Apply to cloud 2` → cloud 2 world points shifted by `(−0.5, 0, 0)`, message `Applied to cloud 2. Ctrl Z undoes it · Shift R refines it.`, `align` has no pairs.
  - Rewrite the existing tests that walked Clouds → Pairs in one session (`r_opens_the_clouds_step_and_resumes`, `pairs_step_lists_pairs_and_solves`, `del_removes_the_selected_pair_and_esc_cancels_a_pick`, `preview_*`, `undo_reads_disabled_when_it_would_do_nothing`, `assign_here_is_disabled_while_registering`, `a_late_pick_outside_the_pairs_step_is_ignored`) for the dialog; keep their assertions.
  - `#[ignore] snapshot_register_pairs` becomes the dialog over the viewport.
- [ ] **Step 2: Run** `cargo test -p cirrus-app -- register` — Expected: compile FAIL (`Kind`, `AlignPairs`).
- [ ] **Step 3: Implement** per Interfaces. Tests in Task 5's scope that need a refine may be marked `#[ignore = "plan 06 task 5"]` here and must be un-ignored in Task 5.
- [ ] **Step 4: Run** the gate and `cargo test -p cirrus-app -- --ignored register` — Expected: PASS. Look at the new snapshot.
- [ ] **Step 5: Commit** `feat: split point-pair alignment into its own tool` with the PROGRESS row.

### Task 5: Fine align from the current transform

**Files:**
- Modify: `crates/cirrus-core/src/register/align.rs` (`d_eval`, refusal copy), `crates/cirrus-core/tests/register.rs`, `crates/cirrus-app/src/register_tool.rs`, `app/register_panel.rs` (Clouds, Refine, Review, hint, `refine_harness`), `registration.rs` (charts, Method, guard text, series name)

**Interfaces:**
- Consumes: Task 4's `Kind`, `steps`, `session`; Task 2's `set_transform_as`, `StepSource::Fine`.
- Produces:
  - Core: in `refine_points`, `d_eval = params.max_start` when `pairs` is empty, else `start_threshold(..)` as today.
  - `Session.anchors: bool` (pub, default true).
  - `Session::anchor_record<'a>(&self, scene: &'a Scene) -> Option<&'a RegistrationRecord>` — the record with `moving.id == self.moving`, `target.id == self.target`, non-empty `picks` and `picks.len() == setup.pairs.len()`.
  - Private `fn picks(&self, scene: &Scene) -> Vec<(Pick, Pick)>` (moving, target): `Pairs` → enabled complete session pairs; `Fine` → with `anchors`, the anchor record's picks with sigmas from its `setup.pairs[j]`, else none. `pairs()` and `record()` both read it.
  - `Session::start(&self, scene: &Scene) -> Result<PairSolve, String>` — `Pairs`: `solve`; `Fine`: `PairSolve { transform: Similarity::IDENTITY, errors: |m_j − r_j| of pairs(), rmse: their RMS (0 when none), flagged: all false, implied_tilt_deg: 0.0, implied_scale: 1.0 }`, `Err` when a cloud is closed. `setup`, `shown`, `can_enter` (`step == Clouds` or `start` ok), `done`, `record` and Review use `start` instead of `solve`.
  - `Eligibility` gains `transforms: [Option<Transform>; 2]` (moving, target, current), so `refined()` goes stale when either cloud moves.
  - `Session::apply` with `Kind::Fine` calls `set_transform_as(key, t, StepSource::Fine, refinement.map(|r| r.quality_refined.rmse))`.
  - Panel: Clouds button `Next` → `Region`; Refine shows the anchors checkbox above Estimate scale and no `Skip refine` under Fine; Review copy per Global Constraints, the `Pair RMSE` row only when `setup.pairs` is non-empty, `Apply to {moving}` enabled only when `which(scene) == Which::Refined`.
  - `registration::charts` leaves out the Pairs chart when `setup.pairs` is empty; residual series `Before`; `method_text` starts with the Start paragraph when `setup.start.transform == Similarity::IDENTITY`, else the point-pair paragraph; guard text per Global Constraints.
- [ ] **Step 1: Write failing tests**
  - core `refine_without_pairs_starts_at_max_start`: `scene()` with `pairs: vec![]`, start `PairSolve { transform: scene.truth.then(&shift([0.03, −0.02, 0.01])), errors: vec![], rmse: 0.0, flagged: vec![], implied_tilt_deg: 0.0, implied_scale: 1.0 }`, `params()` → `log[0].threshold == params().max_start`, `assert_recovered`, `quality_pairs.pair_rmse == 0.0`.
  - core `guard_rejects_a_drifting_corridor`: the refusal ends `Keeping the current alignment.`
  - register_tool.rs helper `aligned_lattices(dir) -> (Scene, HashMap<CloudKey, Arc<Octree>>, Session)`: `lattice_scene`, a `Pairs` session picking `registration_record(false).setup.pairs`, `apply`, then `Session::new(&scene, Kind::Fine)` with the record's params at `Step::Refine`. Port `session_poll_throttles_the_preview_and_lands_in_review` and `residual_map_follows_the_shown_result` to it.
  - register_tool.rs `fine_starts_from_the_current_transform`: `two_cloud_scene`, pairs `TRIANGLE` applied; `Kind::Fine` session → `start` transform `IDENTITY`, 3 errors each < 1e-9, `pairs(..)` sigmas equal the record's; `anchors = false` → no pairs, `start.errors` empty.
  - register_tool.rs `anchors_follow_the_record_and_target`: a third cloud as target → `anchor_record` `None`; a record with empty picks → `None`.
  - register_tool.rs `refinement_goes_stale_when_a_cloud_moves`: `finished` with `registration_record(true).refinement` on a Fine session → `refined` some; `set_transform` on cloud 1 → none and `which(..) == Which::Pairs`; `undo` → some; `revert_transform` of cloud 2 to step 0 → none.
  - register_tool.rs `fine_apply_records_an_icp_step`: `aligned_lattices`, run to Review, `apply` → cloud 2's last step `Fine` with `rms == Some(quality_refined.rmse)`; Ctrl Z (`scene.undo()`) removes it.
  - registration.rs `charts_skip_pairs_without_anchors` and `method_names_the_start`: a record with empty pairs and identity start → no `Pairs` chart; Method contains `with no anchors` and not `Point pairs. The transform`; `registration_record(true)` keeps the point-pair paragraph.
  - register_panel.rs: `refine_harness` = lattices, `R`, pick, `Apply to cloud 2`, `Shift R`, `Next`, `Skip`; `refine_step_offers_anchors` (`Hold 4 point pairs as anchors` checked; on `two_cloud_scene` without a record the box is disabled); `review_applies_only_a_refined_result` (`review_harness(worse)` → `Apply to cloud 2` disabled); update the stale, rejected and Review tests to the new copy and heads.
  - `#[ignore]` snapshots `snapshot_register_clouds`, `_region`, `_refine`, `_refine_log`, `_review`, `_review_rejected`, `_charts` refreshed (four-step bar).
- [ ] **Step 2: Run** `cargo test -p cirrus-core guard refine_without && cargo test -p cirrus-app -- register registration` — Expected: FAIL.
- [ ] **Step 3: Implement** per Interfaces; un-ignore any test parked by Task 4.
- [ ] **Step 4: Run** the gate and `cargo test --workspace -- --ignored` — Expected: PASS. Look at the refreshed snapshots.
- [ ] **Step 5: Commit** `feat: fine alignment from the current transform` with the PROGRESS row.

### Task 6: Design system, divergences and the viewer guide

**Files:**
- Modify: `docs/design/design-system.md` (sections 9 and 15), `docs/design/divergences.md`, `docs/desktop-viewer.md`, `docs/plans/done/round-05/PROGRESS.md`

- [ ] **Step 1: Design system.** Section 9: tool rows for Align by pairs (options bar: icon, name, hint; on canvas: pair markers, Show control, pairs dialog) and Fine align (step bar; markers, Show control, lasso in Region, residual legend in Review). Section 15: replace Tool, Step bar and Panel with the two tools (addendum section 2), the four-step bar, the Fine align panel; replace the Pairs bullet with a "Pairs dialog" subsection (2.1); Review heads and copy; add "Inspector: History" (3.1) and "Matrix dialog" (3.2) subsections. All copy from the plan's Global Constraints.
- [ ] **Step 2: Divergences** (next IDs after the last row, Plan `06`, board "Registration (design-system section 15)"), each with a ruling line under a new "Round 05 plan 06 rulings" heading ("Controller, {date}; owner review pending"): pairs in a floating dialog, not board 07's panel (`revise design`); two tools instead of one (`revise design`); History section and matrix dialog are not on any board (`revise design`).
- [ ] **Step 3: Viewer guide.** `docs/desktop-viewer.md` Registration: Align by pairs (dialog, enable, re-pick, remove, clear, Preview, Apply), Fine align (from the current transform, anchors, steps, Review), History (revert drops later steps, Ctrl Z restores; inverse; Copy; Matrix…; Export CSV…), the matrix text format and the CloudCompare global-shift caveat.
- [ ] **Step 4: Run** the gate — Expected: PASS (`tokens_match_design_system` and `keyboard_map_is_bound_or_logged` included).
- [ ] **Step 5: Commit** `docs: register split and transform history in the design system` with the PROGRESS row; then the final docs commit fills the SHAs and records rulings.
