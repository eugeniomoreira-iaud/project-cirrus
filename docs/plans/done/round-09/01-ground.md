# Plan 01 — Ground (cloth simulation)

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Filters > Ground (cloth simulation)… finds ground points with the
Cloth Simulation Filter (Zhang et al. 2016) and makes them the pending
selection; the run also keeps the cloth as the scene's ground model (a
terrain raster plus its parameters), shown as one Results row with a chart
and a report.

**Architecture:** A new core module, `cirrus_core::ground`, holds the
`Terrain` raster (bilinear lookup, file read and write), the cloth pass
(`cloth`: lowest point per cell from a coarse octree level, then a Jacobi
cloth on the inverted heights) and the classify pass (`ground_members`).
Ground is a fourth `FilterSpec` variant, so the filter dialog, edit jobs,
pending selection, Shift/Alt, undo and layers work unchanged; `run_filter`'s
arm runs `cloth` then `ground_members`. When the user presses "Find ground"
the app also runs `cloth` alone (coarse level only, seconds) on a file job
and stores its terrain and statistics as `Scene::ground`, the ground model.

**Tech Stack:** Rust, rayon, egui 0.33.3, egui_kittest, serde, serde_json,
criterion 0.7.

**Spec:** [classify.md](../../../specs/done/round-09/classify.md) sections 4, 9
(Ground row), 10 (D1–D6, D9, D14, D15), 11 and 13 item 1. Rulings that
depart from the spec are in [PROGRESS.md](PROGRESS.md).

## Global Constraints

- No new dependency, no new crate. Scene file stays version 4; the new
  `ground` field is `#[serde(default)]`.
- Parameters (spec 4), metres: Terrain `Flat` (rigidness 3), `Gentle slope`
  (2, default), `Steep` (1); cloth cell 0.50 (range 0.05 to 5); max distance
  to cloth 0.20 (range 0.01 to 2). Not scaled by the cloud spacing.
- Frame: the cloud's global (file) coordinates, `local + metadata.offset`,
  not the registration world frame; one cloud per run, the selected one, as
  every filter (ruling R1). The ground model records the cloud's persistent
  id and its local-to-world transform at run time.
- Extent: the octree's `metadata.bounding_box` in plan (ruling R3). Grid
  nodes at `origin + (c, r) · cell`, `cols = ceil(w / cell) + 1`,
  `rows = ceil(h / cell) + 1`. More than `MAX_CELLS = 16_000_000` nodes →
  `Error::Invalid("The cloth would have N cells, more than 16 M. Use a cloth
  cell of at least X m.")` with X the smallest cell that fits, rounded up to
  0.01 m (D5).
- Raster pass (D2): eligible points of every node of depth `<= L`, `L =
  m3c2::core_level(octree, cell / 4)`; each point goes to its nearest grid
  node; keep the lowest z per node.
- Cloth (CSF, D1), on inverted heights `s = −lowest z` (NaN when empty),
  row-major `Vec<f32>`/`Vec<f64>`, rayon over rows, Jacobi (read the
  previous array, write a new one):
  ```text
  h = prev = max(s) + 1; fixed = false; floor = min(s)
  repeat up to 500 times:
      for movable i: h'[i] = h[i] + 0.99·(h[i] − prev[i]) − 0.2·0.65²   (gravity, damping 0.01, dt 0.65)
                     if s[i] is finite and h'[i] <= s[i]: h'[i] = s[i], fixed
                     if h'[i] < floor: h'[i] = floor                      (empty regions stop)
      repeat rigidness times, for movable i:
                     h'[i] += 0.5 · mean over 4-neighbours j of (h'[j] − h'[i])
      stop when max |h' − h| over movable cells < 0.005
  ```
  Terrain z = −h at every node (ruling R2: cloth height, not the mean of
  ground points).
- Classify: a point is ground when `|z − terrain.height(x, y)| <= max
  distance`, eligible points only, full resolution, rayon over nodes.
- `run_filter` progress counts raster-pass points then classify-pass points,
  so the first progress arrives during the raster pass.
- Copy, exactly: menu item `Ground (cloth simulation)…` (fourth entry of the
  Filters menu, icon as the other filters); dialog primary `Find ground`;
  footer note `Result becomes a pending selection`; footer secondary
  `Export report…` when the scene has a ground model; Results row
  `Ground model · cell 0.50 m · 61 % ground` with metric `cloth 812 × 640,
  37 iterations`; context menu `Show chart`, `Export report…` (no Remove).
  Job message on success: `Ground model kept: 61 % ground (coarse level).`
