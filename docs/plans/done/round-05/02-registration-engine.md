# Plan 02 — Registration engine Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** A `register` module in `cirrus-core` that solves point pairs, samples two clouds to a common spacing inside an optional region, refines the pair result with a robust coarse-to-fine point-to-plane alignment, scores both results, refuses a worse refine, reports uncertainty, degeneracy and scale, and computes per-point residuals, deterministically, with cancel and progress hooks for a background job.

**Architecture:** Pure f64 math on `[f64; 3]` arrays, no egui, no wgpu, no glam. `solve_pairs` is instant and synchronous. `refine` loads each cloud once (finest octree level that fits the sample budget, eligible points only), then per level voxel-subsamples both clouds, estimates normals, and runs Gauss-Newton iterations; the result is a world-frame `Similarity` update for the moving cloud plus a serialisable `Refinement` (log, sampling, scores, guard, σ, warnings) and a `ResidualField` for the colour map. `refine_points` runs the same pipeline on in-memory points, so most tests need no octree.

**Tech Stack:** Rust; `rayon`, `serde`; existing `Octree` reader, `edits::select` point tests and the filters' hash-grid key. No new dependencies.

**Spec:** [registration-design.md](../../../specs/done/round-05/registration-design.md) §8 (algorithms), §8.12 (defaults), §9.3 (what the record needs), §11 (performance), §12 (tests), §14 builder-check answers 1 to 6 (they override §8). Repo rules: [AGENTS.md](../../../../AGENTS.md).

## Decisions for the owner

Calls made while writing; each is the simplest reading of the spec.

