# Plan 02 — Edit layers, lasso and 3-point plane

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Select points with a screen lasso or a 3-point plane and assign them
to a class or delete them, as non-destructive edit layers with undo, saved
beside the scene.

**Architecture:** `cirrus-core` gains an `edits` module: layer data, its file
format, the merge rule and the full-resolution selection job (lasso and plane
tests over every octree node, on a rayon pool, with cancel and progress). The
renderer accepts a per-cloud class overlay that replaces the per-point class
index when a node is read, and can reload named nodes. The app adds two tools,
a job queue, deletion classes, undo commands and scene format 3.

**Tech Stack:** Rust, rayon, glam (DVec3/DMat4), wgpu/WGSL, egui.

**Spec:** [editing-classes-design.md](../../../specs/done/round-03/editing-classes-design.md),
sections 5.2, 6 (6.1, 6.2, visible-only rule), 7.2–7.7, 10. Filters are plan
03, export plan 04.

## Global Constraints

- Point identity: `(cloud, node name, index within node)`; node name is the
  octree path (`r`, `r0`, `r07`…). Never store `NodeId`.
- Merge rule: a point's effective class is the target of the **last** layer
  that contains it, else its source code.
- Tools act only on points that are visible (effective class visible) and not
  removed by the clip box, at the moment the edit is created. A layer stores
  that visibility snapshot and is never recomputed when earlier layers change.
- Class index space: 0–255 = LAS codes; 256+ = deletion classes, one per
  deleting layer, named `Deleted — <Kind> #<n>` (kind `Lasso` or `Plane`),
  default hidden and not exported.
- Lasso and plane geometry is converted to cloud-local coordinates at creation
  (spec 7.7); moving the cloud later never changes members.
- Layer files: `<scene>.cirrus-edits/<layer id>.layer`, written temp + rename.
  **Decided here:** before a scene is first saved, layers live in a session
  temp folder and are copied into the edits folder on first save.
- Layers are disabled (not applied) when their cloud's `SourceIdentity` no
  longer matches; the UI says so.
- Edit jobs run one at a time; memory beyond tier caches ≤ 2 GiB; per-node
  members stored as sorted `u32` lists or a bitmap, whichever is smaller.
- Scene format version 3 (reads 1–3).
- Gate: `cargo fmt --all --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace`; GPU tests `#[ignore]`d.

## Review Focus

1. A lasso drawn while the clip box hides half the cloud → only unclipped
   points selected (Task 3 test).
2. A second lasso over points already deleted by the first → they stay in the
   first deletion class; undoing the first restores them, the second layer
   unchanged (Task 1 + Task 3 tests).
3. Cloud moved after a lasso → same members, and the lasso drawn after the
   move uses the new transform (Task 3 test).
4. Collinear 3-point pick → rejected with "The three points are in a line."
   (Task 3 test, Task 5 UI).
5. Save mid-job, reopen → job resumes; cancel → no layer file left
   (Task 5 test).

---

### Task 1: Layer model, file format and merge rule (`cirrus-core`)

**Files:**
- Create: `crates/cirrus-core/src/edits/mod.rs`, `edits/layer.rs`, `edits/members.rs`
- Modify: `crates/cirrus-core/src/lib.rs`
- Test: unit tests in each file; `crates/cirrus-core/tests/edit_layers.rs`

