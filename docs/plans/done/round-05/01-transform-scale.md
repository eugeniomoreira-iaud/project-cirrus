# Plan 01 — Transform scale Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Cloud transforms gain a uniform scale (a similarity transform), honoured by rendering, LOD, picking, measuring, lasso and plane selection, the scene file (version 4), LAS export, the processing report and the Inspector.

**Architecture:** `cirrus_render::Transform` gets `scale: f64` and one matrix helper, `local_to_world_matrix`, that the lasso and the export use instead of building the matrix by hand. Every consumer that already goes through `local_to_world` / `world_to_local` follows for free and gets a test; the consumers that use rotation, spacing or tolerance directly (shader rows, splat size, elevation ramp, LOD error, `move_pivot`, plane tolerance, LAS header scale) change explicitly. The scene file moves to version 4 with a serde default of 1, so versions 1 to 3 open unchanged.

**Tech stack:** Rust; glam f64; egui 0.33; `las` 0.11. No new dependencies.

**Spec:** [registration-design.md](../../../specs/done/round-05/registration-design.md) §9.1 (Transform scale and its consumer table), §9.2 (scene file version 4), §7.4 (Inspector Scale field), §12 "Transform scale", "Scene file" and "Export" test lines. Repo rules: [AGENTS.md](../../../../AGENTS.md).

## Decisions for the owner

Calls made while writing; each is the simplest reading of the spec.

- **Scope of version 4.** This plan bumps `SCENE_VERSION` to 4 for `scale` only. A version 3 reader would silently ignore an unknown `scale` field and show a scaled cloud at scale 1, so the bump cannot wait. `reference` and `registrations` (§9.2, §9.3) are added later under the same version 4 with `#[serde(default)]` (records in plan 03, reference in plan 04); nothing needs reserving now, because a missing field already reads as its default.
- **Adaptive splat size.** §9.1 puts the "node spacing times scale" change in `engine.rs`. It goes in `Uniforms::new` (`gpu.rs`) instead, which gains the spacing as a parameter: one place, shared by the draw and the pick pass, and unit-testable without an engine.
- **LOD error.** §9.1 says LOD and frustum already follow `local_to_world`. The frustum and the projected area do; the LOD error multiplies `node.spacing`, which is cloud-local, so `projected_metrics` also multiplies it by `scale`.
- **Plane tolerance.** The Plane tool's tolerance is typed and drawn in world units; the stored `PlaneGeometry` is cloud-local. On a scaled cloud the stored tolerance is `tolerance / scale`, so the selected slab matches the drawn one. The processing report prints the stored (local) value, as it prints clip boxes in local units.
- **ppm text.** `ppm_text(scale)` rounds `(scale − 1) · 10⁶` to an integer and groups thousands with `format_count`: `+12,700 ppm`, `−20,000 ppm` (U+2212, like the report's `−` ops and the spec's ramp legend), `0 ppm`.
- **Scale field.** No clamp on the DragValue: a typed 0, negative or non-finite value is rejected by `valid_transform` like a NaN translation today (transient error, cloud unchanged). Drag speed `1e-4`, 7 decimals.
- **LAS export report copy.** The Export section's sentence changes from "Scale is the finest octree step of the clouds in this file" to "Scale is the finest octree step of the clouds in this file, after their transforms", since a scaled cloud's step is scaled.
- **Not in this plan.** The processing report's "Registered to …" Sources line (§9.1 last row) needs registration records: plan 03.

## Global Constraints

- `Transform.scale`: finite and positive; default 1 (`Transform::identity`). `local_to_world = offset + pivot + scale · R (local − pivot) + translation`; `world_to_local` divides by `scale`.
- Matrix form (column-major where stored): `translate(offset + pivot + translation) · rotate(R) · scale(s) · translate(−pivot)`.
- `move_pivot`: `t' = t + (I − s·R)(p − p')`.
- Clip box stays in cloud-local source units. Undo carries the whole transform (`EditCommand::Transform`), unchanged.
- Scene file: `SCENE_VERSION` = 4; `TransformDto.scale` with serde default 1; files written as version 4; versions 1 to 4 read; field error `clouds[{i}].transform.scale: must be a positive finite number, not {s}`.
- LAS header scale per axis = min over the file's clouds of `metadata.scale[axis]` × the length of that cloud's `local_to_world` column `axis`. No API change.
- Copy (exact): Inspector row `Scale` with `· {ppm_text}` beside the field; scene error `Scale must be a finite number above 0, not {s}.`; report Transform line ends `, scale {s:.7} ({ppm_text})`, always printed.
- Gate per AGENTS.md: `cargo fmt --all --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace`; tasks touching rendering or format code also run `cargo test --workspace -- --ignored`.