- Report: title `Ground (cloth simulation)`; metadata Cloud, Terrain, Cloth
  cell, Max distance, Sample level (`level 3, 12.5 cm spacing`); table
  `statistics` (cells, iterations, sample points, ground share), table
  `timings` (`phase`, `seconds`: raster pass, cloth), chart and table
  `residuals` (`bin_low_m`, `bin_high_m`, `points`).
- Residual histogram: heights of sample points over the cloth, 48 bins of
  width `max distance / 4` from `−2·max distance` to `+10·max distance`,
  values outside clamped into the end bins; chart title `Height over cloth`,
  x `Height over cloth (m)`, y `Sample points`, one `Kind::Step` series,
  markers `("max distance 0.20 m", [−0.2, 0.2])`.
- Raster file (D6): one line of JSON `{"origin":[x,y],"cell":c,"cols":n,
  "rows":m}`, `\n`, then `cols·rows` little-endian f32, row-major. Unsaved
  files live in `std::env::temp_dir()/cirrus-fields/ground-<unix_ms>.raster`;
  Save copies to `<scene>.cirrus-edits/ground.raster` and keeps it in the
  prune pass.
- Each task commit updates `docs/plans/done/round-09/PROGRESS.md`; task N's
  Commit cell is filled in task N+1's commit, the last in a final docs
  commit. Messages end with `Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>`.
- Gate: `cargo fmt --all --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace`.
- Round 08 plans 05 and 06 (planes, M3C2 follow-ups) run on `main`: do not
  edit plane, M3C2 or flatness code. Edits to shared files (`FILTERS`,
  `commands.rs`, `app.rs` `DialogKind`, `results_panel.rs`,
  `charts_window.rs`, `scene.rs`, `scene_file.rs`, snapshots, design docs,
  manual) are append-only where possible: new arms and fields go last.

## Review Focus

- A cloud with a building whose interior has no ground points (roof only
  from the air): the cloth bridges under the roof and the roof is not
  ground. Test in Task 2 (`ground_scene_error_under_5_percent`).
- A cloth cell so small the grid passes 16 M nodes: refused with the
  smallest cell that fits, no allocation. Test in Task 1
  (`cloth_refuses_more_than_16m_cells`).
- Hidden classes and the clip box: ineligible points neither shape the
  cloth nor become ground. Test in Task 2 (`ineligible_points_are_ignored`).
- A scene saved with a ground model and reopened elsewhere: the raster is in
  the edits folder and loads. Test in Task 3 (`ground_model_survives_save`).
- Cancel during the raster pass: `Error::Cancelled`, no ground model. Test in
  Task 2 (`cancel_stops_the_ground_filter`) and Task 4 (job cancelled → no
  `scene.ground`).

---

### Task 1: Terrain raster and cloth

**Files:**
- Create: `crates/cirrus-core/src/ground.rs` (`pub mod ground;` in `lib.rs`)
- Create: `crates/cirrus-core/tests/ground.rs`

**Interfaces:**
- Consumes: `Octree`, `NodeData`, `m3c2::core_level`, `CancelToken`, `Error`.
- Produces:
  ```rust
  // cirrus_core::ground
  pub const MAX_CELLS: u64 = 16_000_000;
  #[derive(Clone, Debug, PartialEq)]
  pub struct Terrain { pub origin: [f64; 2], pub cell: f64, pub cols: usize, pub rows: usize, pub z: Vec<f32> }
  impl Terrain {
      /// Bilinear height at (x, y); None outside the grid; exact at nodes.
      pub fn height(&self, x: f64, y: f64) -> Option<f64>;
      pub fn write(&self, path: &Path) -> Result<()>;
      pub fn read(path: &Path) -> Result<Terrain>;
  }
  #[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
  pub struct ClothStats {
      pub cols: usize, pub rows: usize, pub iterations: u32,
      pub level: u32, pub level_spacing: f64,
      pub sample_points: u64, pub sample_ground: u64,
      pub residuals: Vec<u64>,          // 48 bins, Global Constraints
      pub raster_seconds: f64, pub cloth_seconds: f64,
  }
  type Eligible<'a> = &'a (dyn Fn(&str, &NodeData) -> Vec<bool> + Sync);
  pub fn cloth(octree: &Octree, rigidness: u32, cell: f64, max_distance: f64,
               eligible: Eligible, cancel: &CancelToken,
               progress: &(dyn Fn(u64, u64) + Sync)) -> Result<(Terrain, ClothStats)>;
  ```
  `cloth`'s progress counts sample points of the total point count of nodes
  of depth `<= L`. Residuals and `sample_ground` come from a second read of
  the same nodes after the cloth settles (nothing is kept between passes).

