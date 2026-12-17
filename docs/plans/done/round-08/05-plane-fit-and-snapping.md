# Plan 05 — Plane fit and snapping

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Analyse > Flatness and verticality fits a least-squares plane to the
pending selection in two streamed passes and reports kind (wall or floor),
tilt, lean or fall with its direction, residual statistics and the worst
straightedge gap, in an Inspector section, a Results row with charts and a
report, and a "Distance to plane" field shown by Colour by deviation. The
Measure tool gains Snap to: Nearest point | Plane | Plane intersection, which
fits planes locally at the pick and moves the endpoint to the plane, the edge
of two planes or the corner of three.

**Architecture:** A new core module, `cirrus_core::plane`, holds the plane
primitives (`PlaneSums`, `fit_points`, `orient_plane`, `straightedge`) built
on `register::linalg::sym_eigen`, and the streamed selection pass
(`flatness`: pass 1 sums over the selected points of each node in
`Members::nodes()`, pass 2 residuals, statistics, a sparse in-plane raster
and the field values). A second core module, `cirrus_core::snap`, gathers
loaded-node points around a pick (`gather`) and runs RANSAC plus PCA refits
for one to three planes (`snap`). The app gets a pure module,
`cirrus_app::flatness_job` (params, work, run, records, charts, report,
azimuth text), a dialog-less app module `app/flatness.rs` (start, poll,
Inspector section) and `app/snapping.rs` (snap an endpoint, guides flash).
Results come back through plan 01's `Scene::add_run` and `show_field`; the
C2C job (`c2c_job.rs`, `c2c_dialog.rs`) is the template and is not changed
beyond one-line dispatch hooks in the last code task.

**Tech Stack:** Rust, rayon, egui 0.33.3, egui_kittest, serde, serde_json.

**Spec:** [analyse.md](../../../specs/done/round-08/analyse.md) sections 8, 10, 13
(Analyse menu, Measure options bar, Results), 14 (Flatness and Plane
snapping rows), 15 decisions 12–15, 18 and 24, 16 (plane fit, straightedge,
three-plane corner, generator) and 18 item 5. Builds on plans 01 and 02
(merged); plan 04 (M3C2) runs in parallel on main.

## Global Constraints

- No new dependency. Scene file stays version 4; new record fields are
  `#[serde(default)]`.
- Do not change M3C2 or C2C logic. Shared files (`commands.rs` Analyse menu,
  `results_panel.rs`, `charts_window.rs`, `c2c_dialog.rs`
  `save_analysis_report`, snapshots, `PROGRESS.md`) are touched additively
  and only in Tasks 7 and 8.
- Fit (spec 8): world coordinates through `local_to_world`; PCA of all
  selected points, smallest-eigenvalue vector `n`; residual `r = n · (p − c)`.
  Kind: wall when `|n_z| < sin 45°`, else floor. Orientation (decision 14):
  floor `n_z >= 0`; wall `n · (eye − c) >= 0`, `eye` = `scene.camera.origin()`
  when the command runs.
- Tilt: wall `asin |n_z|` from vertical, floor `acos |n_z|` from level.
  Offset (wall) or fall (floor) `= span × tan(tilt)`; wall span = world z
  extent of the selection, floor span = extent along the largest-spread
  in-plane axis. Direction: wall leans towards `−n_z · (n_x, n_y)`, floor
  falls towards `(n_x, n_y)`, both normalised; none when the horizontal part
  is below `1e-12`.
- Azimuths (decision 15): clockwise from +Y towards +X; `N 32° E` style when
  `scene.georeference` is Some, else `32° from +Y`. Whole degrees.
- Flatness: RMS, p95 and max of `|r|`, signed min and max. Straightedge
  (decisions 12, 13): length default `2.0` m, editable; no grading.
- Snapping (spec 10, decision 18): radius default `0.25` m; RANSAC max
  distance `2 × spacing` with `spacing = sqrt(π r² / n)`; planes meet at
  `>= 20°` (`|n_i · n_j| <= cos 20°`); a snapped endpoint stores its
  position in the picked cloud's local frame (decision 24).
- Copy, exactly: menu item `Flatness and verticality` (icon `icons::LEVEL`)
  in `Analyse` after `Cloud-to-cloud distance…`; disabled hovers
  `Select points first`, `Wait for the selection to finish`,
  `A plane fit is running`. Job name `Plane fit · <cloud>`, message
  `<done> of <total> points`; ends `Plane fit done: RMS 2.1 mm, tilt 0.43° from vertical.`,
  `Plane fit cancelled.`, `Plane fit failed: <error>`.