## Review Focus

- A version 3 scene must open with every cloud at scale 1 and save back as version 4 — test `version_3_file_opens_with_scale_1` (Task 2).
- Typing 0, a negative number or a non-finite value into Scale must leave the cloud as it was, not collapse or invert it — `invalid_numeric_edits_leave_state_unchanged` extended (Task 2).
- Moving the pivot of a scaled cloud must not move its points — `move_pivot_keeps_points_with_scale` (Task 2).
- Plane selection on a scaled cloud must select the slab that is drawn — `plane_tolerance_is_world_on_a_scaled_cloud` (Task 2).
- Exporting a shrunk cloud (scale < 1) must not lose resolution, and a merged file must use the finest scaled step — `scaled_clouds_round_trip_within_the_step` and `merged_scale_takes_the_finest_scaled_step` (Task 3).

---

### Task 1: Scale in the renderer (`cirrus-render`)

**Files:**
- Modify: `crates/cirrus-render/src/types.rs` (`Transform`), `crates/cirrus-render/src/gpu.rs` (`Uniforms::new`, its two call sites, `elevation_range_relative`), `crates/cirrus-render/src/selection.rs` (`projected_metrics`)
- Modify (compile only, `scale: 1.0` in `Transform { .. }` literals): `crates/cirrus-app/src/scene_file.rs` (`restore_cloud`; Task 2 reads the saved value), `crates/cirrus-app/src/export.rs` (test literal)
- Test: `crates/cirrus-render/tests/camera.rs`, `crates/cirrus-render/tests/selection.rs`, `gpu.rs` unit tests, `crates/cirrus-render/tests/picking_gpu.rs`

**Interfaces:**
- Produces:
  - `pub struct Transform { pub translation: DVec3, pub rotation: DQuat, pub pivot: DVec3, pub scale: f64 }`; `identity(pivot)` has `scale: 1.0`.
  - `Transform::local_to_world` / `world_to_local` per Global Constraints.
  - `pub fn local_to_world_matrix(&self, offset: DVec3) -> glam::DMat4` (matrix form in Global Constraints).
  - `Uniforms::new(camera, viewport, view, metadata, spacing: f32) -> Uniforms`: rotation rows are the columns of `R` times `scale`; `base_relative[3] = spacing * scale` (callers drop their own `base_relative[3]` write and pass `f32::from_bits(spacing_bits(..))`).
  - `elevation_range_relative(offset, bounds_min, bounds_max, pivot, rotation, translation, scale: f64)`: corners as `scale · R (corner − pivot)`.
  - `projected_metrics`: error uses `node.spacing.max(0.0) * view.transform.scale`.

- [ ] **Step 1: Write failing tests:**
  - camera.rs `scaled_transform_roundtrip_and_matrix_agree` — `Transform { translation (3, −2, 1), rotation from_euler XYZ (0.3, −0.5, 1.2), pivot (1, 2, 3), scale 0.98 }`, offset `(1e6, 2e6, 50)`: round trip within 1e-8; `local_to_world(pivot) == offset + pivot + translation`; `|lw(a) − lw(b)| = 0.98 · |a − b|` within 1e-9; `local_to_world_matrix(offset) · local` equals `local_to_world` within 1e-6 for three points.
  - selection.rs `scaled_cloud_selects_like_an_equally_large_cloud` — node A (bounds ±1, spacing 1, view scale 2, pivot 0) and node B (bounds ±2, spacing 2, scale 1), each selected alone with the same camera (`Camera::fit` of ±1) and budget 7: equal per-node counts, both non-empty.
  - selection.rs `scale_about_a_far_pivot_moves_the_node_out_of_view` — bounds ±1, pivot `(10, 0, 0)`: scale 1 is selected; scale 0.01 (box near x = 10) selects nothing.
  - gpu.rs `uniforms_scale_rows_spacing_and_elevation` — `test_view` with identity rotation and scale 2, spacing 0.5, metadata z 0..2: `rotation_0 == [2, 0, 0, 0]`, `base_relative[3] == 1.0`, `elevation[1] == 4.0`.
  - picking_gpu.rs `#[ignore] real_adapter_picks_a_scaled_cloud` — as `real_adapter_picks_the_nearest_visible_unclipped_record`, with `harness.cloud.transform.scale = 1.5` (pivot 0): `pick(pixel_of(1.5 × SIDE))` → `assert_record(hit, "r", 2, SIDE)` (local position, unscaled).
