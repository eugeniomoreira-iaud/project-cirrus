# Plan 03 — Contours

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** File > Export contours… draws contour lines of the scene's ground
model in the viewport and writes them as a DXF R12 file of 3D polylines.

**Architecture:** A new core module, `cirrus_core::contour`, runs marching
squares on plan 01's `ground::Terrain` with linear interpolation along cell
edges and chains the segments into polylines. Round 06's hand-written DXF
writer (`section::dxf`) gains `write_polylines_dxf`, which shares its
comments, header and layer table and writes POLYLINE/VERTEX/SEQEND. The app
gets an Export contours dialog that reads the ground model's raster once,
recomputes contours when a field changes, draws them in the viewport through
a new last parameter of `viewport::show`, and writes the DXF. The dialog's
settings are kept on the ground model, so a saved scene reopens with its
contours shown.

**Tech Stack:** Rust, rayon, egui 0.33.3, egui_kittest, serde.

**Spec:** [classify.md](../../../specs/done/round-09/classify.md) sections 7, 9
(Contours row), 10 (D11), 11 and 13 item 3. Builds on plan 01 (merged on
this branch) and its rulings in [PROGRESS.md](PROGRESS.md).

## Global Constraints

- No new dependency. Scene file stays version 4; the new `GroundModel`
  field is `#[serde(default)]`.
- Frame: the terrain is in the cloud's file coordinates; every vertex sent
  to the viewport or the DXF is mapped by `GroundModel::file_to_world`.
  The DXF holds world coordinates, `{:.4}`.
- Levels: `z_k = k · interval` for every integer `k` with `range[0] <= z_k
  <= range[1]`; index contour when `k % index_every == 0` (`index_every >=
  1`). Defaults: interval 0.50 m, index every 5, range = the raster's min
  and max (`auto`).
- Marching squares per cell between nodes `(c, r)` and `(c+1, r+1)`: a
  corner is above when `z >= level`; crossing on an edge at `t = (level −
  a) / (b − a)`; saddle cases (corners alternate) connect by the cell's
  mean of the four corners (mean above → the above corners join). Each
  cell emits segments only for levels between its corner min and max, so
  the cost is cells plus segments, not cells times levels. Rayon over rows.
- Chaining: segment endpoints are keyed by the grid edge they lie on
  (horizontal or vertical edge index), so joins are exact; a polyline that
  returns to its start is closed and stored without repeating the first
  vertex.
- DXF (D11): comments `Cirrus <version>`, `Ground model: <cloud name>`,
  `units: metres`, and `CRS: EPSG:<code>` when the scene has one (inserted
  before `units: metres`, as the section export); layers
  `CIRRUS_CONTOURS` (colour 8) and `CIRRUS_CONTOURS_INDEX` (colour 7);
  each contour `0 POLYLINE`, `8 <layer>`, `66 1`, `70 8` (+1 when closed),
  `10 0.0`, `20 0.0`, `30 <elevation>`; each vertex `0 VERTEX`, `8
  <layer>`, `10 x`, `20 y`, `30 z`, `70 32`; then `0 SEQEND`, `8 <layer>`.
  Round 06's `write_dxf` output stays byte-identical (its golden test).
- Copy, exactly: File menu item `Export contours…` right after `Export
  processing report…`, disabled hover `Run Ground first`. Dialog title
  `Export contours`; rows `Interval` (m), `Index every` (`th`), `Range`
  with two fields and an `Auto` link; checkbox `Show in viewport`; footer
  note `12 contours · 4,210 vertices`, `Cancel`, primary `Export…`
  (disabled hover `Interval must be positive`). Message after export:
  `Contours saved: 12 contours.`
- Viewport: contours draw with `theme::GUIDE` at `theme::GUIDE_WIDTH`,
  index contours at `2.0 × GUIDE_WIDTH`, after measurements in the paint
  order. Drawn while the dialog is open, and after it closes while `Show in
  viewport` is ticked. More than 200,000 vertices → not drawn, and the
  dialog note reads `Too many vertices to draw; raise the interval`
  (ruling R7). The DXF is still written.