- Records: run `kind` `Flatness`, `title` `Flatness · <cloud> · Wall` (or
  `Floor`), `metric` `RMS 2.1 mm · tilt 0.43°`; field `name`
  `Distance to plane`, `unit` `m`, coverage `Selection`, reference None,
  clamp `±3 × RMS` (at least `±0.001`), `note` `+ towards the camera` (wall)
  or `+ up` (floor).
- Charts: `Residuals` (x `Residual (mm)`, y `Points`, one `Kind::Step`
  series of 64 bins over the clamp, `y_from_zero`), `Profile` (x
  `Height (m)` for walls, `Along (m)` for floors, y `Mean residual (mm)`,
  one `Kind::Line` series, one point per raster line).
- Report: title `Flatness and verticality · <cloud>`; metadata Cloud,
  Points, Kind, Side (`+ towards the camera` / `+ up`), Straightedge; tables
  `fit` (`statistic`, `value`), `timings` (`phase`, `seconds`), `histogram`
  (`bin_low_mm`, `bin_high_mm`, `points`), `profile` (`position_m`,
  `mean_residual_mm`); both charts.
- Snap copy: options bar `Snap to` combo `Nearest point` | `Plane` |
  `Plane intersection`, then `Radius` (m) when not Nearest point. Failures,
  shown in the status line as `<reason> · kept the nearest point`:
  `Snap: too few points near the pick`, `Snap: no plane near the pick`,
  `Snap: only one plane near the pick`, `Snap: planes too close to parallel`,
  `Snap: result outside the snap radius`. Inspector kinds: `on a plane`,
  `edge of 2 planes`, `corner of 3 planes`, `nearest point`.
- Each task commit updates `docs/plans/done/round-08/PROGRESS.md`; task N's Commit
  cell is filled in task N+1's commit, task 8's in a final docs commit.
  Messages end with `Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>`.
- Gate: `cargo fmt --all --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace`.

## Review Focus

- A cloud far from the origin (world coordinates near 1e6 m): naive `Σ p pᵀ`
  loses the tilt. Expected: tilt within 0.01° with the wall moved by
  `[500_000, 4_000_000, 100]`. Test in Task 1.
- The same wall fitted from its other side: residual signs flip, tilt and RMS
  do not; the report says which side is positive. Test in Task 2.
- A selection with holes (a window in a wall): straightedge windows across
  the hole never report the hole as a gap. Test in Task 1 (NaN cells).
- A pick on a plain wall in Plane intersection mode: no edge exists; the
  endpoint stays the picked point and the status says why. Test in Task 3
  and Task 6.
- A snapped corner, then the cloud moves: the endpoint follows the cloud,
  and the scene file round trip keeps its snap kind. Test in Task 6.

---

### Task 1: Plane primitives and the straightedge

**Files:**
- Create: `crates/cirrus-core/src/plane.rs` (`pub mod plane;` in `lib.rs`)

**Interfaces:**
- Consumes: `register::linalg::sym_eigen`.
- Produces:
  ```rust
  // cirrus_core::plane
  pub type Vec3 = [f64; 3];
  #[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
  pub struct Plane {
      pub centre: Vec3,
      /// Unit, unoriented.
      pub normal: Vec3,
      /// In-plane unit axes, largest spread first.
      pub axes: [Vec3; 2],
      /// Variances along `axes`.
      pub spread: [f64; 2],
      /// sqrt of the smallest eigenvalue: RMS of the residuals.
      pub rms: f64,
      pub count: u64,
  }
  /// Sums relative to the first point added (large world coordinates).
  #[derive(Clone, Debug, Default)]
  pub struct PlaneSums { /* origin, count, Σd, Σd dᵀ, z min/max */ }
  impl PlaneSums {
      pub fn add(&mut self, p: Vec3);
      /// None below 3 points or with zero in-plane spread (collinear).
      pub fn fit(&self) -> Option<Plane>;
      /// World z extent of the points added.
      pub fn z_range(&self) -> [f64; 2];
  }
  pub fn fit_points(points: &[Vec3]) -> Option<Plane>;
  /// (oriented normal, wall): wall when |n_z| < sin 45°; floor n_z >= 0;
  /// wall n · (eye − centre) >= 0.
  pub fn orient_plane(normal: Vec3, centre: Vec3, eye: Vec3) -> (Vec3, bool);
  /// Worst gap and window count of one profile (NaN = empty cell). Each
  /// window of `window` cells sliding one cell at a time with at least 2
  /// valued cells counts; its line is the edge of the valued cells' upper
  /// hull spanning the window centre; gap = max(line − value) over valued cells.
  pub fn straightedge(profile: &[f64], window: usize) -> (f64, u64);
  ```