- [ ] **Step 2: Run** `cargo test -p cirrus-render --test camera --test selection` — Expected: compile FAIL (no field `scale`).
- [ ] **Step 3: Implement** per Interfaces; fix every `Transform { .. }` literal in the workspace (`rg "Transform \{" crates`).
- [ ] **Step 4: Run** gate, then `cargo test --workspace -- --ignored` — Expected: PASS, including `real_adapter_picks_a_scaled_cloud`.
- [ ] **Step 5: Commit** `feat: give cloud transforms a uniform scale` with the PROGRESS row.

### Task 2: Scale in the scene and scene file version 4 (`cirrus-app`)

**Files:**
- Modify: `crates/cirrus-app/src/scene.rs` (`valid_transform`, `move_pivot`, `lasso_local_to_clip`, new `plane_in_cloud`), `crates/cirrus-app/src/app.rs` (`apply_plane` calls `plane_in_cloud`; test `TransformDto` literal), `crates/cirrus-app/src/scene_file.rs` (`SCENE_VERSION`, `TransformDto`, `validate`, writer, `restore_cloud`, doc comments naming versions), `crates/cirrus-app/src/app/dialogs.rs` (test `TransformDto` literal)
- Test: `scene.rs`, `measurements.rs`, `scene_file.rs` unit tests; `crates/cirrus-app/tests/scene_roundtrip.rs`

**Interfaces:**
- Consumes: Task 1 `Transform.scale`, `local_to_world_matrix`.
- Produces:
  - `valid_transform` rejects `!scale.is_finite() || scale <= 0.0` with `Scale must be a finite number above 0, not {s}.`
  - `move_pivot` per Global Constraints.
  - `lasso_local_to_clip` = `view_projection · translate(−camera.origin()) · transform.local_to_world_matrix(offset)`.
  - `pub fn plane_in_cloud(cloud: &CloudState, picks: [DVec3; 3], tolerance: f64) -> cirrus_core::Result<PlaneGeometry>` — picks are world points; maps them with `world_to_local` and calls `plane_from_points` with `tolerance / scale`.
  - `TransformDto { translation, pivot, rotation_xyzw, #[serde(default = "unit_scale")] scale: f64 }`, `fn unit_scale() -> f64 { 1.0 }`; `SCENE_VERSION = 4`.

- [ ] **Step 1: Write failing tests:**
  - scene.rs `invalid_numeric_edits_leave_state_unchanged` — add transforms with scale `0.0, −1.0, NaN, ∞`: `set_transform` and `preview_transform` both `Err`, state and undo stack unchanged.
  - scene.rs `move_pivot_keeps_points_with_scale` — the existing pivot test's transform with `scale 1.25`: three local points map to the same world within 1e-9 before and after `move_pivot`.
  - scene.rs `lasso_matrix_projects_like_the_viewport` — add `transform.scale = 1.7`; assertion unchanged.
  - scene.rs `plane_tolerance_is_world_on_a_scaled_cloud` — cloud 2 at scale 2; picks `(0, 0, 1.5)`, `(1, 0, 1.5)`, `(0, 1, 1.5)`, tolerance 0.1: `plane.tolerance == 0.05`; `world_to_local` of world `(0.5, 0.5, 1.5)` lies on the plane (|`(local − point) · normal`| < 1e-9).
  - scene.rs `scale_undoes_redoes_and_resets` — `set_transform` with scale 1.5; `undo` → 1.0; `redo` → 1.5; `reset_transform` → 1.0.
  - measurements.rs `scaled_cloud_measures_world_distance` — as `rigid_transform_preserves_same_cloud_distance` with `scale 2.5`: `world_distance == 7.5` within 1e-9.
  - scene_file.rs `version_3_file_opens_with_scale_1` — `sample()` as JSON, `version` 3, `scale` removed from every cloud's transform; `load` succeeds, `version == 3`, and every `transform.scale == 1.0` (`restore_cloud` copies the DTO value; scene_roundtrip.rs covers it).
  - scene_file.rs `validation_rejects_bad_records_with_field_context` — version case becomes `file.version = 5`; add `("clouds[0].transform.scale", |file| file.clouds[0].transform.scale = 0.0)` (array length 17).
  - scene_roundtrip.rs — `moved.scale = 1.02`; after reopen `reopened.clouds[0].view.transform.scale == 1.02` (the existing snapshot and distance checks then cover the rest).
