# Plan 06 — Planes, thinning and acceptance

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Analyse > Detect planes… finds planes with Efficient RANSAC
(Schnabel et al. 2007), measures each one's area on an in-plane occupancy
grid, draws its convex hull in `GUIDE`, lists it as a Results row, and turns
a clicked row or outline into a pending plane selection; Edit > Thin
overlaps… selects the points of a cloud that another, denser cloud already
covers; criterion benches time plane detection, thinning, flatness, snapping
and LAS export; the round closes with the spec 14 table measured on this
machine in `docs/round-08-acceptance/` and the laptop items owed.

**Architecture:** Two new core modules. `cirrus_core::planes` holds the
point-level detector (`detect`: localised minimal samples on the shared hash
grid, scoring by distance and normal angle, PCA refit by `plane::fit_points`,
largest connected component on an in-plane grid, convex hull and oriented
box) and the octree pass (`detect_planes`: sample level from
`m3c2::core_level`, scope filter, octree or PCA normals).
`cirrus_core::thin` streams the thinned cloud's tiles with a voxel margin
and counts each other cloud's points in the same world voxels, reading them
as `c2c` reads its reference. The app gets `planes_job.rs` and `thin_job.rs`
in the shape of `flatness_job.rs`: a run record whose params and summary
hold everything (planes in world coordinates plus the cloud's transform at
run time), a report, and a dialog plus job in `app/planes.rs` and
`app/thin_dialog.rs`. A clicked plane becomes `SelectOp::Add(Plane)` with a
new optional oriented box on `PlaneGeometry`; thinning's selection enters
the existing filter pipeline as `FilterSpec::Overlap`, whose hits the job
seeds instead of `run_filter` computing them.

**Tech Stack:** Rust, rayon, egui 0.33.3, egui_kittest, serde, serde_json,
criterion 0.7.

**Spec:** [analyse.md](../../../specs/done/round-08/analyse.md) sections 9, 11, 13
(Analyse and Edit menu items), 14, 15 decisions 16, 17, 19, 22 and 23, 16
(RANSAC room test, thinning test, scene round trip with plane runs) and 18
item 6. Builds on plans 01, 02, 04 and 05 (merged) and their rulings in
[PROGRESS.md](PROGRESS.md). Plan 03 (GPU C2C) stays deferred.

## Global Constraints

- No new dependency. Scene file stays version 4; new fields are
  `#[serde(default)]` (and `skip_serializing_if = "Option::is_none"` on
  `PlaneGeometry::bounds`), so scenes and `.layer` files saved before this
  plan load and re-save byte-identical.
- Plane parameters (spec 9): min area 1.0 m², max distance 0.010 m, normal
  tolerance 10°. Fixed seed `0x9a9e`, so a run repeats exactly.
- Sample (spec 9): points of the scope's nodes at depth `<= L`,
  `L = m3c2::core_level(octree, max_distance / 2 / scale)` (`scale` = length
  of the first column of `local_to_world`). Sample spacing `s` = median
  nearest-neighbour distance over at most 10,000 sample points taken at a
  fixed stride. Grid cell for components and area `g = 2·s`; min support
  `n_min = ceil(min_area / g²)`.
- Area = occupied cells of the largest 8-connected component × `g²`
  (decision 17). Hull: 2D convex hull (monotone chain) of that component's
  points in the plane's axes, vertices on the plane, counter-clockwise about
  the normal. Oriented box: axes `[plane.axes[0], plane.axes[1],
  plane.normal]`, extents of the component's points, half thickness = max
  distance.
- Tilt = angle between the normal and vertical folded to `[0°, 90°]`
  (0 level, 90 vertical). Azimuth: `flatness_job::azimuth_text` of the
  horizontal part of the normal oriented by `plane::orient_plane` towards the
  camera origin at command time; omitted when tilt `< 1°`.
- Thinning (spec 11, decision 19): world voxels `grid::key(world, voxel)`.
  A thinned point is selected when some other chosen cloud has more points
  in its voxel, or as many and comes earlier in scene order. Counts use
  every point of every cloud (no class, clip or layer filter).