- [ ] **Step 1: Write the failing tests** (in-module, inline point generation)
  - `fit_recovers_a_tilted_plane`: points on a 3 × 3 m grid (0.05 m) of the
    plane through `[1, 2, 3]` with normal `[sin 0.5°, 0, cos 0.5°]` → normal
    parallel within `1e-9`, `rms < 1e-9`, `count` = points, `axes[0]` and
    `axes[1]` orthogonal to the normal.
  - `fit_far_from_origin` (Review Focus): the same points plus
    `[500_000, 4_000_000, 100]` → tilt `acos |n_z|` within `0.01°` of 0.5°.
  - `fit_rejects_degenerate`: 2 points → None; 100 collinear points → None.
  - `orient_plane_rules`: `[0,0,-1]` → `([0,0,1], false)`; `[1,0,0]` with
    centre origin and eye `[-5,0,0]` → `([-1,0,0], true)`; `[0.70,0,0.71]`
    (normalised, `|n_z| > sin 45°`) → floor.
  - `straightedge_reads_a_dip`: 100 cells of 0 with cells 40..=49 at
    `−0.003`, window 20 → gap within `1e-12` of 0.003, windows 81.
  - `straightedge_rests_on_a_slope`: cells `0.001 × i` → gap `< 1e-12`.
  - `straightedge_skips_holes` (Review Focus): cells 40..=49 NaN, others 0 →
    gap 0, windows 81; all NaN → `(0.0, 0)`.
- [ ] **Step 2: Run** `cargo test -p cirrus-core plane::` — expected FAIL (no module).
- [ ] **Step 3: Implement** per Interfaces; covariance → `sym_eigen(&cov, 3)`,
  eigenvector 0 = normal, 2 and 1 = `axes`.
- [ ] **Step 4: Run** the gate — expected PASS.
- [ ] **Step 5: Commit** `feat: add plane fit primitives and the straightedge` (PROGRESS row 1).

### Task 2: Flatness over a selection, streamed

**Files:**
- Modify: `crates/cirrus-core/src/plane.rs`
- Modify: `crates/cirrus-core/tests/common/synth.rs` (`patch`)
- Create: `crates/cirrus-core/tests/plane.rs` (`mod common;`)

**Interfaces:**
- Consumes: Task 1; `c2c::C2cCloud`; `edits::Members`; `register::linalg::transform_point`.
- Produces:
  ```rust
  #[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
  pub struct Flatness {
      pub points: u64,
      pub plane: Plane,          // normal oriented
      pub wall: bool,
      pub tilt: f64,             // radians
      pub span: f64,             // metres
      pub offset: f64,           // span × tan(tilt)
      pub direction: Option<[f64; 2]>,
      pub rms: f64, pub p95: f64, pub max_abs: f64, pub min: f64, pub max: f64,
      pub straightedge: f64, pub gap: f64, pub windows: u64, pub step: f64,
      pub bins: Vec<u64>,        // 64 over [-range, range]
      pub range: f64,            // max(3 × rms, 0.001)
      pub profile: Vec<[f64; 2]>, // (position m, mean residual m)
      pub seconds: [f64; 3],     // sums, residuals, straightedge
  }
  /// Name → id of the named nodes; walks from the root into name prefixes.
  pub(crate) fn node_ids(octree: &Octree, names: &[&str]) -> Result<Vec<(String, NodeId)>>;
  /// Pass 1: PlaneSums over the selected points of each node of `keep`
  /// (read node by node). Pass 2: residuals; `write` gets runs of consecutive
  /// selected indices per node; statistics; sparse raster (mean residual
  /// per cell). `progress` counts pass 1 then pass 2 points (2 × total).
  pub fn flatness(cloud: &C2cCloud, keep: &Members, eye: Vec3, straightedge: f64,
                  cancel: &CancelToken, progress: &(dyn Fn(u64) + Sync),
                  write: &mut dyn FnMut(&str, u32, &[f32]) -> Result<()>) -> Result<Flatness>;
  ```
  Raster: axes walls `u = normalize(Z × n)`, `v = n × u`; floors `u =
  axes[0]`, `v = n × u`. Step = max(finest selected node spacing
  `metadata().spacing / 2^(name.len() − 1)`, `straightedge / 200`,
  `sqrt(12·spread[0] · 12·spread[1] / 1e6)`). Straightedge over every row
  (along u) and column (along v), window `round(straightedge / step)`.
  Profile per v line (walls, position = world z of the line centre) or u
  line (floors). p95 from 4,096 `|r|` bins over `[0, 8 × rms]`, the top bin
  absorbing larger values. Errors: `Error::Invalid("plane fit needs at least 3 non-collinear points")`, `Error::Cancelled`.