- Each task commit updates `docs/plans/done/round-09/PROGRESS.md`; task N's
  Commit cell is filled in task N+1's commit, the last in a final docs
  commit. Messages end with `Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>`.
- Gate: `cargo fmt --all --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace`.
- Round 08 plans 05 and 06 run on `main`: do not edit plane, M3C2 or
  flatness code; new enum variants, fields, match arms and parameters go
  last in shared files (`commands.rs`, `app.rs`, `viewport.rs`,
  `dxf.rs`, docs).

## Review Focus

- A cone: every contour is one closed polyline, levels concentric. Test in
  Task 1 (`cone_gives_closed_concentric_contours`).
- A level exactly at node heights (a flat plateau at 10.0 m with interval
  0.5): no zero-length segments, no duplicated polylines. Test in Task 1
  (`plateau_at_a_level_gives_one_outline`).
- A contour leaving the raster edge: open polyline, both ends on the
  border. Test in Task 1 (`tilted_plane_gives_open_lines`).
- A scene whose ground model raster file is missing: dialog shows the
  error, Export disabled, no panic. Test in Task 3
  (`missing_raster_disables_export`).
- An interval so small the raster gives millions of vertices: the
  viewport skips drawing, export still works. Test in Task 4
  (`too_many_vertices_are_not_drawn`).

---

### Task 1: Marching squares and chaining

**Files:**
- Create: `crates/cirrus-core/src/contour.rs` (`pub mod contour;` in `lib.rs`)

**Interfaces:**
- Consumes: `ground::Terrain { origin, cell, cols, rows, z }`.
- Produces:
  ```rust
  // cirrus_core::contour
  #[derive(Clone, Debug, PartialEq)]
  pub struct Contour { pub level: f64, pub index: bool, pub closed: bool, pub points: Vec<[f64; 3]> }
  /// Levels and index rule as Global Constraints; file coordinates.
  pub fn contours(terrain: &Terrain, interval: f64, index_every: u32, range: [f64; 2]) -> Vec<Contour>;
  /// Raster min and max, for the `auto` range.
  pub fn z_range(terrain: &Terrain) -> [f64; 2];
  ```

- [ ] **Step 1: Write the failing tests** (in-module)
  - `cone_gives_closed_concentric_contours`: 101 × 101 nodes, cell 0.5,
    `z = 20 − r` about the centre; interval 1, index 5, range [12.5, 19.5]
    → 7 contours, all closed, levels 13..=19, `index` true only for 15;
    each contour's vertices at distance `20 − level` from the centre
    within 0.05.
  - `every_vertex_is_on_the_raster_at_its_level`: same cone and a
    `sin x · cos y` raster → for every vertex, `|terrain.height(x, y) −
    level| < 0.001` and `z == level`.
  - `saddle_cells_follow_the_cell_mean`: 2 × 2 nodes z = [0, 1, 1, 0]
    (row-major) at level 0.5 with mean 0.5 (above) → two segments joining
    the above corners' sides as the rule says; at z = [0, 1, 1, 0.2] mean
    0.55, same; at [0, 0.9, 0.9, 0] mean 0.45 → the other pairing.
  - `plateau_at_a_level_gives_one_outline`: flat 10.0 square plateau on a
    9.0 base, interval 0.5 → level 10.0 gives one closed polyline with no
    repeated consecutive vertex; level 9.5 one closed polyline.
  - `tilted_plane_gives_open_lines`: `z = 0.1 x` → every contour open,
    straight, endpoints on y = min and y = max.