- **Record and persistence are plan 03.** `RegistrationRecord`, its scene-file field and "not current" live in the app (plan 03). Every engine output type derives `Serialize, Deserialize, PartialEq`, so the record embeds `Setup`, `PairSolve` and `Refinement` as they are.
- **No glam in core.** Plain `[f64; 3]` and `[[f64; 4]; 4]` (column-major, as `ExportCloud::local_to_world`) with small private helpers (§5: own Jacobi and Cholesky).
- **World-frame update.** The engine returns `Similarity` `w' = s·R·w + t` applied to the moving cloud's world points at its current transform. Turning it into a `Transform` about the existing pivot (`s' = s·s₀`, `R' = R·R₀`, `t' = s·R·(o + p + t₀) + t − o − p`) is plan 04, because `Transform` lives in `cirrus-render`.
- **Load once, voxelise per level.** §8.4 step 4 reads per level; instead each cloud is read once up to the finest level that fits `sample` and every ICP level voxel-subsamples those points. Same reads as the finest level, simpler, deterministic.
- **Region bounding box.** The box that picks nodes to read is the overlap of both clouds' world boxes (moving at the pair result), intersected with the target clip box when used. Lasso and plane shapes do not shrink it (`ponytail:` comment; a small lasso over a large cloud samples coarser than `sample`).
- **Collinearity.** §8.2 tests "smallest to largest singular value"; three points are always coplanar, so the smallest is 0. The test is middle over largest `< 0.05`. A vertical line is a line, so the keep-vertical line refusal needs no separate check.
- **Positions** come from `NodeData.positions` (f32 local, 0.06 mm ulp at 1 km), as the filters do.
- **Plane targets.** Non-planar target samples are left out of the correspondence search; overlap is accepted correspondences over moving samples (§8.6), the §8.5 "still count for overlap" aside is dropped.
- **Normal sign.** Target normals point away from the target samples' centroid, so signed residuals (histogram, colour map) keep one sign per surface (`ponytail:` comment; scan-station origins later).
- **Threads.** The engine runs on the caller's rayon pool (the app installs a bounded pool in plan 04, as filters do). Parallel loops use fixed 4096-point chunks summed in chunk order.
- **Cancel** returns `Err(Error::Cancelled)`, no partial result.
- **Pick precision floor.** `p_j = max(√(σ_m² + σ_r²), 1e-4)` m, so a zero σ cannot make an anchor weight infinite.
- **σ of a fixed parameter is `None`** (keep vertical fixes two angles; scale off fixes scale), never 0.
- **Degeneracy** uses the surface rows only (anchors excluded), so a weak geometry is reported even when pairs hold it. Its test uses a long wall plus floor (one free direction), since a single plane leaves three.
- **Performance.** One ignored test with explicit thresholds, asserted in release builds only (debug prints the timings); no criterion bench (builder-check 3); peak memory is not measured here.
- **Finite numbers.** Every f64 in `Refinement` is finite so the record round-trips JSON: an empty set gives 0 beside a count of 0; `condition` is capped at 1e12.
- **PRNG** is SplitMix64, `pub const PRNG: &str = "splitmix64"`; default seed `0x5EED`.

## Global Constraints

- Module `crates/cirrus-core/src/register/` (`mod.rs`, `linalg.rs`, `pairs.rs`, `sample.rs`, `align.rs`, `quality.rs`), `pub mod register;` in `lib.rs`. Unit tests in each file; octree and end-to-end tests in `crates/cirrus-core/tests/register.rs`; synthetic scenes in `crates/cirrus-core/tests/common/synth.rs`.
- All math f64. Solve in coordinates centred on the level's target-sample centroid (pair solve: pair centroids).
- Defaults (§8.12): sample 200 000 (20 000–2 000 000), levels 3 (1–5), iterations 30 (1–200), max start 0.20 m (> 0), normal radius 2.5·h, normal angle 30° (5–90), planarity λ_min ≤ 0.05·Σλ, min 6 neighbours, anchor weight 0.20 (0–1), scale bound 0.02 (0.001–0.10), estimate scale off, keep vertical on, convergence 0.001° / 0.01·h_k / 1e-6, bootstrap 200 draws and 8 cells per diagonal, condition limit 1e3.
- Thresholds (builder-check 1): `d_0 = min(max_start, max(3·pairRMSE, 4·h_0))`; level `k > 0` starts at the previous level's last `d`, raised to `min(2·h_k, max_start)` if lower; floor `f_k = min(2·h_k, d_k)`; shrink `d ← max(f_k, min(d, 3·1.4826·MAD(r)))`. `d_eval = d_0`. `h_final = max(spacing_moving, spacing_target)`, `h_k = h_final·2^(L−1−k)`; level index `k` is 0-based, 0 = coarsest.
- Stop a level at convergence, at `iterations`, or below `max(100, ⌈0.01·moving samples⌉)` correspondences (`TooLittleOverlap`: ends the run, keeps the last estimate).
- Deterministic: no randomness but the bootstrap PRNG; ties go to the lower point index; no output depends on `HashMap` iteration order.
- Copy (exact, `{mm}` = metres × 1000 with one decimal):
  - `Pick at least 3 pairs.` · `Pair {j} is not a finite point.` (1-based) · `Pairs lie almost on one line. Add a pair off that line.`
  - `A region takes lasso and plane shapes only.` · params: `{field} must be {range}, not {value}.`
  - `Too little overlap at level {k+1} of {L}: stopped with the last good estimate.`
  - `Refine made the fit worse (score {mm} mm to {mm} mm). Keeping the pair result.` · `Refine moved the pairs beyond their pick precision (pair RMSE {mm} mm to {mm} mm). Keeping the pair result.`
  - `Scale hit its ±{b} % bound. The estimate is not trustworthy; check the pairs or widen the bound.` (`{b}` = `b·100` printed with `{}`)
  - `Scale not significant: kept the pair scale {s:.7} (with scale {mm} mm, without {mm} mm).`
  - `Weakly constrained along {X|Y|Z} (long flat wall). Add a region with another wall or a pair along {X|Y|Z}.` · `Weakly constrained in rotation about {X|Y|Z}. Add a region with another wall or a pair far from the others.`
- Gate per AGENTS.md: `cargo fmt --all --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace`. Tasks 2 and 6 also run `cargo test -p cirrus-core -- --ignored`.

## Review Focus

- Clouds that do not overlap at all (wrong pair, region off both clouds) must end with the pair result and a reason, never a panic or NaN — `no_overlap_stops_with_pair_result` (Task 3).
- Georeferenced coordinates (world offsets near 1e6) must not lose precision in the pair solve or the refine — `large_world_coordinates_keep_precision` (Task 1), the 1e6 offset in `tls_pair_recovers_the_transform` (Task 3).
- A pick with zero precision or a duplicated pair must not make anchor weights infinite or the solve singular — `zero_precision_picks_stay_finite` (Task 3).
- Cancel must return promptly from any phase, including the first node reads — `cancel_returns_cancelled` (Task 3) and the timed cancel in `register_performance` (Task 6).
- A refine that drifts along a corridor while the pairs disagree must be refused with both numbers — `guard_rejects_a_drifting_corridor` (Task 4).

---

### Task 1: Linear algebra, similarities and the pair solve

**Files:**
- Create: `crates/cirrus-core/src/register/mod.rs`, `register/linalg.rs`, `register/pairs.rs`
- Modify: `crates/cirrus-core/src/lib.rs` (`pub mod register;`)

**Interfaces:**
- Produces (`register`, re-exported from `mod.rs`):
  - `pub type Vec3 = [f64; 3];`
  - `#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)] pub struct Similarity { pub rotation: [f64; 4] /* unit quaternion xyzw */, pub translation: Vec3, pub scale: f64 }` with `pub const IDENTITY`, `pub fn apply(&self, p: Vec3) -> Vec3` (`s·R·p + t`), `pub fn then(&self, next: &Similarity) -> Similarity` (`next ∘ self`), `pub fn matrix(&self) -> [[f64; 4]; 4]` (column-major).
  - `#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)] pub struct Pair { pub moving: Vec3, pub target: Vec3, pub sigma_moving: f64, pub sigma_target: f64 }` — world points, moving at its current transform; σ = half the drawn spacing (builder-check 4).
  - `#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)] pub struct PairOptions { pub keep_vertical: bool, pub estimate_scale: bool }`
  - `#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)] pub struct PairSolve { pub transform: Similarity, pub errors: Vec<f64>, pub rmse: f64, pub flagged: Vec<bool>, pub implied_tilt_deg: f64, pub implied_scale: f64 }`
  - `pub fn solve_pairs(pairs: &[Pair], options: PairOptions) -> crate::Result<PairSolve>` — refusals as `Error::Invalid(copy)`.
  - `linalg.rs` (`pub(crate)`): `sym_eigen(a: &[f64], n: usize) -> (Vec<f64>, Vec<f64>)` (cyclic Jacobi, row-major input, eigenvalues ascending, eigenvector `k` at `vectors[k*n..(k+1)*n]`); `cholesky_solve(a: &[f64], b: &[f64], n: usize) -> Option<Vec<f64>>` (`None` unless positive definite); `transform_point(m: &[[f64; 4]; 4], p: Vec3) -> Vec3`; `invert_similarity(m: &[[f64; 4]; 4]) -> [[f64; 4]; 4]`; `quat_matrix(q: [f64; 4]) -> [[f64; 3]; 3]` (row-major); vector helpers as needed.