- Generator (`tests/common/synth.rs`):
  ```rust
  /// centre + a·u + b·v, a ∈ [−width/2, width/2], b ∈ [−height/2, height/2]
  /// on a `spacing` grid, jittered by Gaussian `noise` along u × v.
  pub fn patch(centre: Vec3, u: Vec3, v: Vec3, width: f64, height: f64, spacing: f64, noise: f64, seed: u64) -> Vec<Vec3>;
  ```

- [ ] **Step 1: Write the failing tests** (`tests/plane.rs`; helper
  `all(octree) -> Members` inserting every index of every node; local to
  world = translation by `metadata().offset`)
  - `wall_tilt_lean_and_rms`: `patch([0,0,1.5], X, v, 3, 3, 0.01, 0.002, 1)`
    with `v` = Z tilted 0.5° towards +Y, root spacing 0.2, eye `[0,10,1.5]`
    → `wall`, tilt within 0.01° of 0.5°, `rms` within 5 % of 0.002, `offset`
    within 1 mm of `3 × tan 0.5°`, `direction` within `1e-3` of `[0, 1]`,
    `normal[1] > 0`, `gap > 0`, `windows > 0`.
  - `other_side_flips_signs` (Review Focus): eye `[0,-10,1.5]` → normal
    negated, `min`/`max` swapped and negated within `1e-9`, tilt and rms equal.
  - `floor_level_and_fall`: `patch([3,2,0], X', Y, 6, 4, 0.02, 0, 2)` with
    `X'` = X tilted 0.2° downwards → `!wall`, `normal[2] > 0`, tilt within
    0.01° of 0.2°, `direction` within `1e-3` of `[1, 0]`, `gap < 1e-6`,
    `profile` x values ascending.
  - `writes_selected_points_only`: `keep` = every point of node `"r"` only
    → written keys are exactly `"r"`'s indices, each value within `1e-6` of
    `n · (p − c)`; `points` = that count.
  - `cancel_and_degenerate`: cancel set → `Err(Error::Cancelled)`; a keep of
    2 points → `Err(Error::Invalid(_))`.
- [ ] **Step 2: Run** `cargo test -p cirrus-core --test plane` — expected FAIL.
- [ ] **Step 3: Implement** per Interfaces. `ponytail:` comment on the
  straightedge: O(cells × window), capped by the step rule at 1 M cells and
  200 cells per window; a monotone-queue hull if it shows in timings.
- [ ] **Step 4: Run** the gate — expected PASS.
- [ ] **Step 5: Commit** `feat: stream flatness and verticality over a selection` (PROGRESS row 2, row 1 Commit cell).

### Task 3: Local plane snapping

**Files:**
- Create: `crates/cirrus-core/src/snap.rs` (`pub mod snap;` in `lib.rs`)
- Create: `crates/cirrus-core/tests/snap.rs` (`mod common;`)

**Interfaces:**
- Consumes: `plane::{fit_points, node_ids, Plane}`, `c2c::C2cCloud`,
  `register::linalg::{SplitMix64, transform_point, invert_similarity}`.
- Produces:
  ```rust
  // cirrus_core::snap
  #[derive(Clone, Copy, Debug, PartialEq, Eq)]
  pub enum SnapMode { Plane, Intersection }
  #[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
  #[serde(rename_all = "snake_case")]
  pub enum SnapKind { Plane, Edge, Corner }
  pub struct Snap { pub position: Vec3, pub kind: SnapKind, pub planes: Vec<Plane> }
  /// World points of `loaded` nodes of `cloud` within `radius` of `centre`
  /// (world); nodes whose box misses the sphere's box are not read.
  pub fn gather(cloud: &C2cCloud, loaded: &[String], centre: Vec3, radius: f64) -> Result<Vec<Vec3>>;
  /// Plane: one plane, `pick` projected. Intersection: up to 3 planes in
  /// turn on the points left; 2 → nearest point of their line, 3 → corner.
  /// Err holds the status copy (Global Constraints).
  pub fn snap(points: &[Vec3], pick: Vec3, mode: SnapMode, radius: f64) -> std::result::Result<Snap, String>;
  ```
  RANSAC: 256 samples, `SplitMix64(0x5eed)`, max distance `2 × spacing`; a
  plane needs `max(30, n / 20)` inliers (fewer than 30 points in all →
  too few points). Refit with `fit_points` on the inliers, then again on
  points within `3 × rms` of that fit. A third plane under 20° to either of
  the first two is dropped (edge only); a second under 20° to the first →
  `planes too close to parallel`. One plane in Intersection → `only one plane`.
  A result farther than `radius` from `pick` → `outside the snap radius`.