- [ ] **Step 2: Run** `cargo test -p cirrus-core contour::` — expected FAIL.
- [ ] **Step 3: Implement** per Interfaces and Global Constraints.
- [ ] **Step 4:** `#[ignore]` test `sixteen_million_cells_under_a_second`:
  4000 × 4000 cone, interval 0.5 → `contours` under 1 s in `--release`;
  record the time in the PROGRESS row note.
- [ ] **Step 5: Run** the gate — expected PASS.
- [ ] **Step 6: Commit** `feat: trace contours on the terrain raster` (PROGRESS row 1).

### Task 2: POLYLINE in the DXF writer

**Files:**
- Modify: `crates/cirrus-core/src/section/dxf.rs` (share the comment,
  header and layer-table writing between `write_dxf` and the new
  function; re-export from `section/mod.rs`)

**Interfaces:**
- Produces:
  ```rust
  // cirrus_core::section
  /// One polyline: layer index into `layers`, closed flag, 3D vertices.
  pub struct Polyline<'a> { pub layer: usize, pub closed: bool, pub points: &'a [[f64; 3]] }
  pub fn write_polylines_dxf(out: &mut dyn Write, comments: &[String],
                             layers: &[(&str, u8)], polylines: &[Polyline]) -> Result<()>;
  ```
  The LAYER table count (`70`) is `layers.len()`.

- [ ] **Step 1: Write the failing tests** (in-module, the existing pair
  reader)
  - `polylines_parse_back`: two polylines on two layers (one closed, 3
    vertices; one open, 2 vertices) → the reader finds 2 POLYLINE, 5
    VERTEX, 2 SEQEND; flags 9 and 8; vertex coordinates and `30`
    elevations equal the input to 1e-4; layer table count 2.
  - `dxf_matches_the_golden_text` unchanged and passing.
- [ ] **Step 2: Run** `cargo test -p cirrus-core dxf` — expected FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run** the gate — expected PASS.
- [ ] **Step 5: Commit** `feat: write 3D polylines to DXF`.

### Task 3: Export contours dialog

**Files:**
- Create: `crates/cirrus-app/src/app/contours_dialog.rs`
- Modify: `crates/cirrus-app/src/ground.rs` (`ContourSettings` field on
  `GroundModel`), `crates/cirrus-app/src/commands.rs` (`ExportContours`,
  last variant; File menu after `ExportReport`), `crates/cirrus-app/src/app.rs`
  (`command_state` arm `Run Ground first`, `run_command` arm, dialog
  state field, per-frame call, `DialogKind::ContoursDxf` picker arm, all
  appended last)

**Interfaces:**
- Consumes: Tasks 1–2; `GroundModel { file_to_world, cloud_name, path, .. }`;
  `Terrain::read`; `scene.crs`; `start_picker` with a `.dxf` filter as
  the section export.
- Produces:
  ```rust
  // cirrus_app::ground
  #[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
  pub struct ContourSettings { pub interval: f64, pub index_every: u32,
                               pub range: Option<[f64; 2]>, // None = auto
                               pub shown: bool }
  impl Default for ContourSettings { /* 0.5, 5, None, false */ }
  // GroundModel gains, last: #[serde(default)] pub contours: ContourSettings
  // A new ground run starts with the old model's settings.
  /// World-space contours of the model (vertices mapped by file_to_world).
  pub fn world_contours(model: &GroundModel, terrain: &Terrain) -> Vec<Contour>;
  pub fn write_contours(path: &Path, model: &GroundModel, contours: &[Contour], crs: Option<u32>) -> Result<(), String>;
  ```
  The dialog caches `(terrain, contours)` and recomputes contours only
  when a setting changes; the terrain is read when the dialog opens or the
  model's `path`/`created` changes.