- Algorithm: rigid = Horn (largest eigenvector of the symmetric 4×4 built from the centred cross-covariance); similarity adds Umeyama `s = Σ r_c·(R m_c) / Σ |m_c|²`; keep vertical = 2D Procrustes on centred XY (`θ = atan2(Σ(x_m y_r − y_m x_r), Σ(x_m x_r + y_m y_r))`), scale from 3D as above, `t = r̄ − s·R·m̄`. `implied_tilt_deg` and `implied_scale` always come from the full similarity solve (tilt = angle between `R·Z` and `Z`). Flag (n ≥ 4): `e_j > 3·median(e)` and `e_j > 2·p_j`.

- [ ] **Step 1: Write failing tests** (unit, in the files named):
  - linalg `sym_eigen_matches_known_spectrum` — `diag(3, 1, 2)` conjugated by a rotation: values `[1, 2, 3]` within 1e-12, `A·v = λ·v` within 1e-12; a 7×7 `MᵀM + I` (fixed M): `V Λ Vᵀ = A` within 1e-10.
  - linalg `cholesky_solves_and_refuses_singular` — that 7×7 system residual < 1e-10; a rank-deficient 3×3 → `None`.
  - mod `similarity_then_and_matrix_agree` — for two fixed similarities `a.then(&b).apply(p) == b.apply(a.apply(p))` and `transform_point(&a.matrix(), p) == a.apply(p)` within 1e-9; `invert_similarity(&a.matrix())` maps back within 1e-9.
  - pairs `pairs_recover_rigid_exactly` — 5 noiseless pairs, truth rotation from axis-angle (0.3, −0.2, 1.1) rad and t (5, −3, 2): `transform.apply` matches truth within 1e-9 on 3 test points, `rmse < 1e-9`, `implied_scale` 1 within 1e-9.
  - pairs `pairs_recover_similarity_exactly` — truth scale 1.0132, `estimate_scale`: scale within 1e-9.
  - pairs `keep_vertical_recovers_yaw_only` — truth yaw 0.7 rad: recovered within 1e-9; truth yaw 0.7 plus 0.5° about X with keep vertical: `quat_matrix(rotation)·Z == Z` within 1e-12 and `implied_tilt_deg == 0.5` within 1e-6.
  - pairs `implied_scale_reported_when_scale_off` — truth scale 1.02, `estimate_scale` false: `transform.scale == 1.0`, `implied_scale` 1.02 within 1e-9.
  - pairs `refusals_name_the_reason` — 2 pairs → `Pick at least 3 pairs.`; 4 pairs on one line (± 1e-4 off it) → `Pairs lie almost on one line. Add a pair off that line.`; a NaN in pair 2 → `Pair 2 is not a finite point.`
  - pairs `large_world_coordinates_keep_precision` — the rigid case with every point offset by (1e6, 2e6, 50): all `errors < 1e-6`.
  - pairs `outlier_pair_is_flagged` — 5 pairs, σ 2 mm, one target moved 0.5 m: only that pair flagged; the same with 3 pairs flags none.
- [ ] **Step 2: Run** `cargo test -p cirrus-core register` — Expected: compile FAIL (no module `register`).
- [ ] **Step 3: Implement** per Interfaces.
- [ ] **Step 4: Run** gate — Expected: PASS.
- [ ] **Step 5: Commit** `feat: solve registration point pairs` with the PROGRESS row.

### Task 2: Synthetic scenes, cloud loading, region and common-spacing sampling