- [ ] **Step 1: Write the failing tests** (`tests/snap.rs`, `synth::patch`)
  - `corner_of_three_planes`: three 0.4 × 0.4 m patches on x = 0, y = 0,
    z = 0 in the positive octant, spacing 5 mm, noise 2 mm; pick = the
    sample point nearest `[0.02, 0.01, 0.015]`, radius 0.25, Intersection →
    kind `Corner`, position within 1 mm of the origin, 3 planes.
  - `edge_of_two_planes`: only x = 0 and y = 0 → `Edge`, position within
    1 mm of `[0, 0, pick.z]`.
  - `plane_projects_the_pick`: only z = 0, Plane, pick `[0.2, 0.2, 0.004]` →
    `Plane`, position within 1 mm of `[0.2, 0.2, 0]`.
  - `failures` (Review Focus): z = 0 only in Intersection →
    `Err("Snap: only one plane near the pick")`; 10 points →
    `Err("Snap: too few points near the pick")`; two patches at 10° →
    `Err("Snap: planes too close to parallel")`.
  - `gather_reads_loaded_nodes_in_the_ball`: octree of the corner points,
    root spacing 0.1; `loaded = ["r"]` → every result is a root point within
    radius; every node name → as many points as the brute-force ball count.
- [ ] **Step 2: Run** `cargo test -p cirrus-core --test snap` — expected FAIL.
- [ ] **Step 3: Implement** per Interfaces; corner by Cramer's rule on the
  three plane equations.
- [ ] **Step 4: Run** the gate — expected PASS.
- [ ] **Step 5: Commit** `feat: snap picks to local planes, edges and corners` (PROGRESS row 3, row 2 Commit cell).

### Task 4: The flatness job: run, records, charts, report

**Files:**
- Create: `crates/cirrus-app/src/flatness_job.rs` (`pub mod flatness_job;` in `lib.rs`)

**Interfaces:**
- Consumes: `cirrus_core::plane::{flatness, Flatness}`, `c2c_job::C2cSide`
  (reused as the cloud side), `cirrus_core::field::{FieldWriter, FieldHeader}`,
  `c2c_job::field_path` pattern, `report::{Chart, Table, OperationReport}`,
  `registration::mm`.
- Produces:
  ```rust
  // cirrus_app::flatness_job
  pub const KIND: &str = "Flatness";
  #[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
  pub struct FlatParams { pub cloud: u64, pub straightedge: f64, pub eye: [f64; 3] }
  pub struct FlatWork { pub params: FlatParams, pub cloud: C2cSide, pub keep: Arc<Members>, pub path: PathBuf, pub georeferenced: bool }
  impl FlatWork { pub fn total(&self) -> u64; } // 2 × keep.point_count()
  #[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
  pub struct FlatSummary { pub flatness: Flatness, pub georeferenced: bool, pub timings: Vec<(String, f64)> }
  /// Field file with the selected nodes only in its table; dropped on error.
  pub fn run(work: &FlatWork, cancel: &CancelToken, done: &AtomicU64) -> cirrus_core::Result<FlatSummary>;
  /// First free `<dir>/flat-<ms>.field`.
  pub fn field_path(dir: &Path, unix_ms: i64) -> PathBuf;
  pub fn records(work: &FlatWork, summary: &FlatSummary, created: i64) -> (AnalysisRun, FieldRecord);
  /// "32° from +Y" or, georeferenced, "N 32° E".
  pub fn azimuth_text(direction: [f64; 2], georeferenced: bool) -> String;
  /// Inspector and report lines: kind/tilt, offset/fall with direction,
  /// flatness, low/high, straightedge (Task 5 copy).
  pub fn lines(summary: &FlatSummary) -> Vec<String>;
  /// None unless kind "Flatness" with a summary that parses.
  pub fn charts(run: &AnalysisRun) -> Option<Vec<Chart>>;
  pub fn report(run: &AnalysisRun) -> Option<OperationReport>;
  ```