- [ ] **Step 2: Run** `cargo test -p cirrus-app` — Expected: FAIL (new assertions).
- [ ] **Step 3: Implement** per Interfaces.
- [ ] **Step 4: Run** gate — Expected: PASS.
- [ ] **Step 5: Commit** `feat: save cloud scale in scene format 4` with the PROGRESS row.

### Task 3: Scaled clouds in LAS export and the processing report

**Files:**
- Modify: `crates/cirrus-core/src/export.rs` (`write_part` header scale), `crates/cirrus-app/src/export.rs` (`local_to_world`, Transform line, Export-section sentence), `crates/cirrus-app/src/scene.rs` (new `ppm_text`)
- Test: `crates/cirrus-core/tests/export_las.rs`; `crates/cirrus-app/src/export.rs` and `scene.rs` unit tests

**Interfaces:**
- Consumes: Task 1 `local_to_world_matrix`; `crate::app::format_count`.
- Produces:
  - Core header scale per Global Constraints; `ExportSummary.scale` is that value. The column length of column `a` is `(m[a][0]² + m[a][1]² + m[a][2]²)^½`.
  - `export::local_to_world(transform, offset)` = `transform.local_to_world_matrix(DVec3::from_array(offset)).to_cols_array_2d()`.
  - `pub fn ppm_text(scale: f64) -> String` in `scene.rs` (rule in Decisions).

- [ ] **Step 1: Write failing tests:**
  - export_las.rs `scaled_clouds_round_trip_within_the_step` — for `s` in `[0.98, 1.02]`, `local_to_world = translate(offset) · scale(s)`: header scale per axis equals `metadata.scale[a] · s` within 1e-15 relative; every read point (node order) lies within `header scale / 2 + 1e-9` per axis of `M · (q · metadata.scale)`; count = `metadata.points`.
  - export_las.rs `merged_scale_takes_the_finest_scaled_step` — the same fixture twice, scales 0.5 then 1: header scale = `metadata.scale · 0.5`.
  - app export.rs `local_to_world_matches_the_transform` — add `scale: 1.3` to its transform.
  - scene.rs `ppm_text_signs_and_groups` — `1.0127 → "+12,700 ppm"`, `0.98 → "−20,000 ppm"`, `1.0 → "0 ppm"`.
  - app export.rs `report_lists_sources_edits_and_citations` — Transform line now ends `about pivot 0.0000 0.0000 0.0000, scale 1.0000000 (0 ppm)`; new `report_prints_scale` — source scale 1.0127: contains `scale 1.0127000 (+12,700 ppm)`; `report_describes_the_file` contains `after their transforms`.
- [ ] **Step 2: Run** `cargo test -p cirrus-core --test export_las` and `cargo test -p cirrus-app` — Expected: FAIL.
- [ ] **Step 3: Implement** per Interfaces.
- [ ] **Step 4: Run** gate, then `cargo test --workspace -- --ignored` — Expected: PASS.
- [ ] **Step 5: Commit** `feat: export scaled clouds at their own resolution` with the PROGRESS row.

### Task 4: Inspector Scale field

**Files:**
- Modify: `crates/cirrus-app/src/app/panels.rs` (Transform section)
- Test: `panels.rs` unit tests

**Interfaces:**
- Consumes: Task 2 `valid_transform` via `preview_transform`; Task 3 `ppm_text`.
- Row after `Pivot`, before `Reset transform`: label `Scale`, `DragValue` on `transform.scale` (`speed(1e-4)`, `fixed_decimals(7)`, inside `theme::with_mono_numbers`), then `theme::mono(format!("· {}", ppm_text(scale)), theme::INK_3)`. Its `(changed, finished)` joins `moved`/`turned`/`pivoted`, so typed and dragged values go through `preview_transform` and commit as one undo step; Esc cancels like the other fields. `Reset transform` already resets scale to 1 (`Transform::identity`).

- [ ] **Step 1: Write failing test** `inspector_shows_scale_and_ppm` — `app_harness`, `startup_error = None`, `two_cloud_scene()`, cloud 1 selected with `scale 1.0127`, press `T` (opens the Transform section), run: `get_by_label("· +12,700 ppm")` exists.
- [ ] **Step 2: Run** `cargo test -p cirrus-app inspector_shows_scale` — Expected: FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run** gate — Expected: PASS.
- [ ] **Step 5: Commit** `feat: edit cloud scale in the Inspector` with the PROGRESS row.