**Files:**
- Create: `crates/cirrus-core/src/register/sample.rs`, `crates/cirrus-core/tests/common/synth.rs`, `crates/cirrus-core/tests/register.rs`
- Modify: `crates/cirrus-core/src/edits/select.rs` (`in_lasso`, `in_plane` → `pub(crate)`), `crates/cirrus-core/tests/common/mod.rs` (`pub mod synth;`), `register/mod.rs`

**Interfaces:**
- Consumes: Task 1 `Vec3`, `Similarity`, `transform_point`, `invert_similarity`.
- Produces:
  - `pub struct CloudInput<'a> { pub octree: &'a Octree, pub local_to_world: [[f64; 4]; 4], pub eligible: &'a (dyn Fn(&str, &NodeData) -> Vec<bool> + Sync) }` — `eligible` bakes in visible effective classes and the cloud's own clip box, exactly as the app builds it for `run_filter`.
  - `#[derive(Clone, Debug)] pub struct CloudPoints { pub local_to_world: [[f64; 4]; 4], pub spacing: f64 /* world spacing of the finest level read */, pub levels_read: u32, pub points: Vec<Vec3> /* cloud-local, ordered by (node name, record) */ }`
  - `#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)] pub struct Region { pub ops: Vec<SelectOp>, pub clip: Option<(Vec3, Vec3, bool)> }` — target-local; empty = whole clouds.
  - `pub enum Event { Read { done: u64, total: u64 }, Iteration(IterationRow, Similarity) }` (`IterationRow` arrives in Task 3; add the variant then).
  - `pub fn load(cloud: &CloudInput, world_box: &Aabb, sample: u64, cancel: &CancelToken, on_event: &(dyn Fn(Event) + Sync)) -> crate::Result<CloudPoints>` — level ℓ* = the finest level whose nodes (levels 0..=ℓ*) with a world box intersecting `world_box` hold at most `sample` points in total (hierarchy counts, no reads; at least level 0); reads those nodes in parallel, keeps eligible points as f64, sorts by node name; `spacing = metadata.level_spacing(ℓ*) · |column 0 of local_to_world|`; `Read` after each node; cancel checked per node.
  - `pub(crate) fn check_region(region: &Region) -> crate::Result<()>` (refuses `Filter`), `pub(crate) fn in_region(region: &Region, target_local: Vec3) -> bool` (ops folded from `false` as `select.rs` does, then the clip box; empty ops = true), `pub(crate) fn sample_level(cloud: &CloudPoints, estimate: &Similarity, target_to_world: &[[f64; 4]; 4], region: &Region, h: f64) -> Vec<Vec3>` — world positions (`estimate ∘ local_to_world`) of in-region points voxel-subsampled on a world-origin grid of cell `h`: per cell the point nearest the cell centre, ties to the lower index, output in index order.
  - `synth.rs`: `pub fn building_tls(n: usize, station: Vec3, noise: f64, seed: u64) -> Vec<Vec3>`, `pub fn building_drone(n: usize, noise: f64, seed: u64) -> Vec<Vec3>`, `pub fn trees(n: usize, seed: u64) -> Vec<Vec3>`, `pub fn octree(points: &[Vec3], spacing: f64) -> (tempfile::TempDir, Octree)` (via `write_las` and `convert`, as `edit_filters.rs::fixture`), `pub fn cloud(points: Vec<Vec3>, spacing: f64) -> CloudPoints` (identity matrix, `levels_read` 1).
- Scene (fixed): footprint x 0–20, y 0–12; walls to z 6; gable roof, ridge along X at y 6, z 9; floor z 0; interior walls x 7 and x 14; ground z 0 over x −15–35, y −15–27 outside the footprint; three tree blobs (σ 1.5 m) at (−5, −5, 4), (25, 18, 5), (−8, 20, 3). TLS: every surface within 25 m of the station, kept with probability `min(1, (5/r)²)`, isotropic Gaussian noise. Drone: roof, ground and façades above z 3, uniform per area. Deterministic per seed (any small xorshift, as `random_cloud`).