**Interfaces (produces):**
- `pub type ClassIndex = u32;`
- `pub enum LayerKind { Lasso(LassoGeometry), Plane(PlaneGeometry) }` (filters add variants in plan 03)
- `pub struct LassoGeometry { pub polygon: Vec<[f64; 2]>, pub local_to_clip: [[f64; 4]; 4], pub viewport: [u32; 2] }` — polygon in physical pixels, top-left origin; `local_to_clip` = view-projection × translate(−camera origin) × cloud local-to-world, so the test needs no transform later
- `pub struct PlaneGeometry { pub point: [f64; 3], pub normal: [f64; 3], pub tolerance: f64 }` — cloud-local, unit normal
- `pub struct LayerSpec { pub id: u64, pub kind: LayerKind, pub target: ClassIndex, pub visible: Vec<ClassIndex>, pub clip: Option<([f64;3],[f64;3],bool)> }`
- `pub struct Members` — per node name: `fn insert(&mut self, node: &str, node_points: u32, indices: Vec<u32>)` (sorted; `node_points` sizes the bitmap — added in Task 1), `fn get(&self, node: &str) -> Option<NodeMembers<'_>>`, `fn point_count(&self) -> u64`, `fn nodes(&self) -> impl Iterator<Item = &str>`; `NodeMembers::contains(index) -> bool` and `iter()`; storage switches to bitmap when `count * 4 > ceil(node_points / 8)`
- `pub struct Layer { pub spec: LayerSpec, pub members: Members, pub complete: bool }`
- `pub fn write_layer(path: &Path, layer: &Layer) -> Result<(), CoreError>` (temp + rename) and `pub fn read_layer(path: &Path) -> Result<Layer, CoreError>`; format: magic `b"CIRLYR01"`, `u32` JSON length + JSON of `spec` and `complete`, then per node: `u16` name length, name, `u8` encoding (0 list, 1 bitmap), `u32` node point count, `u32` payload length, payload (little-endian)
- `pub fn merge_classes(base: &[u8], node: &str, layers: &[&Layer]) -> Vec<ClassIndex>` — last containing layer wins

- [ ] **Step 1: Write failing tests**
  - `members_pick_the_smaller_encoding`: 3 of 1,000 points → list; 900 of 1,000 → bitmap; both `contains` and `iter` agree.
  - `layer_round_trips_through_file`: lasso layer with 2 nodes, incomplete → `read_layer` equals the original; a truncated file and a wrong magic return errors, not panics.
  - `merge_takes_the_last_containing_layer`: base `[2,2,2]`; layer A (target 300) has `{0,1}`, layer B (target 6) has `{1}` → `[300,6,2]`; with only B → `[2,6,2]`.
  - `merge_ignores_other_nodes`: layer on `r0` leaves `r1` at base.

- [ ] **Step 2: Run and see them fail** — `cargo test -p cirrus-core edits`; Expected: FAIL.
- [ ] **Step 3: Implement** the types and functions above.
- [ ] **Step 4: Run tests and gate** — Expected: PASS.
- [ ] **Step 5: Commit** `feat: add edit layer model and file format` with the PROGRESS row.

### Task 2: Wide class indices and deletion classes (render + app table)

**Files:**
- Modify: `crates/cirrus-render/src/points.wgsl` (`palette` becomes runtime-sized `array<u32>`), `gpu.rs` (palette buffer grows to the table length, min 256), `engine.rs`, `types.rs`
- Modify: `crates/cirrus-app/src/classes.rs`, `scene_file.rs` (class DTO), `app.rs` (palette push)
- Test: `classes.rs` unit tests, `gpu.rs` unit test, `crates/cirrus-render/tests/gpu.rs` (ignored)

**Interfaces:**
- Produces:
  - `ViewerEngine::set_class_styles(&mut self, styles: &[ClassStyle])` (slice, length ≥ 256; replaces the fixed array)
  - `ClassEntry` gains `index: u32`; `code: Option<u8>` (None for deletion classes); deletion entries `index ≥ 256`
  - `ClassTable::add_deletion(&mut self, name: String) -> u32` (next free index ≥ 256, hidden, not exported), `remove(&mut self, index: u32)`, `styles(&self) -> Vec<ClassStyle>` (length = max index + 1, min 256)

- [ ] **Step 1: Write failing tests**
  - `deletion_classes_start_at_256`: two `add_deletion` → 256, 257; both hidden, not exported, `code == None`.
  - `styles_cover_deletion_indices`: after one deletion class, `styles().len() == 257`, entry 256 hidden.
  - Ignored GPU test `palette_grows_past_256_entries`: `set_class_styles` with 300 entries (index 2 hidden) on a classified octree → no panic, class-2 point discarded, class-6 point drawn. (Indices ≥ 256 on points are tested in Task 3, which adds the override path.)
  - Scene DTO: v2 file with `code` fields loads; new entries serialise `index` and optional `code`.
- [ ] **Step 2–4:** fail, implement, pass + gate.
- [ ] **Step 5: Commit** `feat: support deletion class indices` with the PROGRESS row.

### Task 3: Selection job and class overlay (core + render)

