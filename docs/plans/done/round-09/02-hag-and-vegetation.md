# Plan 02 — Height above ground and vegetation

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Filters > Height above ground… and Filters > Vegetation… select
points by their height over plan 01's ground model (and, for vegetation, by
local shape from a 16-neighbour PCA), and "Height above ground" becomes a
field of the Scalar colour mode, computed from the raster as each node
decodes.

**Architecture:** Both filters are new `FilterSpec` variants, so dialogs,
edit jobs, pending selections, Shift/Alt, undo and layers work unchanged.
`run_filter` has no terrain parameter, so `cirrus_core::ground` keeps a
process-wide registry of terrains by ground-model id that the app fills
when a ground model is created or a scene opens (ruling R11). HAG is a
per-node pass like `ground_members`; vegetation is a tiled pass like SOR's
`mean_distances` (tiles with a growing margin, `k_nearest` over all
eligible points) that runs PCA only on HAG candidates, through a new
`pca_eigenvalues` beside the converter's `pca_normal` (D8). The HAG field is
a pseudo field in the Scalar chooser whose `ScalarOverlay` closure reads the
raster.

**Tech Stack:** Rust, rayon, egui 0.33.3, egui_kittest, serde, criterion 0.7.

**Spec:** [classify.md](../../../specs/done/round-09/classify.md) sections 5, 6, 9
(HAG and Vegetation rows), 10 (D7, D8, D10), 11 and 13 item 2. Builds on
plan 01 and its rulings in [PROGRESS.md](PROGRESS.md).

## Global Constraints

- No new dependency. Scene file stays version 4; new fields `#[serde(default)]`.
- Model id: `GroundModel::created` (Unix seconds). Specs carry it as
  `model: i64`; the dialog fills it from `scene.ground` (`default_filter`
  gives 0). No terrain registered for the id → `Error::Invalid("Run Ground
  first")`.
- HAG of a point: `z − terrain.height(x, y)` in the ground model's file
  frame. A point of another cloud is mapped local → world (its
  `local_to_world`) → ground file frame (inverse of `file_to_world`) first.
  Outside the raster: no value (not selected, NaN in the field).
- HAG filter: range `[low, high]` inclusive, default 0.5 to 2.0 m, limits
  −100 to 1000 m, `low <= high`.