- Copy, exactly:
  - Analyse menu: `Cloud-to-cloud distance…`, `M3C2 distance…`,
    `Flatness and verticality`, `Detect planes…` (icon `icons::POLYGON`;
    disabled hovers `Open a cloud first`, `A plane detection is running`).
  - Edit menu: `… New class from selection…`, separator, `Thin overlaps…`
    (icon `icons::INTERSECT`; disabled hovers `Open two clouds first`,
    `Overlap thinning is running`), separator, `Reset transform`, ….
  - Detect planes dialog: title `Detect planes`; rows `Cloud` (selected
    cloud's name), `Min area` (m², `1.00`), `Max distance` (m, `0.010`),
    `Normal tolerance` (°, `10`), `Applies to` (`Selection`, `Clip box`,
    `Visible part`; default `Selection` when the cloud has a complete
    pending selection, else `Visible part`); primary `Detect planes`,
    secondary `Cancel`. Primary disabled hovers: `Select a cloud first`,
    `Select points on <cloud> first`, `Wait for the selection to finish`,
    `Set a clip box first`, `Sizes must be positive`.
  - Planes job: name `Detect planes · <cloud>`, message `<n> %`; status
    `Planes done: 23 found.`, `Plane detection cancelled.`,
    `Plane detection failed: <error>`.
  - Planes run: kind `Planes`, title `Planes · <cloud>` + ` · Selection`,
    ` · Clip box` or ` · Visible part`, metric `23 found`. Plane row: title
    `Plane 3 · 12.40 m² · tilt 90.0°, 87° from +Y` (no azimuth part when
    tilt `< 1°`), metric `RMS 2.1 mm`.
  - Planes report: title `Detect planes · <cloud>`; metadata Cloud, Applies
    to, Min area, Max distance, Normal tolerance, Sample
    (`level 5, 4.7 mm spacing, 1,234,567 points`); tables `planes` (`plane`,
    `area_m2`, `tilt_deg`, `azimuth`, `rms_mm`, `inliers`, `cx`, `cy`, `cz`,
    `nx`, `ny`, `nz`; world metres) and `timings` (`read`, `normals`,
    `detect`, `total`, seconds). No chart.
  - Thin overlaps dialog: title `Thin overlaps`; rows `Thin` (selected
    cloud's name), `Against` (one checkbox per other open cloud, visible ones
    checked), `Voxel size` (mm, `{:.1}`, default the finest
    `metadata.level_spacing(metadata.hierarchy.depth) × scale` among the
    thinned and checked clouds); primary `Select overlaps`, secondary
    `Cancel`. Primary disabled hovers: `Select a cloud first`,
    `Choose another cloud to compare`, `Voxel size must be positive`.
  - Thin job: name `Thin overlaps · <cloud>`, message `<done> of <total>
    points`; status `Selected 18.2 M points in overlaps (31 %)` (count by
    `format_count`, share of the thinned cloud's points, `{:.0}`),
    `Overlap thinning cancelled.`, `Overlap thinning failed: <error>`.
  - Thin run: kind `Thin`, title `Thin overlaps · <cloud>`, metric
    `31 % selected`. Report: title `Thin overlaps · <cloud>`; metadata
    Thinned, Against (names joined by `, `), Voxel size; tables `counts`
    (`cloud`, `points_yielded`, one row per against cloud then `total`) and
    `timings` (`read`, `count`, `total`). A deleted thinning selection's
    class reads `Deleted — Overlap thinning #<id>`.
- Commands: `Command::DetectPlanes` variant index 48, `Command::ThinOverlaps`
  49; `keyed_lists_every_shortcut`'s count rises from 48 to 49 (Task 5) and
  50 (Task 7). Job keys in `app.rs`: `PLANES_JOB = u64::MAX - 7`,
  `THIN_JOB = u64::MAX - 8`; the opening-job filters in `app/panels.rs` and
  `app/states.rs` always compare against the lowest reserved key.
- Each task commit updates `docs/plans/done/round-08/PROGRESS.md`; task N's Commit
  cell is filled in task N+1's commit, task 9's in a final docs commit.
  Messages are Conventional Commits ending with
  `Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>`.
- Gate: `cargo fmt --all --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace`.
  Snapshots record headless: `UPDATE_SNAPSHOTS=1 cargo test -p cirrus-app snapshot -- --ignored`.
- This machine has no GPU and is not the RTX 4050 laptop: every number
  recorded here says so; laptop, 2B+ project and GPU rows are owed to the
  owner.

## Review Focus

- Two coplanar wall patches separated by a gap: two planes, each with only
  its own area, not one plane with the sum. Test in Task 1
  (`coplanar_patches_are_two_planes`).
- A scope holding less than the min area (only the 0.36 m² table): `Ok` with
  no planes, and the app adds a `0 found` run rather than an error. Tests in
  Task 2 (`small_scope_finds_nothing`) and Task 4 (`empty_run_reads_zero`).
- A plane selection must not reach the same plane beyond the detected patch
  (a second coplanar wall elsewhere). Test in Task 2
  (`plane_bounds_clip_the_selection`).
- The cloud moves after detection: outlines and plane selections follow it.
  Test in Task 4 (`outlines_follow_a_moved_cloud`).
- Thinning clouds one after another, in any order: every shared voxel keeps
  exactly one cloud. Test in Task 6 (`one_cloud_left_per_voxel`).

---

### Task 1: Point-level plane detection

**Files:**
- Create: `crates/cirrus-core/src/planes.rs` (`pub mod planes;` in `lib.rs`)
- Modify: `crates/cirrus-core/tests/common/synth.rs` (`room`)
- Create: `crates/cirrus-core/tests/planes.rs` (`mod common;`)

**Interfaces:**
- Consumes: `grid::{build_grid, around, key}`, `plane::{fit_points, Plane,
  Vec3}`, `register::linalg::SplitMix64`, `CancelToken`.
- Produces:
  ```rust
  // cirrus_core::planes
  #[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
  pub struct PlaneParams {
      pub min_area: f64,         // m²
      pub max_distance: f64,     // m
      pub normal_tolerance: f64, // radians
  }
  impl Default for PlaneParams { /* 1.0, 0.01, 10° */ }
  #[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
  pub struct DetectedPlane {
      pub plane: Plane,       // refit over the component; count = its points
      pub hull: Vec<Vec3>,    // on the plane, counter-clockwise about plane.normal
      pub box_centre: Vec3,   // box axes: plane.axes[0], plane.axes[1], plane.normal
      pub half: [f64; 3],     // half[2] = max_distance
      pub area: f64,          // m², occupied cells × g²
  }
  /// Efficient RANSAC for planes; `normals` unit, unoriented, one per point;
  /// `spacing` = sample spacing `s`. Planes in detection order.
  pub fn detect(points: &[Vec3], normals: &[Vec3], spacing: f64, p: &PlaneParams,
                cancel: &CancelToken, progress: &(dyn Fn(f64) + Sync))
      -> Result<Vec<DetectedPlane>>;
  // tests/common/synth.rs
  /// 6 × 4 × 2.5 m room (floor z 0, ceiling z 2.5, walls x 0, x 6, y 0, y 4)
  /// plus a 0.6 × 0.6 m table top at z 0.8 over [2, 2.6] × [1, 1.6], each a
  /// `patch` on a `spacing` grid with Gaussian `noise`; returns points and
  /// their exact unit normals.
  pub fn room(spacing: f64, noise: f64, seed: u64) -> (Vec<Vec3>, Vec<Vec3>);
  ```
- Algorithm (the tests do not fix it):
  1. Remaining set `R` = all indices. Seed grid of cell
     `max(sqrt(min_area) / 2, 4·s)` over the points.
  2. While `|R| >= n_min`: draw
     `T = ceil(ln 0.01 / ln(1 − n_min/|R|))` candidates, clamped to
     `[16, 4096]`, sequentially from one `SplitMix64(0x9a9e)`: a random point
     of `R`, two more from its seed cell (skip when the cell holds fewer than
     3 of `R`), the plane through them, rejected unless all three normals
     are within the tolerance of it.
  3. Score candidates in parallel on the subset `R[0], R[k], R[2k], …`
     (`k = ceil(|R| / 20_000)`): points within max distance whose normal is
     within the tolerance. Best score wins, ties to the earlier draw.
  4. Full inliers of the best over `R`, `fit_points`, inliers again against
     the refit; largest 8-connected component on the in-plane grid of cell
     `g`. If its area `< min_area`, stop. Else refit over the component,
     build hull and box, push, remove the component from `R`, report
     `progress(1 − |R| / n)`.
  5. Check `cancel` once per round and per scored batch.

- [ ] **Step 1: Write the failing tests** (`tests/planes.rs`)
  - `room_walls_found`: `room(0.02, 0.002, 1)`, `detect` with the exact
    normals, spacing 0.02, defaults → exactly 6 planes; each true face
    (floor, ceiling, four walls) matched by one plane whose normal is within
    0.5° of it, whose centre lies within 0.003 m of it, whose area is within
    10 % of 24, 24, 15, 15, 10, 10 m² (y-walls 15, x-walls 10) and whose RMS
    is in `[0.0015, 0.0025]`; every hull vertex lies within 0.05 m of its
    face's rectangle; no plane lies at z 0.8.
  - `coplanar_patches_are_two_planes` (Review Focus): two 2.0 × 1.5 m
    patches on x = 0 (y in `[0, 2]` and `[3, 5]`), spacing 0.02, noise
    0.002, normals `[1, 0, 0]` → exactly 2 planes, each area within 10 % of
    3.0 and each hull within its own patch grown by 0.05 m.
  - `runs_repeat`: two `room_walls_found` runs return equal vectors.
  - `table_alone_finds_nothing`: only the table points → `Ok(vec![])`.
  - `cancel_stops`: a set token → `Err(Error::Cancelled)`.
- [ ] **Step 2: Run** `cargo test -p cirrus-core --test planes` — expected FAIL (no module).
- [ ] **Step 3: Implement** per Interfaces and the algorithm.
- [ ] **Step 4: Run** the gate — expected PASS.
- [ ] **Step 5: Commit** `feat: detect planes with efficient RANSAC, area and hull` (PROGRESS row 1).

### Task 2: Planes over an octree, plane selection clipped to a box

**Files:**
- Modify: `crates/cirrus-core/src/planes.rs`
- Modify: `crates/cirrus-core/src/edits/layer.rs` (`PlaneGeometry::bounds`,
  `ClipFrame::oriented`)
- Modify: `crates/cirrus-core/src/edits/select.rs` (`in_plane` honours
  `bounds`)
- Modify: every `PlaneGeometry { .. }` literal (`bounds: None`; the compiler
  lists them: `app/clip_tool.rs`, `app/register_panel.rs`, `app.rs`, tests)
- Test: `crates/cirrus-core/tests/planes.rs`, `crates/cirrus-core/tests/edit_select.rs`

**Interfaces:**
- Consumes: Task 1; `m3c2::core_level`, `c2c::{C2cCloud, world_normal}`,
  `plane::node_ids`, `edits::filter::k_nearest`, `grid::build_grid`.
- Produces:
  ```rust
  // cirrus_core::planes
  #[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
  pub struct PlaneStats {
      pub level: u32, pub spacing: f64, pub sample: u64,
      pub read: f64, pub normals: f64, pub detect: f64, // seconds
  }
  /// Unoriented PCA normal over each point's `k` nearest (grid cell 2·spacing).
  pub fn pca_normals(points: &[Vec3], k: usize, spacing: f64) -> Vec<Vec3>;
  /// Samples nodes of `names` at depth <= L (Global Constraints) whose points
  /// `keep(node, index, local)` keeps, in world coordinates; normals from the
  /// octree (`world_normal`) when every sampled node has them, else
  /// `pca_normals(.., 16, ..)`; then `detect`. `progress`: reads 0–0.4,
  /// normals 0.4–0.5, detection 0.5–1.0.
  pub fn detect_planes(cloud: &C2cCloud, names: &[String],
                       keep: &(dyn Fn(&str, u32, Vec3) -> bool + Sync),
                       p: &PlaneParams, cancel: &CancelToken,
                       progress: &(dyn Fn(f64) + Sync))
      -> Result<(Vec<DetectedPlane>, PlaneStats)>;
  // cirrus_core::edits
  pub struct PlaneGeometry {
      /* point, normal, tolerance as before */
      /// Points must also lie in this box (same frame as `point`).
      #[serde(default, skip_serializing_if = "Option::is_none")]
      pub bounds: Option<ClipFrame>,
  }
  impl ClipFrame {
      /// Keeps points inside the box at `centre` with orthonormal `axes` and
      /// `half` extents.
      pub fn oriented(centre: [f64; 3], axes: [[f64; 3]; 3], half: [f64; 3]) -> Self;
  }
  ```

- [ ] **Step 1: Write the failing tests**
  - `octree_room_matches_points` (`tests/planes.rs`): `synth::octree` of
    `room(0.02, 0.002, 1)` points, identity-offset `C2cCloud` (as
    `benches/c2c.rs` builds it), every node name, keep all → the six faces
    as in `room_walls_found`; `stats.sample` equals the point count (L is
    the deepest depth) and `stats.spacing` in `[0.015, 0.025]`.
  - `octree_normals_path`: same through `synth::octree_normals` → six faces.
  - `keep_limits_the_scope`: keep only `local[2] < 0.1` → one plane, the
    floor.
  - `small_scope_finds_nothing` (Review Focus): keep only the table → `Ok`
    with no planes.
  - `pca_normals_on_a_plane`: a noise-free 1 × 1 m floor patch at 1 cm →
    every `|n_z| > 0.999`.
  - `plane_bounds_clip_the_selection` (`tests/edit_select.rs`, Review
    Focus): two coplanar 1 × 1 m patches on z = 0, 1 m apart; a
    `PlaneGeometry` on z = 0 with `bounds` the first patch's box → the
    selection holds exactly the first patch's points; with `bounds: None` it
    holds both.
  - `old_plane_layers_parse` (`tests/edit_select.rs`): a `PlaneGeometry`
    JSON without `bounds` parses with `None` and serialises back unchanged.
- [ ] **Step 2: Run** `cargo test -p cirrus-core --test planes --test edit_select` — expected FAIL.
- [ ] **Step 3: Implement** per Interfaces; `in_plane` adds
  `&& plane.bounds.as_ref().is_none_or(|b| b.keeps(p))`.
- [ ] **Step 4: Run** the gate — expected PASS; `tests/edit_layers.rs` unchanged and green.
- [ ] **Step 5: Commit** `feat: detect planes over an octree scope and clip plane selections to a box` (PROGRESS row 2, row 1 Commit cell).

### Task 3: `ransac_planes` and `plane_fit` benches

**Files:**
- Create: `crates/cirrus-core/benches/ransac_planes.rs`, `crates/cirrus-core/benches/plane_fit.rs`
- Modify: `crates/cirrus-core/Cargo.toml` (two `[[bench]]` entries, `harness = false`)
- Modify: `crates/cirrus-core/tests/snap.rs` (`corner_of_three_planes`
  also asserts the Euclidean distance to the corner is under 1 mm)
- Modify: `docs/plans/done/round-08/PROGRESS.md` (`### Plan 06 measurements`)

**Interfaces:**
- Consumes: `detect_planes` (Task 2), `plane::flatness`, `snap::{gather,
  snap}`; `#[path = "../tests/common/mod.rs"] mod common;` for
  `synth::{room, wall, patch, octree}`, as `benches/c2c.rs`.
- `ransac_planes`: per size `n` in `[1_000_000, 10_000_000]`,
  `room(sqrt(98.0 / n), 0.002, 11)` (98 m² of faces), octree root spacing
  `6.0 / 64.0`, keep all, defaults; group `ransac_planes`, functions `1m`,
  `10m`, `sample_size(10)`, `Throughput::Elements(n)`.
- `plane_fit`: group `flatness`, function `10m`: `wall` 10 × 10 m at
  0.00316 m spacing, noise 0.002, octree, `Members` of every point,
  straightedge 2.0, `write` discards, `Throughput::Elements`; group `snap`,
  function `pick`: three 1 × 1 m faces meeting at the origin (as
  `tests/snap.rs`'s `face`, 2 mm spacing, 2 mm noise), octree, every node
  loaded, one iteration = `gather` at radius 0.25 around a pick 2 cm from
  the corner plus `snap(.., SnapMode::Intersection, 0.25)`.

- [ ] **Step 1: Write** both benches and the snap assertion.
- [ ] **Step 2: Run** `cargo test -p cirrus-core --test snap` — expected
  PASS. If the Euclidean check fails, keep it out, record the measured
  distance in PROGRESS and say so in the report.
- [ ] **Step 3: Run** `cargo bench -p cirrus-core --bench ransac_planes` and
  `cargo bench -p cirrus-core --bench plane_fit` — expected `time:` and
  `thrpt:` lines for `1m`, `10m`, `flatness/10m`, `snap/pick`.
- [ ] **Step 4: Record** in PROGRESS under `### Plan 06 measurements`:
  machine as plan 02 (CPU, cores/threads, RAM, no GPU, not the laptop);
  median time and points/s per size; whether 10 M detection is under 30 s,
  flatness on 10 M under 2 s and a snap pick under 50 ms (spec 14); for a
  miss, the dominant phase (`PlaneStats` or flatness timings of one run).
- [ ] **Step 5: Run** the gate — expected PASS (benches compile under clippy).
- [ ] **Step 6: Commit** `perf: bench plane detection, flatness and snapping` (PROGRESS row 3, row 2 Commit cell).

### Task 4: The planes job: run, record, rows, report, selection and outlines

**Files:**
- Create: `crates/cirrus-app/src/planes_job.rs` (`pub mod planes_job;` in `lib.rs`)
- Modify: `crates/cirrus-app/src/analysis.rs` (`Coverage::ClipBox`, label `Clip box`)

**Interfaces:**
- Consumes: Task 2's `detect_planes`, `PlaneParams`, `DetectedPlane`,
  `PlaneStats`, `ClipFrame::oriented`; `c2c_job::C2cSide`,
  `flatness_job::azimuth_text`, `plane::orient_plane`, `report::OperationReport`.
- Produces:
  ```rust
  // cirrus_app::planes_job
  pub const KIND: &str = "Planes";
  #[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
  pub struct PlanesParams {
      pub cloud: u64,                       // persistent id
      pub params: PlaneParams,
      pub coverage: Coverage,
      pub eye: [f64; 3],                    // camera origin at command time
      pub local_to_world: [[f64; 4]; 4],    // the cloud's, at run time
  }
  pub enum Scope {
      Members(Arc<Members>),   // Selection
      Clip(Vec<ClipFrame>),    // Clip box: local frames that must all keep
      Loaded(Vec<String>),     // Visible part
  }
  pub struct PlanesWork { pub params: PlanesParams, pub cloud: C2cSide,
                          pub scope: Scope, pub georeferenced: bool }
  #[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
  pub struct PlanesSummary { pub planes: Vec<DetectedPlane>, pub stats: PlaneStats,
                             pub georeferenced: bool }
  /// `done` holds progress in per mille.
  pub fn run(work: &PlanesWork, cancel: &CancelToken, done: &AtomicU64)
      -> cirrus_core::Result<PlanesSummary>;
  pub fn record(work: &PlanesWork, summary: &PlanesSummary, created: i64) -> AnalysisRun;
  /// (title, metric) of plane `index` (0-based) as Global Constraints.
  pub fn plane_text(run: &AnalysisRun, index: usize) -> Option<(String, String)>;
  pub fn plane_count(run: &AnalysisRun) -> usize; // 0 for other kinds
  /// Plane `index` as a selection in the cloud's local frame: point and
  /// normal mapped through `params.local_to_world⁻¹`, tolerance and box
  /// half-extents divided by its scale, `bounds` from `ClipFrame::oriented`.
  pub fn plane_selection(run: &AnalysisRun, index: usize) -> Option<PlaneGeometry>;
  /// Hull outlines per plane as world segments, mapped through
  /// `now · params.local_to_world⁻¹`.
  pub fn outlines(run: &AnalysisRun, now: &[[f64; 4]; 4]) -> Vec<Vec<[DVec3; 2]>>;
  pub fn report(run: &AnalysisRun) -> Option<OperationReport>;
  ```
  `run`: names = `Members::nodes()`, every node name, or the loaded names;
  `keep` = member test, every clip frame keeps the local position, or true.
  `report` returns `None` for other kinds.

- [ ] **Step 1: Write the failing tests** (`planes_job.rs`, on
  `lattice_cloud(dir, 1, &corner_lattice())`, `Scope::Loaded` of every node,
  eye `[10, 10, 10]`)
  - `run_finds_the_corner`: 3 planes, areas within 10 % of 16, 10, 10 m².
  - `record_names_the_run`: kind `Planes`, title
    `Planes · cloud 1 · Visible part`, metric `3 found`; `params` parses
    back to the work's `PlanesParams`; `plane_count` 3.
  - `plane_rows_read`: the floor's row title starts `Plane ` and contains
    `m² · tilt 0.0°` with no `from +Y`; a wall's contains `tilt 90.0°, ` and
    `from +Y`; metrics start `RMS ` and end ` mm`.
  - `empty_run_reads_zero` (Review Focus): a summary with no planes →
    metric `0 found`, `plane_count` 0, `outlines` empty.
  - `selection_is_local_and_bounded`: the cloud's transform translated by
    `[100, 0, 0]` before the run → `plane_selection(run, floor)` has
    `point[0]` in `[0, 4]`, `normal` within 1e-9 of `±[0, 0, 1]`,
    `tolerance` 0.01, `bounds` Some.
  - `outlines_follow_a_moved_cloud` (Review Focus): `outlines(run, now)`
    with `now` = run transform then +1 m in x equals `outlines(run, run
    transform)` shifted by 1.0 in x within 1e-9.
  - `report_tables`: files `planes.csv` (header as Global Constraints, 3
    rows) and `timings.csv`; metadata holds `Min area` and `Sample`.
- [ ] **Step 2: Run** `cargo test -p cirrus-app -- planes_job` — expected FAIL.
- [ ] **Step 3: Implement** per Interfaces and Global Constraints copy.
- [ ] **Step 4: Run** the gate — expected PASS.
- [ ] **Step 5: Commit** `feat: run plane detection into a Results record with outlines` (PROGRESS row 4, row 3 Commit cell).

### Task 5: Detect planes in the app: menu, dialog, rows, outlines, click to select

**Files:**
- Create: `crates/cirrus-app/src/app/planes.rs` (`PlanesDialog`, start, poll,
  `select_plane`, `plane_guides`, `plane_at`, tests)
- Modify: `crates/cirrus-app/src/commands.rs` (`Command::DetectPlanes`,
  label `Detect planes…`, icon, variant index 48, Analyse items, count 49)
- Modify: `crates/cirrus-app/src/app.rs` (`PLANES_JOB`, `command_state` and
  `run_command` arms, `planes_run` slot polled each frame, plane outlines
  appended to the viewport `guides`, Navigate click hook, a scene open
  cancels a running detection as C2C)
- Modify: `crates/cirrus-app/src/app/panels.rs`, `crates/cirrus-app/src/app/states.rs`
  (opening-job filters `< PLANES_JOB`)
- Modify: `crates/cirrus-app/src/app/results_panel.rs` (`ResultRow::Plane(u64, u32)`)
- Modify: `crates/cirrus-app/src/app/c2c_dialog.rs` (`save_analysis_report`
  dispatch `.or_else(|| crate::planes_job::report(run))`)
- Modify: `crates/cirrus-app/src/handles.rs` (`pixel_of` becomes `pub(crate)`)

**Interfaces:**
- Consumes: Task 4's `planes_job::*`; `handles::{pixel_of, segment_distance}`.
- Produces:
  ```rust
  // app/planes.rs, on CirrusApp
  pub(super) fn planes_reason(&self) -> Result<(), &'static str>; // command state
  pub(super) fn planes_work(&self) -> Result<PlanesWork, String>; // dialog primary state
  pub(super) fn start_planes(&mut self, ctx: &egui::Context, work: PlanesWork);
  pub(super) fn poll_planes_job(&mut self);
  /// Pending selection `Add(Plane)` of plane `index` on the run's cloud
  /// (select_only that cloud first); Err when the cloud is closed.
  pub(super) fn select_plane(&mut self, run: u64, index: u32) -> Result<(), String>;
  /// Outlines of the Planes run whose row or plane rows are selected.
  pub(super) fn plane_guides(&self) -> Vec<(u64, u32, Vec<[DVec3; 2]>)>;
  /// The plane whose outline passes within 6 px of `pixel`, nearest first.
  pub(super) fn plane_at(&self, pixel: DVec2, viewport: [u32; 2]) -> Option<(u64, u32)>;
  ```
  Results: a Planes run's plane rows follow it, indented, while the run row
  or one of its plane rows is selected; clicking a plane row selects it and
  calls `select_plane`. In the Navigate tool a primary click with
  `plane_at` Some selects that plane row and calls `select_plane` before the
  existing click handling.

- [ ] **Step 1: Write the failing tests**
  - commands.rs `analyse_menu_follows_filters`: Analyse items
    `[I(C::CloudToCloud), I(C::M3c2), I(C::FlatnessVerticality), I(C::DetectPlanes)]`,
    label `Detect planes…`; `keyed_lists_every_shortcut` count 49.
  - app/planes.rs `detect_dialog_defaults`: corner-lattice cloud open and
    selected, no pending selection → title `Detect planes`, `Min area`
    `1.00`, `Max distance` `0.010`, `Normal tolerance` `10`, `Applies to`
    `Visible part`; choosing `Clip box` disables `Detect planes` with hover
    `Set a clip box first`; `Min area` 0 → hover `Sizes must be positive`.
  - `job_adds_a_run_and_plane_rows`: start and poll to the end → one run,
    status `Planes done: 3 found.`, its row selected, Results lists
    `Planes · cloud 1 · Visible part` then three rows starting `Plane `;
    `plane_guides()` has 3 entries; `jobs` no longer holds `PLANES_JOB`.
  - `plane_row_click_selects_the_plane`: click the floor's row →
    `scene.selection` Some, the layer's ops are
    `[SelectOp::Add(LayerKind::Plane(g))]` with `g.bounds` Some; once the
    selection job completes its member count is 6,400 (the 80 × 80 floor
    lattice, no wall point).
  - `outline_click_selects_the_plane`: `plane_at` at `pixel_of` the midpoint
    of the floor's first outline segment → `Some((run, floor index))`; a
    pixel 50 px away from every outline → None.
  - `planes_survive_save_and_reopen`: save the scene, reopen it → the run's
    params and summary equal, three plane rows when selected,
    `plane_guides()` equal.
  - `cancelled_job_adds_nothing`: cancel the token, poll → no run, status
    `Plane detection cancelled.`
- [ ] **Step 2: Run** `cargo test -p cirrus-app -- analyse_menu planes` — expected FAIL.
- [ ] **Step 3: Implement** per Interfaces and Global Constraints copy.
- [ ] **Step 4: Run** the gate — expected PASS.
- [ ] **Step 5: Commit** `feat: detect planes from the Analyse menu and select them from Results or the viewport` (PROGRESS row 5, row 4 Commit cell).

### Task 6: Overlap thinning in core, `thin_overlaps` bench

**Files:**
- Create: `crates/cirrus-core/src/thin.rs` (`pub mod thin;` in `lib.rs`)
- Modify: `crates/cirrus-core/src/c2c.rs` (lift the reference read into a
  `pub(crate)` helper if it is inline; no behaviour change)
- Create: `crates/cirrus-core/tests/thin.rs` (`mod common;`)
- Create: `crates/cirrus-core/benches/thin_overlaps.rs`; `Cargo.toml` `[[bench]]`
- Modify: `docs/plans/done/round-08/PROGRESS.md` (`### Plan 06 measurements`)

**Interfaces:**
- Consumes: `edits::{tiles, region, Members, TILE_POINTS}`,
  `c2c::{C2cCloud, world_box, shift}` and its reference read, `grid::key`.
- Produces:
  ```rust
  // cirrus_core::thin
  #[derive(Clone, Debug, Default, PartialEq)]
  pub struct Thinning {
      pub members: Members,    // the thinned cloud's selected points
      pub points: u64,         // the thinned cloud's points
      pub selected: u64,
      pub by_cloud: Vec<u64>,  // per `others` index: points yielded to it
      pub read_points: u64,    // points read across all clouds
      pub tiles: u64,
      pub read: f64, pub count: f64, // seconds
  }
  /// Global Constraints rule; `before` = how many of `others` precede the
  /// thinned cloud in scene order (they win ties). Tiles of the thinned
  /// cloud read with margin `voxel·√3 / scale`, each other cloud in the
  /// tile's world box grown by `voxel·√3`; counts only for voxels holding
  /// owned thinned points. Up to `threads` tiles at once as `c2c::c2c`;
  /// `progress` counts owned thinned points.
  #[allow(clippy::too_many_arguments)]
  pub fn thin_overlaps(thinned: &C2cCloud, others: &[C2cCloud], before: usize,
                       voxel: f64, tile_points: u64, threads: usize,
                       cancel: &CancelToken, progress: &(dyn Fn(u64) + Sync))
      -> Result<Thinning>;
  ```

- [ ] **Step 1: Write the failing tests** (`tests/thin.rs`; three clouds:
  A `patch` 2 × 1 m at 1 cm on z = 0 from x = 0, B 2 × 1 m at 1.5 cm from
  x = 1 with a +10° `local_to_world` rotation about its centre, C 2 × 1 m at
  2 cm from x = 0.5 raised 3 mm; voxel 0.05)
  - `matches_brute_force`: for each cloud as the thinned one (others in
    scene order A, B, C) → `members` equals the set from a brute-force world
    voxel count over every point of all three clouds; `by_cloud` sums to
    `selected`; the same with `tile_points` 2,000 (`tiles > 1`).
  - `one_cloud_left_per_voxel` (Review Focus): thin A, B and C each against
    the other two, union the kept points → every voxel holds points of
    exactly one cloud; the result is the same for thinning orders A, B, C
    and C, B, A.
  - `cancel_stops`: a set token → `Err(Error::Cancelled)`.
- [ ] **Step 2: Run** `cargo test -p cirrus-core --test thin` — expected FAIL.
- [ ] **Step 3: Implement** per Interfaces.
- [ ] **Step 4: Bench**: per size `n` in `[1_000_000, 10_000_000]`,
  `offset_pair(n, sqrt(n) × 0.01, 0.02, 11)` (thinned = compared, others =
  `[reference]`, `before` 1), voxel 0.05, `TILE_POINTS`, every rayon thread;
  group `thin_overlaps`, functions `1m`, `10m`, `sample_size(10)`,
  `Throughput::Elements(2n)` (points read across both clouds). Run
  `cargo bench -p cirrus-core --bench thin_overlaps`; record median pts/s of
  both sizes and whether 10 M meets 20 M pts/s (spec 14) under
  `### Plan 06 measurements`.
- [ ] **Step 5: Run** the gate — expected PASS; `tests/c2c.rs` unchanged and green.
- [ ] **Step 6: Commit** `feat: select overlap points of a cloud where another is denser` (PROGRESS row 6, row 5 Commit cell).

### Task 7: Thin overlaps in the app: Edit menu, dialog, job, selection, Results row and report

**Files:**
- Modify: `crates/cirrus-core/src/edits/filter.rs` (`FilterSpec::Overlap { voxel: f64, run: u64 }`,
  name `Overlap thinning`, `is_valid` = voxel finite and positive,
  `run_filter` returns `Error::Invalid("Run Thin overlaps again".into())`
  for it), `crates/cirrus-core/src/edits/filter_info.rs` (its arm: spec 11's
  rule in two sentences, no citation), every other exhaustive `match` the
  compiler lists
- Create: `crates/cirrus-app/src/thin_job.rs` (`pub mod thin_job;`)
- Create: `crates/cirrus-app/src/app/thin_dialog.rs` (dialog, start, poll, tests)
- Modify: `crates/cirrus-app/src/edits.rs` (`EditJobs::seed_hits`, consulted
  before the cache and `run_filter`)
- Modify: `crates/cirrus-app/src/commands.rs` (`Command::ThinOverlaps`, index
  49, Edit items, count 50), `crates/cirrus-app/src/app.rs` (`THIN_JOB`,
  command arms, `thin_run` slot), `app/panels.rs` and `app/states.rs`
  (filters `< THIN_JOB`), `app/c2c_dialog.rs` (report dispatch
  `.or_else(|| crate::thin_job::report(run))`)

**Interfaces:**
- Consumes: Task 6's `thin_overlaps`, `Thinning`; `c2c_job::C2cSide`.
- Produces:
  ```rust
  // cirrus_app::thin_job
  pub const KIND: &str = "Thin";
  #[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
  pub struct ThinParams { pub cloud: u64, pub against: Vec<u64>, pub voxel: f64 }
  pub struct ThinWork { pub params: ThinParams, pub thinned: C2cSide,
                        pub others: Vec<C2cSide>, pub before: usize }
  #[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
  pub struct ThinSummary { pub points: u64, pub selected: u64,
                           pub by_cloud: Vec<(String, u64)>,
                           pub timings: Vec<(String, f64)> }
  pub fn run(work: &ThinWork, cancel: &CancelToken, done: &AtomicU64)
      -> cirrus_core::Result<(Members, ThinSummary)>;
  pub fn record(work: &ThinWork, summary: &ThinSummary, created: i64) -> AnalysisRun;
  pub fn report(run: &AnalysisRun) -> Option<OperationReport>; // None for other kinds
  // cirrus_app::edits
  impl EditJobs {
      /// Hits for `filter` on cloud `cloud` (persistent id), used instead of
      /// `run_filter` while the pending selection uses that exact spec.
      pub fn seed_hits(&mut self, cloud: u64, filter: FilterSpec, members: Arc<Members>);
  }
  ```
  On success the poll adds the run (no field), then seeds
  `FilterSpec::Overlap { voxel, run: id }`, `select_only`s the thinned cloud,
  `scene.select(key, SelectOp::Add(LayerKind::Filter(spec)), true)`,
  restarts the selection and sets the status line.

- [ ] **Step 1: Write the failing tests**
  - `tests/edit_filters.rs` `overlap_hits_are_not_computed`: `run_filter`
    with `FilterSpec::Overlap` → `Err(Error::Invalid(_))`.
  - commands.rs `edit_menu_lists_thin_overlaps`: Edit items hold
    `S, I(C::ThinOverlaps), S` right after `I(C::NewClassFromSelection)`;
    label `Thin overlaps…`; `keyed_lists_every_shortcut` count 50.
  - app/thin_dialog.rs `thin_dialog_defaults`: two `lattice_cloud`s (cloud 1
    a 2 cm lattice over `[0, 2]²`, cloud 2 a 4 cm lattice over `[1, 3]²`),
    cloud 2 selected → `Thin` reads `cloud 2`, `cloud 1` checked, `Voxel
    size` shows the default; unchecking `cloud 1` disables `Select overlaps`
    with hover `Choose another cloud to compare`.
  - `thin_job_selects_and_records`: voxel 0.1, start and poll → run kind
    `Thin`, title `Thin overlaps · cloud 2`, metric ends `% selected`;
    status starts `Selected ` and contains ` points in overlaps (`; once the
    selection job completes its member count equals `summary.selected` and
    no selected point lies outside x, y in `[0.9, 2.1]`;
    `commit_selection(None)` names the class
    `Deleted — Overlap thinning #<id>`.
  - `thin_report_lists_counts`: `report(run)` has `counts.csv` with rows
    `cloud 1` and `total` and `timings.csv`; metadata holds `Voxel size`.
- [ ] **Step 2: Run** `cargo test -p cirrus-app -- thin edit_menu` and
  `cargo test -p cirrus-core --test edit_filters` — expected FAIL.
- [ ] **Step 3: Implement** per Interfaces and Global Constraints copy.
- [ ] **Step 4: Run** the gate — expected PASS.
- [ ] **Step 5: Commit** `feat: thin overlaps from the Edit menu into a pending selection` (PROGRESS row 7, row 6 Commit cell).

### Task 8: Round-close measurements

**Files:**
- Create: `crates/cirrus-core/benches/export_las.rs`; `Cargo.toml` `[[bench]]`
- Create: `docs/round-08-acceptance/README.md`
- Modify: `docs/plans/done/round-08/PROGRESS.md`

**Interfaces:**
- Consumes: `export::{export_las, ExportCloud, ExportOptions}`,
  `field::FieldWriter` (as `tests/export_las.rs` and `field.rs` tests use
  them); every bench above and the plan 02, 04 and 06 measurements.
- `export_las` bench: one 10 M point `offset_pair` cloud with one field file
  (value = z), uncompressed LAS to a temp file, `Throughput::Elements(n)`,
  group `export_las`, function `10m`, `sample_size(10)`.

- [ ] **Step 1: Write and run** `cargo bench -p cirrus-core --bench export_las`
  — expected a `thrpt:` line.
- [ ] **Step 2: Re-run** `cargo bench -p cirrus-core --bench c2c --bench m3c2 --bench ransac_planes --bench plane_fit --bench thin_overlaps`
  on the current main so every row comes from one session.
- [ ] **Step 3: Write** `docs/round-08-acceptance/README.md`: status line
  (`Status: CPU numbers measured on a machine without a GPU; laptop
  acceptance owed`); the machine (CPU, cores/threads, RAM, OS, commit SHA,
  date); the spec 14 table with columns Operation, Target, Measured here,
  Accuracy check (the test name that holds it, as grepped from the tree:
  C2C brute force, M3C2 analytic tests with py4dgeo owed, `room_walls_found`,
  plan 05's plane-fit tests, `corner_of_three_planes`,
  `one_cloud_left_per_voxel`, the LAS extra-bytes round trip), Laptop (owed);
  rows C2C CPU, C2C GPU (`deferred: plan 03`), M3C2, Plane detection,
  Flatness and verticality, Plane snapping, Overlap thinning, LAS export
  with fields; a "Not measured here" list (orbit p95 during each job, cancel
  within 500 ms on the laptop, first preview, first progress, peak memory,
  the 2B+ project, every GPU row) and the owner's commands to run them
  (`cargo bench` lines above on the laptop, the real-app checks of plans 01
  to 06 from PROGRESS, CloudCompare and py4dgeo comparisons).
- [ ] **Step 4: Record** under `### Plan 06 measurements` one line pointing
  to the acceptance file and each target missed here.
- [ ] **Step 5: Run** the gate — expected PASS.
- [ ] **Step 6: Commit** `docs: record round 08 measurements on the CPU` (PROGRESS row 8, row 7 Commit cell).

### Task 9: Design system, manual, snapshots and round close

**Files:**
- Modify: `docs/design/design-system.md` (§7 Analyse row: `Detect planes…`;
  Edit row: `Thin overlaps…`; §9 plane outlines in `GUIDE` while the run is
  selected; §10 both dialogs; Results plane rows)
- Modify: `docs/design/divergences.md` (D-140 "Detect planes": one cloud per
  run, `Clip box` coverage, outlines and plane rows only while the run is
  selected, no progressive preview; D-141 "Thin overlaps": one cloud thinned
  per run against chosen clouds, counts ignore classes and deletions; ruling
  lines `revise design (agent, owner to confirm)`; Owner real-app checklist
  gains both)
- Create: `docs/site/src/tools/planes.md` (parameters and defaults, scopes,
  sample and normals, area vs hull, rows, outlines, click to select, report)
  and `docs/site/src/tools/thin.md` (rule, one cloud per run, voxel default,
  Delete, report); `docs/site/src/SUMMARY.md` (after Flatness and
  verticality: `Plane detection`; after Filters: `Overlap thinning`);
  `docs/site/src/results.md` (Planes and Thin rows)
- Copy: `crates/cirrus-app/tests/snapshots/m3c2_dialog.png` to
  `docs/site/src/images/m3c2_dialog.png` (missing since plan 04)
- Test: ignored snapshots `snapshot_detect_planes_dialog` (app/planes.rs)
  and `snapshot_thin_overlaps_dialog` (app/thin_dialog.rs),
  `failed_pixel_count_threshold(300)`, PNGs copied to `docs/site/src/images/`
- Modify: `docs/plans/done/round-08/PROGRESS.md` (round 08 complete),
  `docs/specs/done/round-05/operations-roadmap.md` (line 3 status),
  `docs/README.md` (plan 06 row `done`)

- [ ] **Step 1: Add** both snapshots and record:
  `UPDATE_SNAPSHOTS=1 cargo test -p cirrus-app snapshot -- --ignored`;
  inspect them; re-recorded menu snapshots that show Analyse or Edit stay in
  the commit, others must not change.
- [ ] **Step 2: Edit** the docs and copy the three PNGs.
- [ ] **Step 3: Close the round** in PROGRESS: after the intro, `Status:
  round 08 complete (plans 01, 02, 04, 05, 06); plan 03 (GPU C2C) deferred.`
  and a `## Owed to the owner (round 08)` list: plan 03 on a GPU machine;
  real-app checks of plans 01, 02, 04, 05 and 06; the py4dgeo fixture; the
  spec 14 table on the laptop and the 2B+ project
  (`docs/round-08-acceptance/README.md`); CloudCompare comparisons of C2C,
  M3C2, plane fit and plane detection; orbit p95 during each job (decision
  22). Roadmap line 3 gains: `Round 08 (analyse) is done (plans 01, 02, 04,
  05 and 06; plan 03, GPU C2C, deferred): scalar fields, C2C and M3C2,
  flatness and verticality, plane snapping, plane detection and overlap
  thinning; laptop acceptance and owner real-app checks are pending.`
- [ ] **Step 4: Gate** — expected PASS; then `cargo test --workspace -- --ignored`
  (known failures only; this machine has no hardware GPU).
- [ ] **Step 5: Commit** `docs: describe plane detection and overlap thinning, close round 08` (PROGRESS row 9, row 8 Commit cell); then a final docs commit fills row 9.
- [ ] **Owner, real app:** open a real room scan, Detect planes on Visible
  part, Selection and Clip box; check outlines, rows, click a row and an
  outline, run Flatness and verticality on the selection, Save and reopen;
  open two overlapping scans, Thin overlaps on each, Delete, check the
  report; `cargo run -p cirrus-app -- --open <scan> --screenshot .shots/planes.png`;
  compare one wall against CloudCompare's RANSAC Shape Detection.

## Rulings

- Ruling: Detect planes runs on one cloud, the selected one — a plane row must become a pending selection, and the pending selection is one layer on one cloud (plan 05 ruling) — planes spanning two scans are found once per scan.
- Ruling: `Applies to` offers `Clip box` (points kept by the cloud's clip box and the scene clip box, in local frames) and `Coverage` gains `ClipBox`; Clip box and Visible part ignore class visibility, as C2C does — spec 9 names the three scopes; class filters would need the layer stack in the job — hidden noise classes can seed planes.
- Ruling: the sample spacing `s` is the median nearest-neighbour distance of the sample, not `level_spacing(L)`, and the component and area grid is `2·s` — level spacing is a nominal minimum distance and L is capped at the deepest level, so it misreads density; spec 9's "grid at the sample spacing" leaves empty cells between neighbouring points, splitting components and undercounting area — areas run over by up to one `2·s` strip along the edges (decision 17 accepts one cell row).
- Ruling: the "missed plane below 1 %" stop draws `T = ceil(ln 0.01 / ln(1 − n_min/|R|))` candidates per round (clamped to `[16, 4096]`), scores them on at most 20,000 remaining points, and stops when the best candidate's largest component is under the min area — Schnabel's full rule needs per-level sampling probabilities and score confidence intervals; this keeps a 99 % chance of seeding on any remaining plane of min-area support — a narrow plane whose seed cell rarely holds three of its points can be missed; widen the clamp or the seed cell.
- Ruling: candidates are rejected unless all three seed normals lie within the tolerance; octree normals are used only when every sampled node has them, else PCA over 16 neighbours on the sample — spec 9 — mixed clouds pay for PCA on every point.
- Ruling: planes are stored in world coordinates with the cloud's `local_to_world` at run time; outlines and plane selections map through `now · run⁻¹`, so they follow a moved cloud; rows keep the tilt, azimuth and area as detected — one stored frame, no conversion at record time — a rotated cloud's rows read stale angles until rerun, and a Planes run never shows "Not current" (it has no field).
- Ruling: a plane selection is clipped by a new optional `PlaneGeometry::bounds` (`ClipFrame::oriented`) — spec 9 asks for the plane's oriented box, and the layer's two clip slots hold the user's boxes — every `PlaneGeometry` literal gains `bounds: None`; layers without it read and write unchanged.
- Ruling: plane rows show under their run, and outlines draw, only while the run or one of its plane rows is selected in Results; a finished run selects its row — no expand state to store and one run's outlines at a time — outlines disappear when another row is selected.
- Ruling: in the Navigate tool a click within 6 px of a shown outline selects the plane before the existing click handling — the viewport's only plane hook — a click near an outline in front of another cloud picks the plane.
- Ruling: no progressive outlines; planes appear when the job ends, with progress from the first node read — spec 14's "first preview 2 s" for planes — a long run shows only the progress bar; the laptop check confirms first progress.
- Ruling: tilt folds the unoriented normal to `[0°, 90°]`; the azimuth uses the normal oriented towards the camera at command time (stored as `eye`) and is omitted under 1° of tilt — RANSAC normals have no side (decision 14's rule for flatness) — a wall's azimuth flips 180° when run from the other side.
- Ruling: one detection and one thinning at a time, `PLANES_JOB = u64::MAX - 7`, `THIN_JOB = u64::MAX - 8`; the Scene panel's opening rows and the first-open state filter `< THIN_JOB` (the lowest reserved key) — plan 05 ruling — none.
- Ruling: Thin overlaps thins one cloud per run, the selected cloud, against checked clouds (default every other visible open cloud); its pending selection is that cloud's points where another checked cloud is denser, and the run's per-cloud counts are the points yielded to each — spec 11 asks for one pass over all clouds into one pending selection, but the pending selection is one layer on one cloud — thinning N clouds takes N runs and N Deletes; a multi-cloud pending selection would remove it (owner decision).
- Ruling: thinning counts every point of every cloud, ignoring class visibility, clip boxes and earlier deletions — counting original points makes the result independent of the order clouds are thinned and deleted in (`one_cloud_left_per_voxel`) — points deleted for other reasons still count towards their cloud's density, and the status count can exceed what Delete removes (the selection pipeline drops hidden points).
- Ruling: thinning streams the thinned cloud's octree tiles with a `voxel·√3` margin and reads the other clouds in each tile's world box grown by the same, not world-aligned tiles — exact voxel counts with the existing tiler and C2C's reference read — voxels near tile edges are counted by both neighbouring tiles.
- Ruling: thinning's selection enters the filter pipeline as `FilterSpec::Overlap { voxel, run }` with hits seeded by the job; `run_filter` refuses it with `Run Thin overlaps again` — the pending selection only takes shapes and filters, and committed layers store their members, so Delete, undo, redo and save need nothing new — a pending thinning selection whose layer stack changes underneath errors and must be rerun.
- Ruling: thinning throughput counts points read across all clouds and runs up to `threads` tiles at once, as C2C — spec 14 says pts/s without naming which points — none; the acceptance file states the unit.
- Ruling: the flatness (10 M points under 2 s) and snapping (under 50 ms per pick) timing checks are criterion bench groups in `benches/plane_fit.rs`, and the snapping accuracy check tightens `corner_of_three_planes` to a Euclidean 1 mm — release timings; ignored debug-build tests would misreport — two more benches to keep compiling.
- Ruling: the round-close numbers come from this machine (QEMU Virtual CPU, 64 cores, no GPU, not the RTX 4050 laptop) and the laptop, 2B+ project, GPU, orbit, cancel, memory and first-preview rows are owed — spec 14 binds the laptop and this machine has no GPU — the laptop may miss targets met here or meet ones missed.
- Ruling: an `export_las` bench is added in Task 8 for spec 14's LAS export row — no bench measured it — one more bench.
- Ruling: the divergences are D-140 (Detect planes) and D-141 (Thin overlaps); `Command::DetectPlanes` 48, `Command::ThinOverlaps` 49 — next free numbers on main — none.
- Ruling: the Commit cell of task N is filled in task N+1's commit, task 9's in a final docs commit — as plans 01 to 05 — none.