- [ ] **Step 1: Write the failing tests** (`flatness_job.rs`)
  - `azimuth_text_reads_bearings`: `[0,1]`,false → `0° from +Y`;
    `[1,1]/√2`,false → `45° from +Y`; `[-1,0]`,false → `270° from +Y`;
    georeferenced `[1,1]` → `N 45° E`, `[1,-1]` → `S 45° E`, `[-1,-1]` →
    `S 45° W`, `[-1,1]` → `N 45° W` (normalised inputs).
  - `run_writes_selected_nodes_only`: `lattice_cloud` of points on
    `z = 0.01 x` over a 2 × 2 m grid; keep = every point of `"r"` → the
    file's `values("r")` has `"r"`'s length, other nodes `None`;
    `flatness.points` = that count; no `.tmp` left; cancel set →
    `Err(Error::Cancelled)`, no file.
  - `records_name_the_run`: → kind `Flatness`, title
    `Flatness · cloud 1 · Floor`, metric `RMS 0.0 mm · tilt 0.57°`, field
    `Distance to plane`, unit `m`, clamp `[-0.001, 0.001]`, note `+ up`,
    coverage Selection, reference None, path without `\`; params round-trip.
  - `charts_and_report`: chart titles `["Residuals", "Profile"]`; profile x
    label `Along (m)`; `report(..)` files include `fit.csv`, `timings.csv`,
    `histogram.csv`, `profile.csv`; a run of kind `C2C` → None.
- [ ] **Step 2: Run** `cargo test -p cirrus-app -- flatness_job` — expected FAIL.
- [ ] **Step 3: Implement** per Interfaces and Global Constraints copy;
  `FieldWriter::create` gets `field_nodes(octree)` filtered to `keep.nodes()`.
- [ ] **Step 4: Run** the gate — expected PASS.
- [ ] **Step 5: Commit** `feat: run flatness into a field with its report` (PROGRESS row 4, row 3 Commit cell).

### Task 5: Flatness in the app: job and Inspector section

**Files:**
- Create: `crates/cirrus-app/src/app/flatness.rs`
- Modify: `crates/cirrus-app/src/app.rs` (`mod flatness;`; fields
  `flat_run: Option<flatness::FlatRun>`, `flat_straightedge: f64` = 2.0;
  `const FLAT_JOB: u64 = u64::MAX - 6;`; `poll_flat_job` beside
  `poll_c2c_job`; `cancel_job` arm)
- Modify: `crates/cirrus-app/src/app/panels.rs` (`inspector`: call
  `self.plane_fit_section(ui)` after the pending-selection block)

**Interfaces:**
- Consumes: Task 4.
- Produces:
  ```rust
  pub(super) struct FlatRun { pub job: FileJob<cirrus_core::Result<FlatSummary>>, pub cancel: CancelToken,
      pub done: Arc<AtomicU64>, pub work: Arc<FlatWork>, pub created: i64, pub replaces: Option<u64> }
  impl CirrusApp {
      /// The pending selection's work, or the disabled hover (Global Constraints).
      pub(super) fn flat_work(&self) -> Result<FlatWork, String>;
      pub(super) fn start_flat(&mut self, ctx: &egui::Context, work: FlatWork, replaces: Option<u64>);
      /// On Ok: add_run, remove `replaces`, select the run row, status line.
      pub(super) fn poll_flat_job(&mut self);
      /// Shown while the selected Results row is a Flatness run.
      pub(super) fn plane_fit_section(&mut self, ui: &mut egui::Ui);
  }
  ```
  Section copy: caps `Plane fit · 412,880 points`; then `lines(..)`:
  `Wall · tilt 0.43° from vertical` / `Floor · tilt 0.12° from level`;
  `Lean 24 mm over 3.20 m · leans 32° from +Y` / `Fall 8 mm over 6.00 m · falls N 32° E`
  (no `· …` part without a direction); `RMS 2.1 mm · p95 4.0 mm · max 7.9 mm`;
  `Low −6.0 mm · high +7.9 mm`; `Worst gap 4.2 mm · 1,204 windows`. Then
  `Straightedge` DragValue (m, `0.1..=100`), small INK_3 side note, button
  `Colour by deviation` (`scene.show_field` of the run's field). A committed
  straightedge change sets `flat_straightedge` and, when `flat_work()` is Ok
  on the same cloud, starts a rerun with `replaces: Some(run)`; otherwise
  the field's hover is the reason.

- [ ] **Step 1: Write the failing tests** (`app/flatness.rs`, kittest)
  - `flat_work_reasons`: no selection → `Err("Select points first")`.
  - `job_adds_a_run_and_selects_it`: `FlatWork` built by hand (lattice
    cloud on `z = 0.01 x`, keep = all of `"r"`, tempdir path); `start_flat`;
    frames until `flat_run` is None (10 s) → one run of kind `Flatness`,
    `results_selected == [ResultRow::Analysis(id)]`, status starts
    `Plane fit done: RMS 0.0 mm, tilt 0.57° from level`; the Inspector shows
    `Plane fit · ` and `Floor · tilt 0.57° from level`; click
    `Colour by deviation` → `analysis.shown[cloud]` is the run's field.
  - `cancelled_job_adds_nothing`: `flat_run` with a job returning
    `Err(Error::Cancelled)` → no run, no `FLAT_JOB` in `jobs`, message
    `Plane fit cancelled.`
  - `straightedge_change_needs_the_selection`: after a run, change the field to
    1.0 with no pending selection → hover `Select points first`, run kept.
- [ ] **Step 2: Run** `cargo test -p cirrus-app -- app::flatness` — expected FAIL.
- [ ] **Step 3: Implement** per Interfaces (C2C's `start_c2c`/`poll_c2c_job`
  as the template); `eye` = `self.scene.camera.origin()`.
- [ ] **Step 4: Run** the gate — expected PASS.
- [ ] **Step 5: Commit** `feat: show the plane fit in the Inspector` (PROGRESS row 5, row 4 Commit cell).

### Task 6: Snapping in the Measure tool

**Files:**
- Modify: `crates/cirrus-app/src/measurements.rs` (`MeasurementEndpoint.snap:
  Option<SnapKind>`; `MeasurementTool.snap: Option<SnapMode>` (None =
  Nearest point), `radius: f64` = 0.25, manual `Default`; `snap_text`)
- Modify: `crates/cirrus-app/src/scene_file.rs` (`EndpointDto`:
  `#[serde(default, skip_serializing_if = "Option::is_none")] pub snap: Option<SnapKind>`,
  both directions)