- [ ] **Step 1: Write failing tests:**
  - sample.rs `region_folds_ops_like_select` — planes `Add(z ≤ 1)`, `Subtract(x ≤ 0)`, then `Invert`: four probe points match the hand fold; empty region keeps all; clip `(min, max, false)` drops inside points.
  - sample.rs `filter_ops_are_refused` — `Add(LayerKind::Filter(FilterSpec::RadiusOutlier { radius: 0.1, min_neighbours: 2 }))` → `A region takes lasso and plane shapes only.`
  - sample.rs `voxel_keeps_nearest_to_centre_ties_to_lower_index` — h 1: points `[0.4, 0.5, 0.5]`, `[0.6, 0.5, 0.5]` (tie), `[0.5, 0.9, 0.5]`, `[1.5, 0.5, 0.5]`: indices kept 0 and 3, in that order.
  - sample.rs `moving_region_maps_through_both_transforms` — target matrix translate (10, 0, 0), region `Add(plane x = 0, tolerance 0.5)`; moving points at local x 8 to 12 step 0.1, identity matrix and estimate: every sample has world x in [9.5, 10.5]; with estimate translate (1, 0, 0), in [9.5, 10.5] again and fewer points from the original 9.5–10.5 band.
  - register.rs `load_picks_the_finest_level_within_the_sample` — `building_tls(60_000, ..)` octree at spacing 1, matrix scale 1.5, box = everything, `sample` 20 000: node points over levels `0..levels_read` ≤ 20 000 and adding the next level exceeds it; `points.len()` equals that sum; `spacing == metadata.level_spacing(levels_read − 1) · 1.5`.
  - register.rs `load_keeps_only_eligible_points` — `eligible` rejects local z > 4 (standing in for hidden classes and deleted layers): no loaded point has z > 4 + 1e-6, and some were rejected.
  - register.rs `load_reads_only_nodes_touching_the_box` — box over x < 5 loads fewer points than the full box, and `Read` events end with `done == total`.
  - register.rs `synthetic_views_are_deterministic` — same seed equal output, other seed different; counts `n`; drone points within 0.1 m of an outer wall plane all have z > 2.9.
- [ ] **Step 2: Run** `cargo test -p cirrus-core register` — Expected: FAIL.
- [ ] **Step 3: Implement** per Interfaces.
- [ ] **Step 4: Run** gate, then `cargo test -p cirrus-core -- --ignored` — Expected: PASS (except the 2 known `potree_compat` fixture failures).
- [ ] **Step 5: Commit** `feat: sample registration clouds to a common spacing` with the PROGRESS row.

### Task 3: Normals and the fine alignment loop

**Files:**
- Create: `crates/cirrus-core/src/register/align.rs`
- Modify: `crates/cirrus-core/src/edits/filter.rs` (`Grid`, `key` → `pub(crate)`), `register/mod.rs`, `tests/register.rs`

**Interfaces:**
- Consumes: Tasks 1–2.
- Produces:
  - `#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)] pub struct Params { pub sample: u64, pub levels: u32, pub iterations: u32, pub max_start: f64, pub normal_radius: f64, pub normal_angle_deg: f64, pub planarity: f64, pub anchor_weight: f64, pub scale_bound: f64, pub estimate_scale: bool, pub keep_vertical: bool, pub converged_rotation_deg: f64, pub converged_translation: f64, pub converged_scale: f64, pub bootstrap_draws: u32, pub bootstrap_cells: u32, pub condition_limit: f64, pub seed: u64 }`, `impl Default` (Global Constraints), `pub fn validate(&self) -> crate::Result<()>`.
  - `#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)] pub struct Setup { pub region: Region, pub pairs: Vec<Pair>, pub start: PairSolve, pub params: Params }`
  - `#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)] pub struct IterationRow { pub level: u32, pub iteration: u32, pub scale_estimated: bool, pub h: f64, pub threshold: f64, pub correspondences: u64, pub moving_samples: u64, pub rmse: f64, pub overlap: f64, pub rotation_step_deg: f64, pub translation_step: f64, pub scale: f64 }`
  - `pub enum Stop { Converged, Limit, TooLittleOverlap }`, `pub struct LevelRun { pub level: u32, pub scale_estimated: bool, pub stop: Stop, pub iterations: u32 }`, `pub enum Role { Moving, Target }`, `pub struct SamplingRow { pub level: u32, pub cloud: Role, pub levels_read: u32, pub h: f64, pub points_read: u64, pub points_kept: u64 }`, `pub enum Which { Pairs, Refined }` — all `Clone, Copy, Debug, PartialEq, Serialize, Deserialize`.
  - `#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)] pub struct Refinement { pub pair_result: Similarity, pub refined: Similarity, pub offered: Which, pub d_eval: f64, pub d_final: f64, pub levels: Vec<LevelRun>, pub log: Vec<IterationRow>, pub sampling: Vec<SamplingRow>, pub warnings: Vec<String>, pub timings: Vec<(String, f64)> }` — Task 3 sets `offered = Refined`; Tasks 4 and 5 add fields.
  - `pub struct ResidualField` (finest-level planar target samples, oriented normals, grid, cutoff `d_eval`) with `pub fn cutoff(&self) -> f64` and `pub fn residuals(&self, local: &[[f32; 3]], local_to_world: &[[f64; 4]; 4]) -> Vec<f32>` — signed `n_q·(p − q)` to the nearest planar target sample within the cutoff, `f32::NAN` for none.
  - `pub fn refine_points(moving: &CloudPoints, target: &CloudPoints, setup: &Setup, cancel: &CancelToken, on_event: &(dyn Fn(Event) + Sync)) -> crate::Result<(Refinement, ResidualField)>`
  - `pub fn refine(moving: &CloudInput, target: &CloudInput, setup: &Setup, cancel: &CancelToken, on_event: &(dyn Fn(Event) + Sync)) -> crate::Result<(Refinement, ResidualField)>` — `load` both (region box per Decisions), then `refine_points`.
  - `timings` names: `load moving`, `load target`, `level {k} sampling`, `level {k} normals`, `level {k}`, `bootstrap` (Task 5).