**Files:**
- Create: `crates/cirrus-core/src/edits/select.rs`
- Modify: `crates/cirrus-render/src/streaming.rs` (~:1115 after `read_node`), `engine.rs`, `gpu.rs` (`pack_node_range` reads the override), `budget.rs` (charge 4 B/point override)
- Modify: `crates/cirrus-core/src/reader/node_data.rs` (`class_override: Option<Vec<u32>>`)
- Test: `crates/cirrus-core/tests/edit_select.rs`, render unit tests, one ignored GPU test

**Interfaces:**
- Consumes: Task 1 types; Task 2 wide palette.
- Produces:
  - `pub fn plane_from_points(a: [f64;3], b: [f64;3], c: [f64;3], tolerance: f64) -> Result<PlaneGeometry, CoreError>` — error text `"The three points are in a line."` when |cross| < 1e-9 × max edge²
  - `pub fn select(octree: &Octree, spec: &LayerSpec, effective: &dyn Fn(&str, &NodeData) -> Vec<ClassIndex>, order: &[String], cancel: &CancelToken, progress: &dyn Fn(u64, u64), publish: &dyn Fn(&str, Vec<u32>)) -> Result<Members, CoreError>` — visits nodes listed in `order` first (the loaded nodes), then every other node via `traverse`; per point: skip if `effective` class not in `spec.visible`, skip if clipped, then lasso (project with `local_to_clip`, w > 0, pixel = (x/w+1, 1−y/w)·0.5·viewport, even-odd point-in-polygon) or plane (|n·(p−p0)| ≤ tolerance); rayon over nodes; `publish` called per finished node
  - `ViewerEngine::set_class_overlay(&mut self, cloud: CloudKey, overlay: Option<Arc<dyn Fn(&str, &NodeData) -> Option<Vec<u32>> + Send + Sync>>)` — applied on the read worker right after `read_node`, stored in `NodeData.class_override`
  - `ViewerEngine::reload_nodes(&mut self, cloud: CloudKey, names: &[String])` — drops decoded and resident copies so they re-read with the current overlay
  - `pack_node_range` prefers `class_override` over `classification`

- [ ] **Step 1: Write failing tests**
  - `lasso_selects_points_inside_the_polygon`: 3×3 grid octree, identity camera matrices, square lasso around the centre → exactly the centre point's `(node, index)`.
  - `lasso_skips_points_behind_the_camera` (w ≤ 0 excluded).
  - `selection_respects_clip_box`: clip keeping x < 0 → only left points.
  - `selection_skips_hidden_and_deleted_points`: effective class 300 (deleted) not in `visible` → excluded.
  - `plane_selects_the_slab`: points at z = 0, 0.004, 0.02 with tolerance 0.005 → first two.
  - `collinear_points_are_rejected` with the exact error text.
  - `moved_cloud_keeps_members`: members computed, then a different `local_to_clip` from a moved transform built for a new lasso selects the moved positions (geometry baked at creation).
  - `loaded_nodes_publish_first`: `order = ["r3"]` → first `publish` call is `r3`.
  - `cancel_stops_the_job`: cancel set after first publish → `Err` cancelled, fewer publishes than nodes.
  - Render unit: `pack_node_range_prefers_class_override` (override `[280, 2]` packs `[280, 2]`).
  - Ignored GPU: `class_overlay_and_reload_recolour_resident_nodes` — palette entry 280 green; overlay maps the node to 280; after `reload_nodes` the pixel turns green.
- [ ] **Step 2–4:** fail, implement, pass + gate (+ `-- --ignored` for render).
- [ ] **Step 5: Commit** `feat: add lasso and plane selection jobs with a class overlay` with the PROGRESS row.

### Task 4: Edit state, jobs, undo and scene format 3 (`cirrus-app`)

**Files:**
- Create: `crates/cirrus-app/src/edits.rs`
- Modify: `crates/cirrus-app/src/undo.rs` (`EditCommand::AddLayer { key, layer_id }`), `scene.rs` (`apply`, `key`, `changed` arms), `scene_file.rs` (version 3, `layers: Vec<LayerRefDto { id, cloud_id, file, enabled }>`, generic `write_atomic(path, bytes)` extracted from `save_atomic`), `app.rs` (keep `Arc<Octree>` per cloud from `OpenResult.octree`; poll the job queue next to `poll_open_jobs`)
- Test: `edits.rs` unit tests, `tests/scene_roundtrip.rs`