- Vegetation (spec 6): bands set the HAG range — Low 0.2–0.5, Medium
  0.5–2.0, High 2.0–1000, All 0.2–1000 (1000 m stands for ∞ and shows as
  `∞`; ruling R12). Per candidate: PCA of its 16 nearest eligible points
  (itself included, as the converter's `NORMAL_K`), eigenvalues λ1 ≥ λ2 ≥ λ3;
  planarity `(λ2 − λ3)/λ1`, scatter `λ3/λ1`; selected when scatter >
  `scatter_over` and planarity < `planarity_under`. Start values 0.05 and
  0.50; Task 3 calibrates and records the final defaults (D10). Fewer than
  16 neighbours, or λ1 = 0 → not selected.
- Assign suggestion: after a vegetation run the Enter class
  (`edit_tool.last_class`) becomes 3 (Low), 4 (Medium) or 5 (High, All)
  (ruling R13).
- HAG field: chooser entry `Height above ground` (unit m) on every cloud
  while the scene has a ground model, id `HAG_FIELD = u64::MAX`; default
  clamp `[−10, 10]` on the existing diverging ramp, so heights over ground
  read white to red and points under it blue (ruling R14). Not written to
  `.field` files, not exported as LAS extra bytes (D7).
- Stale model: the ground model's `file_to_world` differs from its cloud's
  current one (or the cloud is not open) → HAG and Vegetation dialogs show
  `Ground model is older than cloud <name>; run Ground again` and still run.
  Octree identity is not recorded by plan 01, so only the transform counts
  (ruling R15).
- Copy, exactly: menu items `Height above ground…` and `Vegetation…`
  (Filters menu, after `Ground (cloth simulation)…`, disabled hover `Run
  Ground first`); primaries `Find points` and `Find vegetation`; footer
  note `Result becomes a pending selection`; vegetation rows `Band`
  (`Low`, `Medium`, `High`, `All`), `HAG` `to` (m), `Scatter over`,
  `Planarity under`; vegetation footer secondary `Export report…` after a
  run.
- Vegetation report: title `Vegetation`; metadata Cloud, Band, HAG, Scatter
  over, Planarity under; table `bands` (`band`, `points`: selected points
  per Low/Medium/High HAG range); charts and tables `scatter` and
  `planarity` (`bin_low`, `bin_high`, `points`; 50 bins over [0, 1]) of the
  selected points, each chart with a marker at its threshold; table
  `timings`.
- Targets (spec 9), recorded in PROGRESS notes: HAG at least 50 M pts/s;
  vegetation at least 5 M candidate pts/s; HAG within 1 cm of the
  generator terrain at 0.5 m cells; vegetation precision and recall over
  90 % on the synthetic trees, facades excluded.
- Each task commit updates `docs/plans/done/round-09/PROGRESS.md` (never
  `PROGRESS-plan04.md`); task N's Commit cell is filled in task N+1's
  commit, the last in a final docs commit. Messages end with
  `Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>`.
- Gate: `cargo fmt --all --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace`.
- Plan 04 (segmentation) runs on `main`: do not edit plane or segmentation
  code; new variants, fields and arms go last in shared files.

## Review Focus

- A scene saved with a HAG layer still pending, reopened: the terrain is
  registered before edit jobs replay the layer. Test in Task 4
  (`terrain_is_registered_on_open`).
- A second cloud registered 10 m away: its HAG uses both transforms, not
  its file z. Test in Task 1 (`hag_maps_other_clouds_through_world`).
- A building facade 6 m tall: planar, so not vegetation at any band. Test
  in Task 3 (`vegetation_precision_and_recall_over_90_percent`).
- A ground model whose raster file is missing on open: no panic; HAG and
  Vegetation stay disabled with `Run Ground first`. Test in Task 4.
- The HAG field shown on a cloud, then the ground model replaced: the
  overlay recomputes with the new raster. Test in Task 5
  (`hag_field_follows_the_model`).

---

### Task 1: Terrain registry and the HAG filter

**Files:**
- Modify: `crates/cirrus-core/src/ground.rs`, `crates/cirrus-core/src/edits/filter.rs`,
  `crates/cirrus-core/src/edits/filter_info.rs` (`HAG` info, `FILTERS: [_; 5]`,
  `default_filter` arm 4), `crates/cirrus-core/tests/ground.rs`

**Interfaces:**
- Produces:
  ```rust
  // cirrus_core::ground
  /// ponytail: process-wide map; thread terrains through EditJobs if a
  /// second scene ever runs in one process.
  pub fn set_terrain(model: i64, terrain: Option<Arc<Terrain>>);
  pub fn terrain(model: i64) -> Option<Arc<Terrain>>;
  /// Cloud local → ground file frame; `None` = the ground model's own cloud
  /// (local + offset).
  pub type ToGround = Option<[[f64; 4]; 4]>;
  pub fn hag_members(octree: &Octree, terrain: &Terrain, to_ground: ToGround,
                     range: [f64; 2], eligible: Eligible, cancel: &CancelToken,
                     progress: &(dyn Fn(u64, u64) + Sync)) -> Result<Members>;
  // cirrus_core::edits, after Ground:
  FilterSpec::HeightAboveGround { model: i64, low: f64, high: f64, to_ground: Option<[[f64; 4]; 4]> }
  pub const HAG_RANGE: RangeInclusive<f64> = -100.0..=1000.0;
  ```
  `HAG` `FilterInfo`: name `Height above ground`; parameters `From`, `To`
  (m) — the spec's `model` and `to_ground` fields are not parameters, so
  the parameter-count test skips them by name; no citation.

- [ ] **Step 1: Write the failing tests** (`tests/ground.rs`)
  - `hag_is_within_a_centimetre`: a `Terrain` built directly from
    `terrain_z` at 0.5 m nodes over the `ground_scene` extent, registered
    as model 1; HAG 0.5 to 2.0 → every hit has `z − terrain_z(x, y)` in
    `[0.49, 2.01]`, and every eligible point with that true height in
    `[0.51, 1.99]` is a hit.
  - `unregistered_model_is_refused`: model 99 → `Error::Invalid` containing
    `Run Ground first`.
  - `hag_maps_other_clouds_through_world`: the same points converted as a
    second octree shifted by (10, 0, 5) with `to_ground` undoing it → same
    hit count within 0.5 %.
  - `bad_hag_parameters_are_rejected`: `low > high`, `high` 2000.
- [ ] **Step 2: Run** `cargo test -p cirrus-core --test ground hag` — expected FAIL.
- [ ] **Step 3: Implement** per Interfaces; `run_filter` arm returns early
  like Ground.
- [ ] **Step 4: Run** the gate — expected PASS.
- [ ] **Step 5: Commit** `feat: select points by height above ground` (PROGRESS row 1).

### Task 2: PCA eigenvalue features

**Files:**
- Modify: `crates/cirrus-core/src/convert/normals.rs` (covariance shared by
  `pca_normal` and the new function)

**Interfaces:**
- Produces:
  ```rust
  /// Eigenvalues of the neighbourhood covariance, descending; [0; 3] with
  /// fewer than 3 points.
  pub(crate) fn pca_eigenvalues(near: &[Vec3]) -> [f64; 3];
  /// (planarity, scatter); None when λ1 is 0.
  pub(crate) fn shape(eigen: [f64; 3]) -> Option<(f64, f64)>;
  ```

- [ ] **Step 1: Write the failing tests** (in-module): 16 jittered points on
  a plane → planarity > 0.9, scatter < 0.01; on a line → planarity < 0.1,
  scatter < 0.01; a Gaussian blob → scatter > 0.2, planarity < 0.3;
  `pca_normal` results unchanged on the existing tests.
- [ ] **Step 2: Run** `cargo test -p cirrus-core normals` — expected FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run** the gate — expected PASS.
- [ ] **Step 5: Commit** `feat: add PCA eigenvalue features`.

### Task 3: Vegetation filter and calibration

**Files:**
- Create: `crates/cirrus-core/src/vegetation.rs` (`pub mod vegetation;`)
- Modify: `crates/cirrus-core/src/edits/filter.rs`, `filter_info.rs`
  (`VEGETATION`, `FILTERS: [_; 6]`, `default_filter` arm 5),
  `crates/cirrus-core/tests/common/synth.rs` (labelled scene),
  `crates/cirrus-core/tests/ground.rs`

**Interfaces:**
- Consumes: Tasks 1–2; `tiles`, `region`, `k_nearest`, `grid_by` and the
  margin-growth loop of `mean_distances` in `edits/filter.rs`.
- Produces:
  ```rust
  // cirrus_core::edits, after HeightAboveGround:
  FilterSpec::Vegetation { model: i64, low: f64, high: f64, scatter_over: f64,
                           planarity_under: f64, to_ground: Option<[[f64; 4]; 4]> }
  // cirrus_core::vegetation
  #[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
  pub struct VegetationStats { pub bands: [u64; 3], pub scatter: Vec<u64>, pub planarity: Vec<u64>,
                               pub candidates: u64, pub seconds: f64 } // 50 bins each, selected points
  pub fn vegetation(octree: &Octree, terrain: &Terrain, spec: &FilterSpec, eligible: Eligible,
                    tile_points: u64, cancel: &CancelToken,
                    progress: &(dyn Fn(u64, u64) + Sync)) -> Result<(Members, VegetationStats)>;
  // tests/common/synth.rs
  #[derive(Clone, Copy, PartialEq)] pub enum Part { Terrain, Building, Tree }
  pub fn ground_scene_parts(n: usize, seed: u64) -> Vec<(Vec3, Part)>; // ground_scene maps it
  ```
  `VEGETATION` `FilterInfo`: name `Vegetation`; parameters `From`, `To`
  (m), `Scatter over`, `Planarity under`; citation M. Weinmann, B. Jutzi,
  S. Hinz, C. Mallet, "Semantic point cloud interpretation based on optimal
  neighborhoods, relevant features and efficient classifiers", ISPRS
  Journal of Photogrammetry and Remote Sensing 105, 286–304, 2015,
  https://doi.org/10.1016/j.isprsjprs.2015.01.016.

- [ ] **Step 1: Write the failing tests** (`tests/ground.rs`)
  - `vegetation_precision_and_recall_over_90_percent`: `ground_scene_parts(400_000, 7)`,
    terrain from `terrain_z` registered, band All → over tree points with
    HAG ≥ 0.2: recall > 0.9; precision over selected points > 0.9; no
    building wall point selected in more than 1 % of walls.
  - `vegetation_results_do_not_depend_on_tile_size`.
  - `stats_count_selected_points`: `bands` sum equals the member count.
- [ ] **Step 2: Run** `cargo test -p cirrus-core --test ground vegetation` — expected FAIL.
- [ ] **Step 3: Implement.** The neighbourhood is the 16 nearest eligible
  points of the region (not only candidates).
- [ ] **Step 4: Calibrate:** sweep `scatter_over` in {0.02, 0.05, 0.1} and
  `planarity_under` in {0.3, 0.5, 0.7} in an `#[ignore]` test printing
  precision and recall; set the defaults to the pair with the highest
  min(precision, recall); record the table and the choice as a ruling in
  PROGRESS (D10).
- [ ] **Step 5: Run** the gate — expected PASS.
- [ ] **Step 6: Commit** `feat: find vegetation by height and local shape`.

### Task 4: HAG and Vegetation dialogs

**Files:**
- Modify: `crates/cirrus-app/src/app/filter_dialog.rs` (rows, primaries,
  band combo, stale line, model id and `to_ground` filled from the scene,
  vegetation Assign suggestion), `crates/cirrus-app/src/app.rs`
  (`command_state` `Filter(4 | 5)` without a model → `Run Ground first`;
  register the terrain when `scene.ground` changes and on scene open,
  before layers replay; unregister on swap), `crates/cirrus-app/src/ground.rs`
  (`fn stale(&self, scene: &Scene) -> Option<String>`, `fn to_ground(&self,
  cloud) -> Option<[[f64;4];4]>`)

- [ ] **Step 1: Write the failing tests**
  - `hag_and_vegetation_need_a_ground_model` (command state).
  - `vegetation_dialog_bands_set_the_range`: Band `Low` → `0.20` to `0.50`;
    `High` → `2.00` to `∞`.
  - `stale_model_warns`: model `file_to_world` differs from the cloud's →
    the dialog shows the stale line with the cloud's name.
  - `terrain_is_registered_on_open`: open a saved scene with a ground model
    → `cirrus_core::ground::terrain(model.created)` is `Some` before the
    first edit-job submit; missing raster file → `None` and commands
    disabled.
  - `vegetation_run_suggests_its_class`: High band run → `last_class` 5.
- [ ] **Step 2: Run** `cargo test -p cirrus-app filter_dialog ground` — expected FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run** the gate — expected PASS.
- [ ] **Step 5: Commit** `feat: add Height above ground and Vegetation to the Filters menu`.

### Task 5: Height above ground as a scalar field

**Files:**
- Modify: `crates/cirrus-app/src/app/fields.rs` (`HAG_FIELD`, chooser entry,
  overlay from the registered terrain in `sync_fields`, legend unit),
  `crates/cirrus-app/src/app/panels.rs` (Scalar button enabled with a
  ground model)

- [ ] **Step 1: Write the failing tests**
  - `hag_field_is_offered_with_a_model`: chooser lists `Height above
    ground` iff `scene.ground` is set.
  - `hag_overlay_matches_the_filter`: overlay values on a node equal
    `z − height` for points inside the raster, NaN outside.
  - `hag_field_follows_the_model`: replacing the model rebuilds the overlay.
  - `hag_field_is_not_exported`: LAS extra-bytes export lists no HAG field.
- [ ] **Step 2: Run** `cargo test -p cirrus-app fields` — expected FAIL.
- [ ] **Step 3: Implement.** Default clamp `[−10, 10]`; saved `shown` with
  `HAG_FIELD` and no model loads as not shown.
- [ ] **Step 4: Run** the gate — expected PASS.
- [ ] **Step 5: Commit** `feat: colour points by height above ground`.

### Task 6: Vegetation report and benches

**Files:**
- Modify: `crates/cirrus-app/src/app/filter_dialog.rs` (footer `Export
  report…` after a vegetation run), `crates/cirrus-app/src/ground.rs`
  (`vegetation_report(stats, spec, cloud) -> OperationReport`), `app.rs`
  (stats job like the ground model job; `DialogKind::VegetationReport`, last)
- Create: `crates/cirrus-core/benches/vegetation.rs` (cases `hag_10m`,
  `vegetation_1m`, `vegetation_10m`); `Cargo.toml` `[[bench]]`, last

- [ ] **Step 1: Write the failing tests:** `vegetation_report_has_tables`
  (files include `bands.csv`, `scatter.csv`, `planarity.csv`,
  `timings.csv`, two `.svg`).
- [ ] **Step 2: Implement.** The report job reruns `vegetation` with the
  run's spec and eligibility (the edit job keeps only members).
- [ ] **Step 3: Run** the benches; record HAG pts/s against 50 M and
  vegetation candidate pts/s against 5 M in the PROGRESS row note.
- [ ] **Step 4: Run** the gate — expected PASS.
- [ ] **Step 5: Commit** `feat: report vegetation features and bench them`.

### Task 7: Docs and snapshots

**Files:**
- Modify: `docs/design/design-system.md` (Filters menu, dialog rows,
  Scalar chooser), `docs/design/divergences.md` (rulings R11–R15 after the
  last D number), `docs/site/src/tools/filters.md` (Height above ground and
  Vegetation sections), `docs/site/src/tools/classify.md` (assigning
  vegetation classes)
- Create: `#[ignore]` snapshot `vegetation_dialog`

- [ ] **Step 1:** Docs, append-only where a list exists.
- [ ] **Step 2:** `UPDATE_SNAPSHOTS=1 cargo test -p cirrus-app -- --ignored vegetation_dialog`;
  run `--ignored snapshot menu`, regenerate only failures caused by the new
  menu items.
- [ ] **Step 3: Run** the gate — expected PASS.
- [ ] **Step 4: Commit** `docs: describe height above ground and vegetation`.