- [ ] **Step 1: Write the failing tests**
  - In-module: `height_is_bilinear_and_none_outside` (2×2 grid z = 0, 1, 2,
    3 → centre 1.5, node values exact, x just past the last node → None);
    `raster_file_round_trips` (write, read, equal).
  - `tests/ground.rs`, using `common::synth::octree` on a jittered 0.1 m
    grid over `[0, 40]²`:
    - `cloth_settles_on_a_flat_plane`: z = 5 ± 0.005 noise, rigidness 3,
      cell 0.5 → every terrain node within 0.02 of 5, `iterations < 500`.
    - `cloth_follows_a_tilted_plane`: z = 0.1·x, rigidness 1, cell 0.5 →
      every node at least 2 cells from the edge within 0.05 of `0.1·x`.
    - `cloth_refuses_more_than_16m_cells`: the flat plane with cell 0.005 →
      `Error::Invalid` whose message contains `16 M` and `0.01 m`.
- [ ] **Step 2: Run** `cargo test -p cirrus-core --test ground` — expected FAIL.
- [ ] **Step 3: Implement** per Interfaces and Global Constraints.
- [ ] **Step 4: Run** the gate — expected PASS.
- [ ] **Step 5: Commit** `feat: add the terrain raster and cloth simulation` (PROGRESS row 1).

### Task 2: Ground filter and the synthetic terrain scene

**Files:**
- Modify: `crates/cirrus-core/src/ground.rs`, `crates/cirrus-core/src/edits/filter.rs`
  (variant, ranges, `is_valid`, `name`, `run_filter` arm),
  `crates/cirrus-core/src/edits/filter_info.rs` (`GROUND` info, `ZHANG_2016`,
  `FILTERS: [&FilterInfo; 4]`, `filter_info`, `default_filter` arm 3)
- Modify: `crates/cirrus-core/tests/common/synth.rs` (generator),
  `crates/cirrus-core/tests/ground.rs`

**Interfaces:**
- Consumes: Task 1.
- Produces:
  ```rust
  // cirrus_core::edits
  FilterSpec::Ground { rigidness: u32, cell: f64, max_distance: f64 } // last variant
  pub const RIGIDNESS_RANGE: RangeInclusive<u32> = 1..=3;
  pub const CELL_RANGE: RangeInclusive<f64> = 0.05..=5.0;
  pub const MAX_DISTANCE_RANGE: RangeInclusive<f64> = 0.01..=2.0;
  // name() "Ground"; default_filter(3, _) = Ground { 2, 0.5, 0.2 }
  // cirrus_core::ground
  pub fn ground_members(octree: &Octree, terrain: &Terrain, max_distance: f64,
                        eligible: Eligible, cancel: &CancelToken,
                        progress: &(dyn Fn(u64, u64) + Sync)) -> Result<Members>;
  // tests/common/synth.rs
  pub fn terrain_z(x: f64, y: f64) -> f64; // 0.8·sin(x/18)·cos(y/23) + 0.03·x
  /// 100 × 100 m from (0, 0): terrain (60 % of n, uniform), two box
  /// buildings 12 × 16 m (flat roof at +6 m; pitched roof +5 to +8 m) with
  /// walls and roof but no ground under them, five trees (trunk 0.3 m wide
  /// to +2 m, Gaussian crown σ 1.5 m at +5 m); noise 0.01 m.
  pub fn ground_scene(n: usize, seed: u64) -> Vec<Vec3>;
  ```
- `GROUND` `FilterInfo`: name `Ground (cloth simulation)`; three parameters
  `Terrain` (unit "", help names Flat, Gentle slope, Steep), `Cloth cell`
  (m), `Max distance` (m); citation W. Zhang, J. Qi, P. Wan, H. Wang, D. Xie,
  X. Wang, G. Yan, "An Easy-to-Use Airborne LiDAR Data Filtering Method Based
  on Cloth Simulation", Remote Sensing 8(6), 501, 2016,
  https://doi.org/10.3390/rs8060501. `removes`/`misses` text: selects the
  bare ground; misses ground under dense low vegetation and keeps low
  objects within the max distance (kerbs, low walls).