- Algorithm (per level `k`, from the previous estimate `T`): sample both clouds (`sample_level`, moving under `T`); `E` = moving samples at `h_final` under the pair result, taken once before level 0. Normals: PCA within `normal_radius·h_k` on a `filter::Grid` of that cell, ≥ 6 neighbours, planar if `λ_min ≤ planarity·Σλ`. Correspondence: nearest planar target sample within `d` (27-cell scan; rebuild the target grid with cell `d` when `d` falls below half the cell), accepted if the moving sample has a normal and `|n_p·n_q| ≥ cos(angle)`. Unknowns `[ωx, ωy, ωz, τx, τy, τz, σ]` (keep vertical drops `ωx, ωy`; σ is in Task 5); centred point `x`: plane row `J = [x × n, n, n·x]`, `r = n·(x − q)`, Tukey `w = (1 − (r/d)²)²`; anchors: per pair three rows `J = [x × e_i, e_i, e_i·x]`, `r = (x − r_j)_i`, each with weight `α·W·(1/p_j²)/Σ(1/p²)` (`W` = sum of plane weights). Solve `A·δ = −b` (Cholesky), update `x ← e^σ·R(ω)·x + τ`, compose into `T`, log the row, emit `Event::Iteration(row, T)`, shrink `d`, test stop. Sums over 4096-point chunks, reduced in chunk order.

- [ ] **Step 1: Write failing tests:**
  - align.rs `params_default_matches_the_spec` — every default of Global Constraints; `validate` refuses `sample 10_000` with `sample must be 20000 to 2000000, not 10000.` and `scale_bound 0.2`.
  - align.rs `normals_on_plane_corner_and_blob` — 20×20 grid on z = 0 (h 0.1): normals ±Z within 1e-9, all planar; points within 0.15 of the edge of two perpendicular planes are not planar; a 3D blob has no planar point; a point with 5 neighbours has no normal.
  - align.rs `thresholds_follow_builder_check_1` — `(max_start 0.2, pairRMSE 0.1, h0 0.01) → 0.2`; `(0.2, 0.001, 0.01) → 0.04`; `(0.02, 0.001, 0.01) → 0.02`; floor `min(2·h, d)` with `d < 2h` equals `d`.
  - register.rs `tls_pair_recovers_the_transform` — `building_tls(40_000, (−8, −6, 1.5), 0.002, 1)` cropped to x < 13 as target, `building_tls(40_000, (28, 18, 1.5), 0.002, 2)` cropped to x > 7 and moved by the inverse truth (rotation 0.2 rad about Z and 0.01 rad about X, t (0.5, −0.3, 0.1)) as moving, both clouds and the building box first offset by (1e6, 2e6, 50); `synth::cloud(.., 0.1)`; start = truth perturbed by 1° about (1, 2, 3)/√14 and (0.03, −0.04, 0) about the building centre; 4 exact pairs at building corners (σ 0.002); `keep_vertical` false: refined vs truth moves the 8 building-box corners by < 1 mm and differs by < 0.01°.
  - register.rs `no_overlap_stops_with_pair_result` — moving shifted 50 m away: `levels[0].stop == TooLittleOverlap`, `refined == pair_result`, warning `Too little overlap at level 1 of 3: stopped with the last good estimate.`, `serde_json` round trip equals.
  - register.rs `zero_precision_picks_stay_finite` — the TLS case with all σ 0 and pair 2 duplicated: every log number finite, result within 1 mm.
  - register.rs `cancel_returns_cancelled` — cancel set inside `on_event` on the first `Iteration` → `Err(Error::Cancelled)`; set on the first `Read` of `refine` → `Err(Error::Cancelled)`.
  - register.rs `refine_on_octrees_aligns_two_scans` — the TLS pair (30 000 each, no offset) as octrees, `sample` 20 000, levels 2: first event is `Read`, an `Iteration` event's row equals a `log` row, result within 2 mm and 0.02°.
  - register.rs `residuals_are_signed_and_missing_is_nan` — field from the TLS result: a target-wall point pushed 5 mm along its normal gives ±0.005 within 1e-3 and the opposite push the opposite sign; a point 10 m away gives NaN.
- [ ] **Step 2: Run** `cargo test -p cirrus-core register` — Expected: FAIL.
- [ ] **Step 3: Implement** per Interfaces.
- [ ] **Step 4: Run** gate — Expected: PASS.
- [ ] **Step 5: Commit** `feat: refine registration with coarse-to-fine point-to-plane` with the PROGRESS row.

### Task 4: Scores and the never-worse guard

**Files:**
- Create: `crates/cirrus-core/src/register/quality.rs`
- Modify: `register/align.rs`, `register/mod.rs`, `tests/register.rs`

