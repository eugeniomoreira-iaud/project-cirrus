# Plan 04 — Noise filters Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Statistical Outlier Removal, Radius Outlier Removal and small-cluster removal on the full-resolution cloud, whose hits become the pending selection, with declared science in the filter dialog and Help → Filters.

**Architecture:** A filter is a new selection shape, `LayerKind::Filter(FilterSpec)`. Its hits are computed by a full-resolution job in `cirrus-core` that splits space into tiles cut from the octree, reads each tile plus a margin, and searches neighbours in a voxel hash. `select` then folds the precomputed hits like any lasso or plane, so Shift/Alt refinement, Delete, Assign, undo and saving reuse plan 03 unchanged.

**Tech stack:** Rust; rayon (already in cirrus-core); egui 0.33 for the menus and dialog. No new dependencies.

**Spec:** [editing-classes-design.md](../../../specs/done/round-03/editing-classes-design.md) §2.4–2.5, §4, §6 (6.3, 6.4), §7.5, §11, as amended by [editing-ux-design.md](../../../specs/done/round-03/editing-ux-design.md) (select-first).

## Owner decisions (2026-12-11)

- A finished filter's hits become the **pending selection** (highlight colour, not red), with the plan-03 action bar. Shift/Alt with Run add or subtract, as with the lasso. This replaces §6.3's "red preview, apply or discard".
- Deletion class names: `Deleted — Statistical outlier #N`, `Deleted — Radius outlier #N`, `Deleted — Small cluster #N`. Mixed shapes stay `Deleted — Selection #N`.
- UI: a **Filters** menu opens one dialog per filter. A **Help** menu has **Filters…**, a window listing every filter record.

## Global Constraints