- [ ] **Step 1: Write the failing tests**
  - `ground.rs`: `contour_settings_default_and_old_files_load`
    (a `GroundModel` JSON without `contours` → `Default`);
    `world_contours_apply_the_transform` (translation (100, 200, 10) →
    vertices shifted, `level` shifted by 10);
    `contours_dxf_has_layers_and_comments` (written file holds
    `CIRRUS_CONTOURS`, `CIRRUS_CONTOURS_INDEX`, `units: metres`,
    `CRS: EPSG:25829` before it, `Ground model: Scan 1`).
  - `contours_dialog.rs` (kittest): `dialog_shows_fields_and_counts`
    (labels `Interval`, `Index every`, `Show in viewport`, `Export…`, and
    a note matching `N contours · M vertices`);
    `missing_raster_disables_export` (model path to a missing file →
    error text shown, `Export…` disabled, no panic).
  - `commands.rs`/`app.rs`: `Command::ExportContours` disabled with
    `Run Ground first` without a model, enabled with one.
- [ ] **Step 2: Run** `cargo test -p cirrus-app contour` — expected FAIL.
- [ ] **Step 3: Implement.** Editing a setting updates
  `scene.ground.contours` and marks the scene dirty.
- [ ] **Step 4: Run** the gate — expected PASS.
- [ ] **Step 5: Commit** `feat: export contours as DXF`.

### Task 4: Contours in the viewport

**Files:**
- Modify: `crates/cirrus-app/src/viewport.rs` (new last parameter
  `contours: &[(Vec<DVec3>, bool, bool)]` — points, index, closed — and
  `paint_contours` after measurements), `crates/cirrus-app/src/app.rs`
  (build the slice from the dialog's cache when the dialog is open or
  `scene.ground.contours.shown`; the terrain and contours are loaded on
  scene open when `shown` is set)

- [ ] **Step 1: Write the failing tests**
  - `viewport.rs` or `app.rs`: `contours_are_drawn_when_shown` (a model
    with `shown` → the slice passed to the viewport is non-empty; cleared
    toggle and closed dialog → empty).
  - `too_many_vertices_are_not_drawn`: contours above 200,000 vertices →
    empty slice and the dialog note `Too many vertices to draw; raise the
    interval`.
- [ ] **Step 2: Run** `cargo test -p cirrus-app contours` — expected FAIL.
- [ ] **Step 3: Implement** with `scene::project_segment` per segment, as
  `paint_measurements` does.
- [ ] **Step 4: Run** the gate — expected PASS.
- [ ] **Step 5: Commit** `feat: draw contours in the viewport`.

### Task 5: Docs, snapshot and real-app check

**Files:**
- Modify: `docs/design/design-system.md` (File menu row, dialog row,
  viewport overlay row), `docs/design/divergences.md` (ruling R7 and the
  saved contour settings), `docs/site/src/tools/export.md` (Export
  contours section), `docs/site/src/tools/filters.md` (link from Ground)
- Create: `#[ignore]` snapshot `contours_dialog`; `#[ignore]` test
  `make_contour_scene` in `crates/cirrus-app` that writes
  `ground_scene(2_000_000, 5)` (from `cirrus-core/tests/common/synth.rs`
  logic, copied as a small local helper if the test module cannot reach
  it) as an octree plus a scene file with a ground model whose contours are
  `shown`, under `.shots/contours/`

- [ ] **Step 1:** Write the docs, append-only where a list exists.
- [ ] **Step 2:** `UPDATE_SNAPSHOTS=1 cargo test -p cirrus-app -- --ignored contours_dialog`;
  run `--ignored menu` and regenerate the File menu snapshot only if it fails.
- [ ] **Step 3: Real-app check:** `cargo test -p cirrus-app -- --ignored make_contour_scene`,
  then `cargo run -p cirrus-app -- --open-scene .shots/contours/scene.cirrus-scene --screenshot .shots/contours.png`.
  Record in the PROGRESS row note whether the window showed the cloud
  with contour lines, or the exit code if no frame reached the screen.
- [ ] **Step 4: Run** the gate — expected PASS.
- [ ] **Step 5: Commit** `docs: describe contour export`.