**Interfaces:**
- Consumes: Task 3 `ResidualField`, `E`, `d_eval`, `d_final`.
- Produces:
  - `#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)] pub struct Histogram { pub half_width: f64, pub bins: Vec<u64> /* 61 over ±half_width */, pub under: u64, pub over: u64, pub median_abs: f64, pub p95_abs: f64 }`
  - `#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)] pub struct Quality { pub score: f64, pub rmse: f64, pub overlap: f64, pub correspondences: u64, pub pair_rmse: f64, pub pair_errors: Vec<f64>, pub histogram: Histogram }`
  - `Refinement` gains `pub quality_pairs: Quality, pub quality_refined: Quality, pub pair_slack: f64`.
  - `pub(crate) fn quality(field: &ResidualField, e: &[Vec3], transform: &Similarity, d_final: f64, pairs: &[Pair]) -> Quality` — `score = √(mean over E of min(r², d_eval²))`, a point without a target within `d_eval` counting `d_eval`, empty `E` → `d_eval`; `rmse`, `overlap`, `correspondences` over E points with a planar target within `d_final`; histogram of signed `r` within `d_eval`.
  - Guard: `offered = Refined` iff `score_refined ≤ score_pairs` and `pair_rmse_refined ≤ max(pair_rmse_pairs, pair_slack)`, `pair_slack = 2·√(mean p_j²)`; else `Pairs` plus the matching warning (score arm first).

- [ ] **Step 1: Write failing tests:**
  - quality.rs `score_truncates_and_counts_misses` — target plane z = 0 (grid h 0.01, planar), `d_eval` 0.1, E at heights 0.01, −0.03, 0.2, 0.5: `score == √((1e-4 + 9e-4 + 0.01 + 0.01)/4)` within 1e-9; `d_final` 0.05: `correspondences 2`, `overlap 0.5`, `rmse == √((1e-4 + 9e-4)/2)`.
  - quality.rs `histogram_bins_and_percentiles` — residuals −0.1, 0, 0.0333, 0.1 with half width 0.1: 61 bins `[low, high)` with the last closed, so the counts land in bins 0, 30, 40 and 60; `median_abs == 0.0333` and `p95_abs == 0.1` (nearest rank).
  - register.rs `guard_accepts_an_improvement` — the Task 3 TLS case: `offered == Refined`, `quality_refined.score < quality_pairs.score`.
  - register.rs `guard_rejects_a_drifting_corridor` — corridor along X (floor and two walls, 30 m) plus a cross wall at x 15 in the target and x 15.05 in the moving cloud, 4 exact pairs on the corridor walls (σ 0.002), `anchor_weight` 0, levels 1, h 0.02: `offered == Pairs`, `quality_refined.pair_rmse > pair_slack`, warning ends `Keeping the pair result.`
  - register.rs `never_worse_over_200_cases` — seeds 0..200: random yaw ≤ 3°, translation ≤ 10 cm, pick noise σ 1–5 mm, overlap 10–80 % (crop), density ratio 1–50 (drone or thinned TLS), clouds ≤ 3 000 points, levels 2: `S(offered) ≤ S(pairs)` always; every crop keeps walls facing both X and Y, so all cases count as well-conditioned, and `S(refined) < S(pairs)` in ≥ 95 % of them. Mark `#[ignore]` only if it exceeds 30 s in debug.
- [ ] **Step 2: Run** `cargo test -p cirrus-core register` — Expected: FAIL.
- [ ] **Step 3: Implement** per Interfaces.
- [ ] **Step 4: Run** gate — Expected: PASS.
- [ ] **Step 5: Commit** `feat: score registration results and refuse a worse refine` with the PROGRESS row.

### Task 5: Bootstrap σ, degeneracy and bounded scale

**Files:**
- Modify: `register/quality.rs`, `register/align.rs`, `register/linalg.rs` (`SplitMix64`), `register/mod.rs`, `tests/register.rs`

**Interfaces:**
- Consumes: Tasks 3–4.
- Produces:
  - `pub const PRNG: &str = "splitmix64";` and `pub(crate) struct SplitMix64(u64)` with `next_u64`.
  - `pub enum Direction { AlongX, AlongY, AlongZ, AboutX, AboutY, AboutZ }`
  - `#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)] pub struct ScaleReport { pub pair_scale: f64, pub estimate: f64, pub sigma: f64, pub bound: f64, pub bound_hit: bool, pub significant: bool, pub score_scaled: f64, pub score_fixed: f64 }`
  - `Refinement` gains `pub sigma: [Option<f64>; 7] /* rx, ry, rz in degrees, tx, ty, tz in metres, scale */, pub condition: f64, pub weak: Option<Direction>, pub scale: Option<ScaleReport>`.