- Create: `crates/cirrus-app/src/app/snapping.rs`
- Modify: `crates/cirrus-app/src/app.rs` (`mod snapping;`; `measure_pick`
  passes the endpoint through `snap_endpoint`; field
  `snap_guides: Option<(Instant, Vec<[DVec3; 2]>)>`, passed to the viewport
  for 1 s with `request_repaint_after`; `test_endpoint` literal)
- Modify: `crates/cirrus-app/src/viewport.rs` (`show` gains
  `guides: &[[DVec3; 2]]`, drawn with `GUIDE_WIDTH`/`GUIDE`)
- Modify: `crates/cirrus-app/src/app/panels.rs` (Measure options bar:
  `Snap to` combo and `Radius`; Inspector measurement rows: `Snap: …` line)

**Interfaces:**
- Consumes: `cirrus_core::snap::{gather, snap, SnapKind, SnapMode}`,
  `c2c_job::C2cSide`, `Transform::world_to_local`.
- Produces:
  ```rust
  // measurements.rs
  /// "on a plane", "edge of 2 planes", "corner of 3 planes"; None → "nearest point".
  pub fn snap_text(kind: Option<SnapKind>) -> &'static str;
  // app/snapping.rs
  impl CirrusApp {
      /// Gathers from every visible open cloud (engine loaded nodes, or every
      /// node without an engine), snaps, and returns the endpoint moved into
      /// the picked cloud's local frame with `snap` set, plus the guides
      /// (per plane a square of half-size radius around its centre, and a
      /// cross at the result). On Err: the endpoint unchanged and
      /// `edit_tool.message` = `<reason> · kept the nearest point`.
      pub(super) fn snap_endpoint(&mut self, endpoint: MeasurementEndpoint) -> MeasurementEndpoint;
  }
  ```

- [ ] **Step 1: Write the failing tests**
  - snapping.rs `snapped_corner_follows_its_cloud` (Review Focus):
    `lattice_cloud` of three noise-free 0.4 m patches (5 mm) as Task 3;
    `measure.snap = Some(Intersection)`; endpoint of the point nearest
    `[0.02, 0.01, 0.015]` → `snap == Some(Corner)`, `world` within 1 mm of
    the origin; move the cloud +1 m in x → `world` within 1 mm of `[1,0,0]`.
  - snapping.rs `failed_snap_keeps_the_nearest_point`: a 3 × 3 lattice →
    endpoint unchanged, `snap` None, message
    `Snap: too few points near the pick · kept the nearest point`.
  - scene_file.rs `endpoint_snap_round_trips`: a Corner endpoint → saved and
    restored `snap == Some(Corner)`; an endpoint without snap serialises no
    `snap` key; JSON without it reads None.
  - panels.rs `measure_options_offer_snap`: Measure tool → `Snap to` shows
    `Nearest point`; choosing `Plane intersection` shows `Radius` with
    `0.250`; the Inspector row of a measurement with ends Corner and None
    reads `Snap: corner of 3 planes · nearest point`.
- [ ] **Step 2: Run** `cargo test -p cirrus-app -- snapped_corner failed_snap endpoint_snap measure_options` — expected FAIL.
- [ ] **Step 3: Implement** per Interfaces. `ponytail:` comment in
  `snap_endpoint`: runs on the pick event on the UI thread; a job if a pick
  exceeds 50 ms.
- [ ] **Step 4: Run** the gate — expected PASS.
- [ ] **Step 5: Commit** `feat: snap measure endpoints to planes, edges and corners` (PROGRESS row 6, row 5 Commit cell).

### Task 7: Analyse menu, Results row and Charts hooks

**Files:**
- Modify: `crates/cirrus-app/src/commands.rs` (`Command::FlatnessVerticality`,
  label, icon `icons::LEVEL`, appended to the `Analyse` items, index `46`,
  added to both shortcut lists; `analyse_menu_follows_filters` asserts
  `CloudToCloud` comes before `FlatnessVerticality` instead of the exact list)