- [ ] **Step 1: Write the failing tests** (`tests/ground.rs`, helpers as
  `tests/edit_filters.rs`)
  - `ground_scene_error_under_5_percent`: `ground_scene(400_000, 7)`, spacing
    0.05, default Ground through `run_filter` → truth "ground" is
    `|z − terrain_z(x, y)| < 0.05` on the octree's global coordinates; total
    error `(false ground + missed ground) / points < 0.05`; no roof point
    (z more than 4 m over `terrain_z`) selected.
  - `ground_results_do_not_depend_on_tile_size`: `TILE_POINTS` vs 50_000 →
    same members.
  - `ineligible_points_are_ignored`: eligible = points with x < 50 → no hit
    with x ≥ 50, and hits with x < 50 match a run on a cloud cut at x = 50
    within 0.5 % of points.
  - `cancel_stops_the_ground_filter`: pre-cancelled token → `Error::Cancelled`.
  - `bad_parameters_are_rejected`: extend with rigidness 0 and cell 0.01.
  - Existing `filter_info` tests now cover four filters (`every_filter_has_a_record`,
    `defaults_are_valid`, the parameter count check).
- [ ] **Step 2: Run** `cargo test -p cirrus-core --test ground --test edit_filters` — expected FAIL.
- [ ] **Step 3: Implement** the variant, `ground_members` and the generator.
  `run_filter`'s arm: `cloth(...)` then `ground_members(...)`, progress
  mapped over both passes.
- [ ] **Step 4: Run** the gate — expected PASS. Record the measured total
  error in the PROGRESS row note.
- [ ] **Step 5: Commit** `feat: find ground with the cloth simulation filter`.

### Task 3: Ground model record, scene file, Results row and report

**Files:**
- Create: `crates/cirrus-app/src/ground.rs` (`mod ground;` in `lib.rs`/`main.rs`
  as the other app modules)
- Modify: `crates/cirrus-app/src/scene.rs` (`pub ground: Option<GroundModel>`,
  last field), `crates/cirrus-app/src/scene_file.rs` (`#[serde(default)]
  ground`, `save_to` copy + relocate + keep `ground.raster`, `open_from`
  resolves the path), `crates/cirrus-app/src/app/results_panel.rs`
  (`ResultRow::Ground`, last), `crates/cirrus-app/src/app/charts_window.rs`,
  `crates/cirrus-app/src/app.rs` (`DialogKind::GroundReport`, picker arm,
  `save_ground_report`)

**Interfaces:**
- Consumes: `ground::{Terrain, ClothStats}`, `FilterSpec::Ground`,
  `report::{OperationReport, Chart, Table}`.
- Produces:
  ```rust
  // cirrus_app::ground
  #[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
  pub struct GroundModel {
      pub created: i64,               // unix ms, as other records
      pub cloud: u64,                 // persistent cloud id (as Analysis.shown)
      pub cloud_name: String,
      pub local_to_world: [[f64; 4]; 4],
      pub spec: FilterSpec,           // always FilterSpec::Ground
      pub stats: ClothStats,
      pub path: String,               // raster file
  }
  impl GroundModel {
      pub fn row_text(&self) -> (String, String);   // Global Constraints copy
      pub fn chart(&self) -> Chart;                 // residual histogram
      pub fn report(&self) -> OperationReport;
  }
  ```

- [ ] **Step 1: Write the failing tests**
  - `ground.rs`: `row_text_reads_cell_and_share` (cell 0.5, 610 of 1000
    sample ground, 812 × 640, 37 iterations → `("Ground model · cell 0.50 m
    · 61 % ground", "cloth 812 × 640, 37 iterations")`);
    `report_has_tables_and_chart` (file names include `statistics.csv`,
    `timings.csv`, `residuals.csv` and one `.svg`).
  - `scene_file.rs`: `ground_model_survives_save` (save a scene with a
    ground model whose raster is in a temp dir → `ground.raster` in the
    edits folder, reopened path points there and `Terrain::read` succeeds);
    an old scene file without `ground` loads with `None`; a second save
    does not prune `ground.raster`.
  - `results_panel.rs`: rows include `ResultRow::Ground` once when
    `scene.ground` is set, sorted by `created`.
- [ ] **Step 2: Run** `cargo test -p cirrus-app ground` — expected FAIL.
- [ ] **Step 3: Implement.** Row context menu as the Georeference arm (Show
  chart, Export report…); `shown_charts` gets the Ground arm.