- Bootstrap: at the final estimate and threshold of the chosen finest run, accumulate plane rows per block (world grid, cell = E bounding-box diagonal / `bootstrap_cells`, blocks in sorted key order); `bootstrap_draws` resamples with replacement (`SplitMix64(seed)`, `next % blocks`), anchors added unchanged, solve each; σ = population standard deviation of each parameter over draws (scale σ = `s·σ_logs`).
- Degeneracy: eigen-decompose the rotation-translation block of the final surface-only normal matrix with rotation columns divided by the region radius (half the E box diagonal); `condition = λ_max / max(λ_min, 1e-12·λ_max)`; above `condition_limit`, `weak` = the largest component of the weakest eigenvector and its warning.
- Scale (estimate on): levels `0..L−1` fixed at `s_pairs = start.transform.scale`; the finest level runs twice from the same start, scaled and fixed; each scaled step is clamped to `|s/s_pairs − 1| ≤ scale_bound` (`bound_hit`, warning); `significant = |s − s_pairs| > 2σ`; refined = scaled run iff significant and `score_scaled ≤ score_fixed`, else the fixed run plus the "not significant" warning (builder-check 2). Log rows of both runs, marked by `scale_estimated`.

- [ ] **Step 1: Write failing tests:**
  - linalg.rs `splitmix64_matches_reference` — seed 0: first three outputs `0xE220A8397B1DCDAF`, `0x6E789E6AA1B965F4`, `0x06C45D188009454F`.
  - register.rs `bootstrap_sigma_is_small_and_seeded` — the TLS case: every estimated σ finite, > 0, rotation σ < 0.01°, translation σ < 1 mm; `sigma[0..2]` `None` with keep vertical; same seed same σ, seed + 1 different σ.
  - register.rs `wall_and_floor_warn_along_x` — a 30 m wall (normal Y) plus floor, both long along X, `anchor_weight` 0: `weak == Some(AlongX)`, `condition > 1e3`, warning `Weakly constrained along X (long flat wall). Add a region with another wall or a pair along X.`; the full building has `weak == None`.
  - register.rs `drone_scale_is_recovered` — target TLS (σ 2 mm), moving `building_drone(4_000, 0.02, 3)` with truth scale 1.01 and `s_pairs` = 1.01·1.003, estimate on: `|estimate − 1.01| ≤ 2·sigma`, `significant`, no "not significant" warning.
  - register.rs `scale_bound_clamps_and_warns` — truth scale 1.05, `s_pairs` 1.0, bound 0.02: `estimate == 1.02` within 1e-12, `bound_hit`, warning `Scale hit its ±2 % bound. The estimate is not trustworthy; check the pairs or widen the bound.`
  - register.rs `insignificant_scale_keeps_the_pair_scale` — truth scale = `s_pairs` = 1.0: `refined.scale == 1.0`, `!significant`, warning starts `Scale not significant: kept the pair scale 1.0000000 (with scale`.
  - register.rs `#[ignore] scale_sigma_is_calibrated` — 20 seeded noise draws of the drone case: the mean reported σ is within a factor 2 of the standard deviation of the 20 estimates.
- [ ] **Step 2: Run** `cargo test -p cirrus-core register` — Expected: FAIL.
- [ ] **Step 3: Implement** per Interfaces.
- [ ] **Step 4: Run** gate, then `cargo test -p cirrus-core scale_sigma_is_calibrated -- --ignored` — Expected: PASS.
- [ ] **Step 5: Commit** `feat: report registration uncertainty, degeneracy and scale` with the PROGRESS row.

### Task 6: Determinism and performance

**Files:**
- Modify: `tests/register.rs` (and any engine fix the tests expose)

**Interfaces:**
- Consumes: `refine`, `Refinement` (all tasks).

- [ ] **Step 1: Write tests:**
  - register.rs `runs_are_bit_identical_across_threads` — the octree TLS case with scale on: run twice in a 1-thread `rayon::ThreadPool` and once in an 8-thread pool; with `timings` cleared, the three `serde_json::to_string` outputs are equal.
  - register.rs `#[ignore] register_performance` — `building_tls(1_500_000, ..)` target and `building_drone(300_000, ..)` moving (with trees) as octrees, defaults: in release builds assert pair solve of 100 pairs < 50 ms, first event < 1 s after the call, `load *` + `level * sampling` + `level * normals` < 3 s, sum of `level {k}` < 5 s, and a second run cancelled on its first finest-level `Iteration` returns within 500 ms; in debug builds print the timings and return. Print every timing either way.
- [ ] **Step 2: Run** `cargo test -p cirrus-core runs_are_bit_identical` and `cargo test -p cirrus-core --release register_performance -- --ignored --nocapture` — Expected: PASS; fix the engine (not the thresholds) if not, and record the timings in PROGRESS (builder-check 5: if the 5 s target is missed after a fix attempt, record the measurement and leave `kiddo` as a later decision).
- [ ] **Step 3: Run** gate, then `cargo test --workspace --no-fail-fast -- --ignored` — Expected: PASS except the 2 known `potree_compat` fixture failures.
- [ ] **Step 4: Commit** `test: pin registration determinism and performance` with the PROGRESS row and the timings.