- Modify: `crates/cirrus-app/src/app.rs` (`command_state` arm from
  `flat_work()`'s Err; `run_command` → `start_flat(ctx, work, None)`)
- Modify: `crates/cirrus-app/src/app/charts_window.rs`,
  `crates/cirrus-app/src/app/results_panel.rs`,
  `crates/cirrus-app/src/app/c2c_dialog.rs` (`save_analysis_report`): each
  `c2c_job::charts(run)` / `c2c_job::report(run)` call gains
  `.or_else(|| crate::flatness_job::charts(run))` / `report`
- Modify: `crates/cirrus-app/src/app/flatness.rs` (`Export report…` button
  in the section, opening `DialogKind::AnalysisReport { id }`; Charts open on
  a finished run as C2C does)

**Interfaces:**
- Consumes: Tasks 4 and 5.

- [ ] **Step 1: Write the failing tests**
  - commands.rs `analyse_menu_lists_flatness`: `Analyse` items contain
    `I(C::FlatnessVerticality)` after `I(C::CloudToCloud)`; label
    `Flatness and verticality`.
  - flatness.rs `command_disabled_without_selection`: `command_state`
    → `Err("Select points first")`.
  - results_panel.rs `flatness_row_menu_has_chart_and_report`: right-click a
    Flatness run row → `Show chart`, `Export report…`, `Colour by this`,
    `Remove`; `Show chart` lists `Residuals` and `Profile`.
  - flatness.rs `report_is_saved`: `save_analysis_report(id, tempdir)` →
    `fit.csv` exists.
- [ ] **Step 2: Run** `cargo test -p cirrus-app -- analyse_menu command_disabled_without flatness_row report_is_saved` — expected FAIL.
- [ ] **Step 3: Implement** per Files.
- [ ] **Step 4: Run** the gate — expected PASS.
- [ ] **Step 5: Commit** `feat: run flatness and verticality from the Analyse menu` (PROGRESS row 7, row 6 Commit cell).

### Task 8: Design system, manual, snapshots and owner check

**Files:**
- Modify: `docs/design/design-system.md` (§7 Analyse row gains the item;
  Inspector: Plane fit section; §16 Measure options bar: Snap to, Radius,
  GUIDE flash)
- Modify: `docs/design/divergences.md` (next free D rows: "Flatness and
  verticality" — no dialog, straightedge length in the Inspector, no
  grading; "Plane snapping" — radius hidden for Nearest point, settings not
  saved; ruling `revise design (agent, owner to confirm)`)
- Create: `docs/site/src/tools/flatness.md` (selection, wall or floor, side
  of positive, tilt and direction, statistics, straightedge, Colour by
  deviation, report); add it to `docs/site/src/SUMMARY.md`
- Modify: `docs/site/src/tools/measure.md` (Snap to, radius, fallbacks,
  snapped endpoints follow their cloud), `docs/site/src/results.md`
  (Flatness rows), `docs/README.md` (round 08 plan 05 row),
  `docs/plans/done/round-08/PROGRESS.md`
- Test: ignored snapshots `snapshot_plane_fit_inspector` (app/flatness.rs)
  and `snapshot_measure_snap_options` (panels.rs),
  `failed_pixel_count_threshold(300)`, PNGs in
  `crates/cirrus-app/tests/snapshots/`, copied to `docs/site/src/images/`

- [ ] **Step 1: Add** the snapshots and refresh them:
  `UPDATE_SNAPSHOTS=1 cargo test -p cirrus-app -- --ignored snapshot_plane_fit_inspector snapshot_measure_snap_options`;
  inspect them (section title, five lines, Straightedge field, button;
  combo and Radius).
- [ ] **Step 2: Edit** the docs.
- [ ] **Step 3: Gate** — expected PASS; then `cargo test --workspace -- --ignored`
  (known failures only; this machine has no hardware GPU).
- [ ] **Step 4: Commit** `docs: describe flatness and plane snapping` (PROGRESS row 8, row 7 Commit cell); then a final docs commit fills row 8.
- [ ] **Owner, real app:** select a wall of a real scan, run Flatness and
  verticality from both sides, check the Inspector lines, Colour by
  deviation, Charts, Export report…; select a floor and check the fall
  direction against the scene; in Measure, snap to a room corner and a wall
  edge, move the cloud, Save and reopen;
  `cargo run -p cirrus-app -- --open <scan> --screenshot .shots/flatness.png`;
  compare one wall's tilt and RMS with CloudCompare's plane fit, and a
  10 M point selection's report timings with the 2 s target (spec 14).
  Owed to the owner: this machine has no GPU.

## Rulings

See `PROGRESS.md`, "Plan 05 rulings".