- [ ] **Step 4: Run** the gate — expected PASS.
- [ ] **Step 5: Commit** `feat: keep the ground model in the scene and Results`.

### Task 4: Ground in the filter dialog and the ground model job

**Files:**
- Modify: `crates/cirrus-app/src/app/filter_dialog.rs` (Ground parameter
  rows: Terrain combo `Flat`/`Gentle slope`/`Steep`, `Cloth cell` and
  `Max distance` drag values in m; primary `Find ground` for kind 3; no
  spacing Reset line for kind 3; footer secondary `Export report…` when
  `scene.ground` is set)
- Modify: `crates/cirrus-app/src/app.rs` (`start_ground_model`,
  `poll_ground_model`, per-frame poll beside `poll_c2c_job`),
  `crates/cirrus-app/src/commands.rs` (icon arm for `Filter(3)` if the match
  is not already a catch-all)

**Interfaces:**
- Consumes: Tasks 1–3; `FileJob::spawn` and the `start_c2c`/`poll_c2c_job`
  pattern; `edits::eligible_mask` for the cloud's visible classes and clips.
- Produces: `fn start_ground_model(&mut self, spec: FilterSpec)` on
  `CirrusApp` — called with the dialog's run, after `self.select(op,
  replace)`; job name `Ground model · <cloud>`; on success writes the raster
  to the temp path, sets `scene.ground` (replacing any), marks the scene
  dirty, sets the job message; on error shows the message (the 16 M refusal
  text) in `edit_tool.message`; on cancel leaves `scene.ground` unchanged.

- [ ] **Step 1: Write the failing tests** (in-module, kittest as
  `filter_dialog_footer`)
  - `ground_dialog_shows_terrain_and_find_ground`: kind 3 → labels
    `Terrain`, `Gentle slope`, `Cloth cell`, `Max distance`, `Find ground`.
  - `ground_dialog_offers_report_with_a_model`: with `scene.ground` set →
    `Export report…` present; without → absent.
  - `ground_job_sets_the_model`: run the job body synchronously on
    `ground_scene(20_000, 1)` → `scene.ground.is_some()`, raster file exists;
    a pre-cancelled run leaves it `None`.
- [ ] **Step 2: Run** `cargo test -p cirrus-app filter_dialog ground` — expected FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run** the gate — expected PASS.
- [ ] **Step 5: Commit** `feat: add Ground to the Filters menu`.

### Task 5: Bench and the 10 M accuracy fixture

**Files:**
- Create: `crates/cirrus-core/benches/ground.rs`; Modify:
  `crates/cirrus-core/Cargo.toml` (`[[bench]] name = "ground"`, last),
  `crates/cirrus-core/tests/ground.rs`

- [ ] **Step 1:** Bench as `benches/c2c.rs`: group `ground`, cases `1m` and
  `10m` of `ground_scene`, spacing 0.05, `Throughput::Elements(n)`,
  `sample_size(10)`, measuring `run_filter` with the default Ground spec.
- [ ] **Step 2:** `#[ignore]` test `ground_10m_meets_accuracy`:
  `ground_scene(10_000_000, 3)` → total error under 5 %; print seconds and
  points per second.
- [ ] **Step 3: Run** `cargo bench -p cirrus-core --bench ground` and
  `cargo test -p cirrus-core --test ground -- --ignored`; record the 10m
  throughput against the 30 M pts/s target and the error in the PROGRESS
  row note.
- [ ] **Step 4: Run** the gate — expected PASS.
- [ ] **Step 5: Commit** `perf: bench the ground filter`.

### Task 6: Design system, manual and snapshot

**Files:**
- Modify: `docs/design/design-system.md` (Filters menu row §7, filter dialog
  row §10, Results row), `docs/design/divergences.md` (rulings R1–R5 as
  divergences from the spec), `docs/site/src/tools/filters.md` (Ground
  section: what it selects, the three parameters, the ground model),
  `docs/site/src/results.md` (Ground model row)
- Modify: `crates/cirrus-app/tests/ui_snapshots.rs` or the dialog module:
  new `#[ignore]` snapshot `ground_dialog`

- [ ] **Step 1:** Write the docs, append-only where a list exists.
- [ ] **Step 2:** `UPDATE_SNAPSHOTS=1 cargo test -p cirrus-app -- --ignored ground_dialog`;
  regenerate menu snapshots that now show the fourth filter only if they fail.
- [ ] **Step 3: Run** the gate — expected PASS.
- [ ] **Step 4: Commit** `docs: describe the ground filter`.