**Interfaces:**
- Consumes: Tasks 1–3.
- Produces:
  - `pub struct EditStack` per scene: `layers: Vec<Layer>` in order, `fn effective(&self, cloud, node, base) -> Vec<u32>` (via `merge_classes` over enabled layers of that cloud), `fn overlay(&self, cloud) -> Arc<…>` for the engine
  - `pub struct EditJobs` — FIFO, one running; `submit(spec, cloud) -> u64`, `poll() -> Vec<EditEvent>` with `EditEvent::{Progress { id, done, total }, Node { id, name }, Finished { id }, Failed { id, message }, Cancelled { id }}`, `cancel(id)`; `Node` events trigger `reload_nodes` for that node
  - On submit: the layer is added at once (incomplete) and pushed as `EditCommand::AddLayer`; undo disables it and reloads its touched loaded nodes; redo re-enables; a cancelled job removes the layer and its deletion class
  - Delete creates `ClassTable::add_deletion(format!("Deleted — {kind} #{n}"))` and targets it; Assign targets the chosen class index
  - Save writes every layer file into `<scene>.cirrus-edits/` (temp folder → edits folder on first save); incomplete layers saved with `complete = false` and resubmitted on open; layers whose cloud identity mismatches load disabled with status `"Layer {n} disabled: source changed."`
- [ ] **Step 1: Write failing tests**
  - `undo_disables_the_layer_and_redo_restores_it` (effective classes before/after).
  - `cancel_removes_layer_and_deletion_class`.
  - `jobs_run_one_at_a_time` (second job queued until first `Finished`).
  - Round trip: scene with one complete lasso layer and one incomplete plane layer saves as version 3, the edits folder holds 2 `.layer` files, reopen restores both and resubmits the incomplete one; a version 2 file opens with no layers; changed source identity → layer loaded disabled with the status text.
- [ ] **Step 2–4:** fail, implement, pass + gate.
- [ ] **Step 5: Commit** `feat: add edit layers with undo and scene format 3` with the PROGRESS row.

### Task 5: Lasso and Plane tools (`cirrus-app` UI)

**Files:**
- Modify: `crates/cirrus-app/src/app.rs` (`Tool::{Lasso, Plane}`, pick routing ~:654 and ~:1346, status text ~:1084), `app/panels.rs` (`TOOLS`, properties section), `viewport.rs` (lasso drag capture and overlay; suppress left-drag orbit while `Tool::Lasso`)
- Test: unit test for polygon capture helper; manual smoke.

**Interfaces:**
- Consumes: Task 4 `EditJobs`, `ClassTable`.
- [ ] **Step 1: Implement**
  - Lasso: left-drag draws a closed polyline (theme `ACCENT`), release builds `LassoGeometry` for each selected cloud (one layer per cloud) using the camera at release; polygons with < 3 vertices are ignored.
  - Plane: three clicks via the existing pick path (`MeasurementEndpoint` style), markers drawn; tolerance field in scene units (default 0.01, min 0.0001); slab preview as two parallel outlines through the clip-box or cloud bounds; Escape clears picks; collinear picks show `"The three points are in a line."`.
  - Properties panel for both tools: target class combo (all visible-capable entries plus `"Delete"`), **Apply** button (Plane) / apply on release (Lasso), job progress with Cancel.
  - Classes panel lists deletion classes under a **Deleted** subheading with visibility toggles.
  - Unit test `lasso_polygon_drops_duplicate_points` for the capture helper (consecutive equal pixels removed).
- [ ] **Step 2: Gate** — Expected: PASS.
- [ ] **Step 3: Manual smoke** (needs a working display): lasso a tree → Delete → it vanishes, "Deleted — Lasso #1" appears; toggle it visible → points return in its colour; Ctrl+Z → points back, Ctrl+Y → gone; plane on a wall with 0.02 tolerance → assign Building → wall turns Building colour in Classification mode; save, reopen → edits intact.
- [ ] **Step 4: Commit** `feat: add lasso and plane tools` with the PROGRESS row (`smoke pending` until the check passes).