- Filters run on the full resolution (the union of every node's points), never on the loaded level of detail.
- Only eligible points take part: effective class visible and kept by the clip box. Ineligible points are neither hits nor neighbours.
- Deterministic: the same parameters, source and lower layers give the same hits regardless of tile size, thread count or run.
- Results equal a whole-cloud search: tile margins are r (ROR), adaptive (SOR) and `M · v · √3` (small cluster).
- SOR: for each point, mean distance to its k nearest eligible neighbours (excluding itself); hit when mean > μ + n·σ over all eligible points' means. Points with fewer than k neighbours in the cloud use the neighbours they have; a point with none is a hit and is left out of μ and σ.
- ROR: hit when fewer than N other eligible points lie within distance r (inclusive).
- Small cluster: occupied voxels of edge v, 26-connected; hit when its component holds fewer than M eligible points. Voxel grid anchored at the cloud's local origin: `floor(p / v)`.
- Defaults: SOR k = 6, n = 1.0; ROR r = 4·s, N = 4; small cluster v = 2·s, M = 50, where `s = metadata.level_spacing(metadata.hierarchy.depth)`. Limits: k 1–100, n 0.1–10, N 1–1000, M 2–1 000 000, r and v > 0 and ≤ `cube_edge`.
- Memory: a tile reads at most `TILE_POINTS = 4_000_000` owned points plus its margin; tiles run in parallel on rayon's pool. No spill to disk.
- Filter hits are cached per job input, so adding a lasso after a filter does not recompute the filter.
- Copy (exact): menu `Filters`; menu items `Statistical outlier removal…`, `Radius outlier removal…`, `Small-cluster removal…`; dialog button `Run` (tooltip `Shift adds to the selection, Alt subtracts`); `Help` → `Filters…`; status while running `"Filtering — {p} %"`; no cloud: `"Select a cloud to edit."`.
- Layer magic stays `CIRLYR02` (the spec is JSON; a new variant is a new key). Scene version stays 3.
- Gate per AGENTS.md; fixture tests may be `#[ignore]` only if slower than 2 s.

## Review Focus

- A cloud whose points sit only in interior nodes and empty octants (ancestors with sparse children): every point must still be owned by exactly one tile — test `ancestor_points_in_empty_octants_are_owned` (Task 2).
- Hidden or deleted points next to a kept point must not count as its neighbours — test `hidden_points_are_not_neighbours` (Task 3).
- Changing the clip box or class visibility while a filter selection is pending must recompute the filter, not reuse the cache — test `cache_misses_when_visibility_changes` (Task 5).
- A filter on a cloud with fewer than k points (or one point) must finish without panicking — test `tiny_clouds_finish` (Task 3).
- Very large parameters (radius near the cloud size, M above the point count) must finish within the memory bound: the margin is clamped to the cloud bbox — test `huge_parameters_finish` (Task 4).

---

### Task 1: Filter shape in layers and the fold (`cirrus-core`)

**Files:**
- Modify: `crates/cirrus-core/src/edits/layer.rs`, `crates/cirrus-core/src/edits/select.rs`, `crates/cirrus-core/src/edits/mod.rs`
- Create: `crates/cirrus-core/src/edits/filter.rs` (types only in this task)
- Modify (callers, pass `&[]`): `crates/cirrus-app/src/edits.rs`, `crates/cirrus-app/src/scene.rs` (the `commit_selection` name match)
- Test: `crates/cirrus-core/tests/edit_select.rs`, `crates/cirrus-core/tests/edit_layers.rs`

**Interfaces:**
- Produces:
  - `#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)] pub enum FilterSpec { StatisticalOutlier { k: u32, n: f64 }, RadiusOutlier { radius: f64, min_neighbours: u32 }, SmallCluster { voxel: f64, min_points: u32 } }` in `edits/filter.rs`, re-exported from `edits`.
  - `FilterSpec::name(&self) -> &'static str` → `"Statistical outlier"`, `"Radius outlier"`, `"Small cluster"`.
  - `LayerKind::Filter(FilterSpec)`.
  - `pub type FilterHits = [(FilterSpec, Arc<Members>)];` and a new `select` parameter `filters: &FilterHits`, inserted right after `spec`. For a `Filter` op, a point hits when the entry with an equal spec has the point's node and index in its members; a missing entry is an `Error::Invalid("filter hits missing")`.
  - App: deletion name uses `FilterSpec::name()` for filter ops (mixed shapes → `"Selection"`).
- [ ] **Step 1: Write failing tests:** `filter_op_folds_precomputed_hits` (3×3 grid; hits = indices {0, 4} of `r`; ops `[Add(Filter(sor))]` → `[0, 4]`; `[Add(Filter(sor)), Subtract(lasso around index 4)]` → `[0]`; `[Add(Filter(sor)), Invert]` → the other seven); `missing_filter_hits_fail`; `filter_layer_round_trips` (write/read a layer whose spec holds all three variants).
- [ ] **Step 2: Run** `cargo test -p cirrus-core edit_` — Expected: compile FAIL.
- [ ] **Step 3: Implement** per Interfaces; app callers pass `&[]` and gain the name arm.
- [ ] **Step 4: Run** gate — Expected: PASS.
- [ ] **Step 5: Commit** `feat: add the filter selection shape` with the PROGRESS row.

### Task 2: Tiles and regions (`cirrus-core`)

**Files:**
- Create: `crates/cirrus-core/src/edits/tiles.rs`
- Modify: `crates/cirrus-core/src/format/node.rs` (`Aabb::intersects`, `Aabb::expanded`)
- Test: `crates/cirrus-core/tests/edit_filters.rs` (new; its fixture converts `common::random_cloud` through the converter into a real multi-level octree)

**Interfaces:**
- Produces:
  - `pub struct Tile { pub bbox: Aabb }` (global coordinates, half-open `[min, max)` except at the cloud bbox's max faces).
  - `pub fn tiles(octree: &Octree, max_points: u64) -> Result<Vec<Tile>>` — cut the octree: descend from the root while the subtree's total `num_points` exceeds `max_points` and the node has children; every octant of a split node becomes a tile (an octant with no child node is a tile too, so ancestor points there are owned). Order: DFS, child-index order.
  - `pub struct RegionPoint { pub node: Arc<str>, pub index: u32, pub position: [f64; 3], pub owned: bool }` (position local).
  - `pub fn region(octree: &Octree, tile: &Tile, margin: f64, eligible: &(dyn Fn(&str, &NodeData) -> Vec<bool> + Sync), cancel: &CancelToken) -> Result<Vec<RegionPoint>>` — reads every node whose bbox intersects `tile.bbox.expanded(margin)` (DFS with pruning), keeps eligible points inside that box; `owned` = inside `tile.bbox`. Margin is clamped so the box never exceeds the root bbox.
  - `pub const TILE_POINTS: u64 = 4_000_000;`
- [ ] **Step 1: Write failing tests:** `every_point_is_owned_once` (fixture of 20 000 points, `tiles(.., 1_000)`; over all tiles, owned `(node, index)` pairs are unique and number `metadata.points`); `ancestor_points_in_empty_octants_are_owned` (points clustered in one octant plus a few outliers elsewhere); `region_holds_the_margin` (a tile's region with margin m contains every point within m of an owned point, by brute force).
- [ ] **Step 2: Run** `cargo test -p cirrus-core --test edit_filters` — Expected: FAIL.
- [ ] **Step 3: Implement** per Interfaces. Node bboxes are global; positions are local: compare in one frame (`local = global − metadata.offset`).
- [ ] **Step 4: Run** gate — Expected: PASS.
- [ ] **Step 5: Commit** `feat: split the cloud into filter tiles` with the PROGRESS row.

### Task 3: Radius and statistical outlier removal (`cirrus-core`)

**Files:**
- Modify: `crates/cirrus-core/src/edits/filter.rs`
- Test: `crates/cirrus-core/tests/edit_filters.rs`

**Interfaces:**
- Consumes: Task 2 `tiles`, `region`, `TILE_POINTS`.
- Produces: `pub fn run_filter(octree: &Octree, filter: &FilterSpec, eligible: &(dyn Fn(&str, &NodeData) -> Vec<bool> + Sync), tile_points: u64, cancel: &CancelToken, progress: &(dyn Fn(u64, u64) + Sync)) -> Result<Members>` (small cluster returns `Error::Invalid` until Task 4). Progress counts owned points processed; SOR's two passes each count once, so `total = 2 × eligible points`.
- Neighbour search inside a region: a voxel hash `HashMap<[i64; 3], Vec<u32>>` with cell edge r (ROR) or the region's mean spacing (SOR, k-NN by growing shells until the k-th distance is below the next shell's distance).
- SOR margin: start at `2 · s`; a tile whose owned point has its k-th distance greater than its distance to the region boundary is redone with double the margin, up to the root bbox.
- SOR statistics: per-tile `(count, Σ mean, Σ mean²)` in f64, summed in tile order; σ is the population standard deviation. Pass 2 recomputes means (nothing per point is kept between passes).
- [ ] **Step 1: Write failing tests:** `ror_matches_brute_force` and `sor_matches_brute_force` (2 000 random points plus 20 far outliers, against an O(n²) reference in the test); `results_do_not_depend_on_tile_size` (`tile_points` 100 vs `TILE_POINTS`); `hidden_points_are_not_neighbours` (an outlier with a hidden point beside it is still a ROR hit); `tiny_clouds_finish` (1 and 3 points, SOR k = 6: no panic; a single point is a hit); `cancel_stops_the_filter`.
- [ ] **Step 2: Run** — Expected: FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run** gate — Expected: PASS.
- [ ] **Step 5: Commit** `feat: add radius and statistical outlier removal` with the PROGRESS row.

### Task 4: Small-cluster removal (`cirrus-core`)

**Files:**
- Modify: `crates/cirrus-core/src/edits/filter.rs`
- Test: `crates/cirrus-core/tests/edit_filters.rs`

**Interfaces:**
- Consumes: Task 3 `run_filter`.
- Algorithm per tile: margin `M · v · √3` (clamped to the root bbox); union-find over the region's occupied voxels with 26-connectivity; an owned point is a hit when its component's eligible point count is below M. A component touching the region boundary is never small (it reaches the margin, so it holds at least M voxels).
- [ ] **Step 1: Write failing tests:** `small_clusters_match_brute_force` (two dense blobs of 500 points and five clusters of 3 points; M = 10 → exactly the 15 points); `results_do_not_depend_on_tile_size` extended to this filter; `huge_parameters_finish` (v = cloud size and M above the point count: every point is a hit and the run finishes).
- [ ] **Step 2: Run** — Expected: FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run** gate — Expected: PASS.
- [ ] **Step 5: Commit** `feat: add small-cluster removal` with the PROGRESS row.

### Task 5: Filter jobs in the app (`cirrus-app` state)

**Files:**
- Modify: `crates/cirrus-app/src/edits.rs` (`EditJobs`), `crates/cirrus-app/src/scene.rs`, `crates/cirrus-app/src/app.rs` (`selection_count`, status)
- Test: `crates/cirrus-app/src/edits.rs` unit tests

**Interfaces:**
- Consumes: Tasks 1–4 `FilterSpec`, `run_filter`, `select(.., filters, ..)`.
- Produces:
  - A job whose spec holds a `Filter` op skips the loaded pass. Its single pass first computes the hits of every distinct filter op (reported as `Progress`, first 80 % of `total`), then runs `select` with them (last 20 %).
  - `EditJobs` keeps the last job's filter hits, `Vec<(FilterKey, Arc<Members>)>` (one entry per distinct filter op, replaced by each job), where `FilterKey = (cloud: u64, filter: FilterSpec, visible: Vec<ClassIndex>, clip: Option<..>, below: Vec<(u64, LayerState)>)` and `below` = `EditStack::fingerprint(cloud, id)` (states of the cloud's layers with a lower id).
  - `selection_count()` while a filter job runs: `"Filtering — {p} %"`.
- [ ] **Step 1: Write failing tests:** `filter_selection_skips_the_loaded_pass` (no `Node` event before the filter finishes); `adding_a_lasso_reuses_the_filter` (second job with `[Filter, Subtract(lasso)]` reports no filter progress); `cache_misses_when_visibility_changes`; `filter_delete_names_the_filter` (`commit_selection(None)` → `Deleted — Radius outlier #1`).
- [ ] **Step 2: Run** `cargo test -p cirrus-app edits` — Expected: FAIL.
- [ ] **Step 3: Implement.** Cancellation is checked per tile and per node read, since restarts (clip drags) cancel often. A resumed incomplete layer holding a filter op recomputes it through the same path. Eligibility for the filter = the spec's `visible` and `clip` over `EditStack::merged(cloud, node, .., Some(id))`, the same function `select` uses.
- [ ] **Step 4: Run** gate — Expected: PASS.
- [ ] **Step 5: Commit** `feat: run filters as selection jobs` with the PROGRESS row.

### Task 6: Filters menu, dialog and declared science (`cirrus-core` records, `cirrus-app` UI)

**Files:**
- Create: `crates/cirrus-core/src/edits/filter_info.rs` (records, reused by plan 05's report), `crates/cirrus-app/src/app/filter_dialog.rs`
- Modify: `crates/cirrus-app/src/app/panels.rs` (title bar: `Filters` and `Help` menus), `crates/cirrus-app/src/app.rs` (`mod filter_dialog`, dialog state)
- Test: `filter_info.rs` unit tests

**Interfaces:**
- Produces:
  - `pub struct Citation { pub authors: &'static str, pub title: &'static str, pub venue: &'static str, pub year: u16, pub link: &'static str }`
  - `pub struct ParameterInfo { pub name: &'static str, pub unit: &'static str, pub help: &'static str }`
  - `pub struct FilterInfo { pub name: &'static str, pub description: &'static str, pub removes: &'static str, pub misses: &'static str, pub parameters: &'static [ParameterInfo], pub citations: &'static [Citation] }`
  - `pub fn filter_info(filter: &FilterSpec) -> &'static FilterInfo`; `pub const FILTERS: [&FilterInfo; 3]`.
  - `pub fn default_filter(kind: usize, metadata: &Metadata) -> FilterSpec` (defaults from Global Constraints).
- Citations: the three in spec §6.4. Before committing, check each DOI or URL resolves (web fetch) and that authors, title, venue and year match the publisher's page; correct the record and say so in the report if not.
- Dialog: title = filter name; description, removes, misses; one row per parameter (DragValue within the limits, unit, help as tooltip; length parameters in scene units); citations as text with the link; `Run` with the Shift/Alt modifiers through `op_for`; disabled with `"Select a cloud to edit."` when no cloud is selected. Run calls `Scene::select(key, op, replace)` then `restart_selection`, like the lasso.
- Help → Filters…: a window with every record, same layout without parameters.
- [ ] **Step 1: Write failing tests:** `every_filter_has_a_record` (record names are `"Statistical outlier removal"`, `"Radius outlier removal"`, `"Small-cluster removal"`; parameter count matches the variant's fields; each record has ≥ 1 citation with a non-empty link); `defaults_follow_the_cloud_spacing`.
- [ ] **Step 2: Run** — Expected: FAIL.
- [ ] **Step 3: Implement** records, dialog, menus.
- [ ] **Step 4: Run** gate and `cargo build -p cirrus-app` — Expected: PASS.
- [ ] **Step 5: Manual smoke** (owner): run each filter on a real scan; hits highlight; Alt-Run with ROR removes part of an SOR selection; Delete → `Deleted — Statistical outlier #N` row; Help → Filters shows all three with citations; toggling a class while a filter selection is pending recomputes it.
- [ ] **Step 6: Commit** `feat: add the filters menu and dialog` with the PROGRESS row (`smoke pending` until Step 5 passes).
