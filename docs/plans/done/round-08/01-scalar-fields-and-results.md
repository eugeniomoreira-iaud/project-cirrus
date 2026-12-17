# Plan 01 — Scalar fields and results

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** A cloud can carry any number of scalar fields (one `f32` per point,
stored in a `.field` file beside the scene), show one of them through the
existing Scalar colour mode with a `[low, high]` clamp, a field chooser, an
inline histogram and a viewport legend, list the analysis runs that made them
in the Results panel (Colour by this, Recompute, Remove with undo), flag them
"Not current" when a cloud moved, and export them as LAS extra bytes.

**Architecture:** The file format is a new core module, `cirrus_core::field`
(writer with a preallocated node table, per-node reader by seek). The app's
records live in a new pure module, `cirrus_app::analysis` (`Analysis` on
`Scene`, saved as one `#[serde(default)]` scene-file field), with the shown
field and clamp per cloud. `ColorMode::Scalar { limit }` becomes
`Scalar { low, high }`; registration passes `±limit`. A new app file,
`app/fields.rs`, installs a `ScalarOverlay` per shown field the way
`sync_residual_map` installs the residual one, keeps the loaded nodes' values
for the histogram, and draws the legend. Results gets a fourth row kind,
`ResultRow::Analysis(run id)`. Remove is a new `EditCommand::RemoveRun`; the
file stays on disk while the undo history holds the command. LAS export writes
one float extra-bytes attribute per current whole-cloud field and the
`LASF_Spec` record 4 VLR by hand.

No operation produces a field in this plan (C2C is plan 02). Tests write
fields through `FieldWriter` and a `test_support` helper.

**Tech Stack:** Rust, wgpu/WGSL, egui 0.33.3, egui_kittest, serde,
serde_json, las 0.11 (with `laz`).

**Spec:** [analyse.md](../../../specs/done/round-08/analyse.md) sections 3 (Scalar
colour mode, Results panel), 4, 5, 12, 13 (Display popover, Results rows,
Export dialog rows), 15 decisions 1–3, 20, 21, and 16 (field file, LAS
round trip, app items). Builds on round 06 plan 09 (Results panel, merged).

## Global Constraints

- No new dependency.
- Scene file stays version 4 (`SCENE_VERSION`). New field
  `analysis: Analysis`, `#[serde(default)]`; older files open with none.
- Field file: `<id>.field`; magic `CIRFLD01`; `u32` JSON header length; JSON
  `FieldHeader { name, unit }`; `u32` node count; per node `u16` name length,
  name, `u64` absolute byte offset, `u32` point count; then little-endian
  `f32` values per node in table order. Written to `<path>.tmp`, renamed on
  `finish`. `NaN` is "no value". Values default to `NaN` until written.
- Node order everywhere (field files, `field_nodes`, LAS export): depth-first
  pre-order from the root, children in `try_children` order, nodes with zero
  points skipped — the order `export_las` already visits.
- Ramp: `SCALAR_RAMP[0]` at `low`, `SCALAR_RAMP[4]` at `high`, linear between.
  Values below `low` or above `high`, `NaN`, infinities, and `low >= high`
  draw `SCALAR_NONE` (spec section 5).
- Histogram: 64 bins over the record's default clamp widened by half its span
  on each side (`[-0.1, 0.1]` → `[-0.2, 0.2]`); values from loaded nodes only;
  `NaN` and values outside the range are not counted.
- Copy, exactly: Display grid button `Scalar`; disabled hover `No scalar
  fields: run an Analyse command`; chooser label `Field`; clamp labels `Low`,
  `High`; legend lines: field name, the ramp, `−0.100 … +0.100 m` (three
  decimals, U+2212 for minus, `+` for positive, then the unit), `grey: no
  value or beyond the range`, `Not current: Scan 3 moved since` in
  `theme::WARNING` when stale, `LoD95 4.2 mm` when the record has a level of
  detection (`registration::mm`). The registration residual legend's grey line
  becomes `grey: no value or beyond the range` too.
- Results analysis row: `#n` then the run's `title`
  (`C2C · Scan 3 to Scan 1`), metric the run's `metric` (`RMS 3.1 mm`), or
  `Not current` in `theme::WARNING` when any of its fields is stale; hover
  adds a second line `Not current: Scan 3 moved since`. Context menu, in
  order: `Colour by this` (when the run has a field), `Recompute` (only when
  stale), `Remove` (`theme::ERROR`). Remove status: `Removed “C2C · Scan 3 to
  Scan 1”. Ctrl Z restores it.` Results empty text: `Registrations, sections,
  the georeference and analysis runs appear here.`
- Export dialog: checkbox `Include scalar fields`, default on, after `LAZ
  (compressed)`; disabled with hover `No current whole-cloud scalar fields`
  when the checked clouds have none. Extra-bytes descriptor: data type 9
  (float), options `0x01` (no-data set), no-data `f64::NAN` bytes at 40..48,
  name = field name truncated to 32 bytes on a char boundary, description =
  run title truncated likewise. Processing report section `## Scalar fields`
  lists written fields (`C2C to Scan 1 — Scan 3`) and skipped ones
  (`C2C to Scan 1 — Scan 3: not current` / `: preview only` /
  `: file missing`).
- Each task commit updates `docs/plans/done/round-08/PROGRESS.md`; task N's Commit
  cell is filled in task N+1's commit, task 8's in a final docs commit. Commit
  messages end with the trailer
  `Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>`.
- Gate: `cargo fmt --all --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace`.
- Windows and macOS: no platform-specific code.

## Review Focus

- A field whose file is missing or unreadable (temp folder cleared, scene
  moved without its edits folder), or whose node table no longer matches the
  cloud (reconverted cloud: a node absent, or a different point count).
  Expected: the cloud draws grey (`SCALAR_NONE`), never the raw intensity
  through the ramp, and nothing panics. Test in Task 4.
- The clamp typed or dragged inverted or equal (`Low` 0.2, `High` 0.1).
  Expected: `set_clamp` refuses it and keeps the last valid pair; the ramp
  never goes all-grey from a typo. Test in Task 3.
- Undo and redo of Remove across a save: Remove, Save, Ctrl Z → the record and
  its file are back and the field draws; Save after the command left the
  history (128 newer commands, or redo cleared) deletes the file. Test in
  Task 6.
- A cloud moved after its field was computed, then moved back exactly (undo).
  Expected: "Not current" appears, then disappears. Reference cloud closed:
  the field is not reported stale for it. Test in Task 3.
- Merged LAS export of two clouds where only one has a field of that name,
  with class filtering on. Expected: the other cloud's points carry `NaN`
  bits; filtered-out points drop their values too, so values stay aligned
  with points; round trip bit-exact, LAS and LAZ. Test in Task 7.

---

### Task 1: Field file format

**Files:**
- Create: `crates/cirrus-core/src/field.rs` (`pub mod field;` in `lib.rs`)
- Test: `crates/cirrus-core/tests/export_las.rs` (`field_nodes` order)

**Interfaces:**
- Produces:
  ```rust
  // cirrus_core::field
  #[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
  pub struct FieldHeader { pub name: String, pub unit: String }
  pub struct FieldWriter { /* file, temp path, final path, node table */ }
  impl FieldWriter {
      /// Writes header and table to `<path>.tmp` and fills every value with NaN.
      pub fn create(path: &Path, header: &FieldHeader, nodes: &[(String, u32)]) -> Result<FieldWriter>;
      /// Writes `values` at points `start..start + values.len()` of `node`;
      /// `Error::Invalid` for an unknown node or a range past its count.
      pub fn write(&mut self, node: &str, start: u32, values: &[f32]) -> Result<()>;
      /// Flushes, syncs and renames over `path`.
      pub fn finish(self) -> Result<()>;
  }
  // Drop without finish removes `<path>.tmp`.
  #[derive(Debug)]
  pub struct FieldFile { /* path, header, name -> (offset, count) */ }
  impl FieldFile {
      pub fn open(path: &Path) -> Result<FieldFile>;
      pub fn header(&self) -> &FieldHeader;
      /// One open + seek + read; `None` for a node the table lacks.
      pub fn values(&self, node: &str) -> Result<Option<Vec<f32>>>;
  }
  /// (name, point count) of every node with points, in export order.
  pub fn field_nodes(octree: &Octree) -> Result<Vec<(String, u32)>>;
  ```
- NaN fill: write in chunks of at most 1 MiB, so memory stays flat.

- [ ] **Step 1: Write the failing tests** (in-module `#[cfg(test)]`, tempfile)
  - `round_trip_keeps_nan_and_empty_nodes`: nodes `[("r", 3), ("r0", 0),
    ("r1", 2)]`; write `r` = `[1.5, NaN, -0.0]` in two calls (`start` 0 with
    2 values, `start` 2 with 1), leave `r1` unwritten; `finish`; `open` →
    header equal; `values("r")` bits equal `[1.5, NaN, -0.0]` by `to_bits`;
    `values("r0") == Some(vec![])`; `values("r1")` both NaN;
    `values("x") == None`; no `.tmp` left.
  - `write_rejects_unknown_node_and_overflow`: `write("x", 0, &[1.0])` and
    `write("r", 2, &[1.0, 2.0])` (count 3) are `Err(Error::Invalid(_))`.
  - `dropped_writer_leaves_nothing`: `create` then drop → neither `path` nor
    `<path>.tmp` exists.
  - `open_rejects_a_bad_magic`: a file `b"NOTAFILE"` → `Err`.
  - tests/export_las.rs `field_nodes_follow_export_order`: `multi_node(1)` →
    names equal `nodes_in_order` (that file's pre-order helper) mapped to
    `node_name`, zero-count nodes skipped; counts equal `node(id).num_points`;
    sum equals `metadata().points`.
- [ ] **Step 2: Run** `cargo test -p cirrus-core field` — expected FAIL (no module).
- [ ] **Step 3: Implement** per Interfaces and the Global Constraints format.
- [ ] **Step 4: Run** the gate — expected PASS.
- [ ] **Step 5: Commit** `feat: add the scalar field file format` (PROGRESS row 1).

### Task 2: Scalar clamp `[low, high]` in the renderer

**Files:**
- Modify: `crates/cirrus-render/src/types.rs` (`ColorMode::Scalar { low: f32, high: f32 }`, doc as Global Constraints)
- Modify: `crates/cirrus-render/src/gpu.rs` (`mode_of` returns `(mode, colour, [low, high])`; `intensity_range[2..4]` = low, high; `blend_flags[2]`, `[3]` = previous low, high bits; tests)
- Modify: `crates/cirrus-render/src/points.wgsl` (`scalar_ramp(value, low, high)`; `point_color` takes `scalar_low, scalar_high`; previous colour reads `blend_flags.z`, `.w`)
- Modify: `crates/cirrus-render/tests/gpu.rs` (ignored ramp test), `crates/cirrus-render/tests/streaming.rs` if it names `limit`
- Modify: `crates/cirrus-app/src/register_tool.rs` (`Scalar { low: -limit, high: limit }` at ~897 and the test ~1828), `crates/cirrus-app/src/app/register_panel.rs` (legend grey line copy)

**Interfaces:**
- Produces: `ColorMode::Scalar { low: f32, high: f32 }`. Every later task uses it.
- Shader: `s = (value - low) / (high - low) * 4.0`, segments mixed one by one
  as today; return `SCALAR_NONE` when the value is not finite, `high <= low`,
  `value < low` or `value > high`.

- [ ] **Step 1: Write the failing tests**
  - gpu.rs `scalar_mode_sets_flag_five_and_clamp` (replaces
    `scalar_mode_sets_flag_five_and_limit`): `Scalar { low: -0.01, high: 0.03 }`
    → `flags[0] == 5`, `intensity_range[2] == -0.01`, `intensity_range[3] == 0.03`.
  - gpu.rs `scalar_blend_carries_the_previous_clamp`: view with
    `color_from = Some((Scalar { low: -1.0, high: 2.0 }, 0.5))` →
    `blend_flags[2] == (-1.0f32).to_bits()`, `blend_flags[3] == 2.0f32.to_bits()`.
  - tests/gpu.rs (ignored, extend the existing ramp test): clamp
    `[-0.01, 0.03]`; values `0.03` → `SCALAR_RAMP[4]`, `-0.01` → `[0]`,
    `0.01` → `[2]`, `0.05` → `SCALAR_NONE`, `-0.02` → `SCALAR_NONE`,
    `NaN` → `SCALAR_NONE`.
  - register_tool.rs: the existing assertion becomes
    `Scalar { low: -(limit as f32), high: limit as f32 }`.
- [ ] **Step 2: Run** `cargo test -p cirrus-render -- scalar` — expected FAIL (compile).
- [ ] **Step 3: Implement** per Interfaces; fix every `Scalar { .. }` /
  `Scalar { limit }` site the compiler names (commands.rs label stays
  `Residual`, scene.rs `color_supported` stays false, scene_file.rs maps it
  to `ColorDto::Rgb` as today).
- [ ] **Step 4: Run** the gate — expected PASS. Owner (GPU):
  `cargo test -p cirrus-render -- --ignored scalar`.
- [ ] **Step 5: Commit** `feat: clamp the scalar ramp to a low and high value` (PROGRESS row 2, row 1 Commit cell).

### Task 3: Analysis records, scene file and "Not current"

**Files:**
- Create: `crates/cirrus-app/src/analysis.rs` (`pub mod analysis;` in `lib.rs`)
- Modify: `crates/cirrus-app/src/scene.rs` (`pub analysis: Analysis` on
  `Scene`; methods below; `set_color_mode` to a non-Scalar mode removes the
  cloud's `shown` entry; `two_cloud_scene` literal)
- Modify: `crates/cirrus-app/src/scene_file.rs` (`#[serde(default)] pub
  analysis: Analysis` on `SceneFileV1`; `snapshot` copies it, dropping fields
  whose cloud is neither open nor unresolved and their `shown` entries;
  `scene_from_file` copies it; `relocate` maps each `FieldRecord::path`;
  `validate`: unique run and field ids, each field's `run` exists —
  `analysis.fields[{i}].run: no run with ID {n}`; `restore_cloud` sets
  `view.color = Scalar { low, high }` from `scene.analysis.shown[saved.id]`
  when that field exists)
- Modify: `crates/cirrus-app/src/registration.rs` (`same_transform` becomes `pub(crate)`)
- Modify: Scene literals in `app.rs` ~519, `view_cube.rs` ~372, `scene_file.rs` ~1025 (`analysis: Default::default()`)
- Modify: `crates/cirrus-app/src/test_support.rs` (helpers below)

**Interfaces:**
- Produces:
  ```rust
  // cirrus_app::analysis
  #[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
  pub enum Coverage { VisiblePart, Selection, WholeCloud }
  impl Coverage { pub fn label(self) -> &'static str } // "Visible part", "Selection", "Whole cloud"
  #[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
  pub struct FieldCloud { pub id: u64, pub name: String, pub transform: TransformDto }
  #[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
  pub struct FieldRecord {
      pub id: u64,
      pub name: String,          // "C2C to Scan 1"
      pub unit: String,          // "m"
      pub run: u64,              // AnalysisRun id, not a row number
      pub coverage: Coverage,
      pub cloud: FieldCloud,
      pub reference: Option<FieldCloud>,
      pub clamp: [f32; 2],       // default [low, high]
      pub lod: Option<f64>,      // metres
      pub path: String,          // absolute while open, scene-relative on disk
      pub created: i64,          // Unix seconds, UTC
  }
  #[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
  pub struct AnalysisRun {
      pub id: u64,
      pub created: i64,
      pub kind: String,                // "C2C"; Recompute dispatches on it
      pub title: String,               // "C2C · Scan 3 to Scan 1"
      pub metric: String,              // "RMS 3.1 mm"
      pub params: serde_json::Value,   // as run, for Recompute
  }
  #[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
  pub struct Shown { pub field: u64, pub low: f32, pub high: f32 }
  #[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
  pub struct Analysis {
      #[serde(default)] pub runs: Vec<AnalysisRun>,
      #[serde(default)] pub fields: Vec<FieldRecord>,
      /// Per persistent cloud id.
      #[serde(default)] pub shown: BTreeMap<u64, Shown>,
  }
  /// Name of the first open cloud (compared, then reference) whose transform
  /// differs from the record's (`same_transform`); None when current or not open.
  pub fn moved_cloud(scene: &Scene, field: &FieldRecord) -> Option<String>;
  /// `Not current: Scan 3 moved since`.
  pub fn stale_text(scene: &Scene, field: &FieldRecord) -> Option<String>;
  /// `−0.100 … +0.100 m`.
  pub fn clamp_text(low: f32, high: f32, unit: &str) -> String;
  pub const HISTOGRAM_BINS: usize = 64;
  pub fn histogram_range(clamp: [f32; 2]) -> [f32; 2];
  /// HISTOGRAM_BINS counts over `range`; NaN and outside values skipped.
  pub fn histogram(values: impl Iterator<Item = f32>, range: [f32; 2]) -> Vec<u32>;

  // scene.rs
  impl Scene {
      /// Numbers the run and its fields above every current id, sets each
      /// field's `run`, appends them; marks dirty. Returns the run id. (Plan 02's entry point.)
      pub fn add_run(&mut self, run: AnalysisRun, fields: Vec<FieldRecord>) -> u64;
      /// Fields of persistent cloud `cloud`, newest `created` first.
      pub fn cloud_fields(&self, cloud: u64) -> Vec<&FieldRecord>;
      /// Shows the field on its cloud at its default clamp: `shown` entry and
      /// `view.color = Scalar`. Err `Open <name> first` when the cloud is not open.
      pub fn show_field(&mut self, field: u64) -> Result<(), String>;
      /// Ignored unless `low < high` and both finite; updates `shown` and the view.
      pub fn set_clamp(&mut self, cloud: u64, low: f32, high: f32);
  }

  // test_support.rs
  /// A record of `cloud` (its current transform) with clamp [-0.1, 0.1], unit
  /// "m", coverage WholeCloud, path `dir/<id>.field` (not written).
  pub fn field_record(dir: &Path, id: u64, cloud: &CloudState, created: i64) -> FieldRecord;
  /// Writes `record.path` for `octree` with value `value(node_index, point_index)`.
  pub fn write_field(record: &FieldRecord, octree: &Octree, value: impl Fn(usize, usize) -> f32);
  pub fn analysis_run(id: u64, created: i64) -> AnalysisRun; // kind "Test", title "Test · Cloud 1", metric "RMS 1.0 mm"
  ```

- [ ] **Step 1: Write the failing tests**
  - analysis.rs `not_current_follows_the_transform` (Review Focus):
    two_cloud_scene, a field of cloud 1 with cloud 2 as reference →
    `stale_text` None; translate cloud 2 by 0.1 m (`commit_preview` path or
    direct `view.transform`) → `Some("Not current: <cloud 2 name> moved since")`;
    restore the exact transform → None; remove cloud 2 from `scene.clouds` →
    None.
  - analysis.rs `clamp_text_and_histogram`: `clamp_text(-0.1, 0.1, "m") ==
    "−0.100 … +0.100 m"`; `histogram_range([-0.1, 0.1]) == [-0.2, 0.2]`;
    `histogram([-0.2, 0.0, 0.199, NaN, 0.3].into_iter(), [-0.2, 0.2])` sums
    to 3, bin 0 is 1, bin 32 is 1, bin 63 is 1.
  - scene.rs `show_field_and_clamp` (Review Focus): `add_run` with two fields
    of cloud 1 (created 5 and 9) → ids numbered, `cloud_fields(1)` newest
    first; `show_field(newest)` → view colour `Scalar { low: -0.1, high: 0.1 }`;
    `set_clamp(1, 0.2, 0.1)` and `set_clamp(1, 0.0, 0.0)` change nothing;
    `set_clamp(1, -0.05, 0.02)` updates both `shown` and the view;
    `set_color_mode(Elevation)` removes the `shown` entry.
  - scene_file.rs `analysis_round_trips`: scene with one run, one field and a
    `shown` entry → `snapshot` → `save_to` in a tempdir → `open_from` →
    `analysis` equal (path absolute again); the saved JSON holds the field
    path relative; a file without `analysis` loads `Analysis::default()`; a
    field naming a missing run fails `validate` with
    `analysis.fields[0].run: no run with ID 7`.
- [ ] **Step 2: Run** `cargo test -p cirrus-app -- analysis show_field_and_clamp analysis_round_trips` — expected FAIL.
- [ ] **Step 3: Implement** per Interfaces.
- [ ] **Step 4: Run** the gate — expected PASS.
- [ ] **Step 5: Commit** `feat: record analysis runs and scalar fields in the scene` (PROGRESS row 3, row 2 Commit cell).

### Task 4: Field overlay from the store and the legend

**Files:**
- Create: `crates/cirrus-app/src/app/fields.rs` (`mod fields;` in `app.rs`)
- Modify: `crates/cirrus-app/src/app.rs` (field `fields_shown:
  HashMap<CloudKey, FieldView>`, empty at start and on scene reset; call
  `self.sync_fields()` right after `self.sync_residual_map()` ~2969; call
  `self.field_legend(ctx, viewport_frame.area)` beside `residual_legend` ~3234)
- Modify: `crates/cirrus-app/src/app/register_panel.rs` (extract the ramp
  bar drawing of `residual_legend` into `pub(super) fn ramp_bar(ui)`, reused
  by `field_legend`)

**Interfaces:**
- Consumes: `FieldFile` (Task 1), `Analysis`, `stale_text`, `clamp_text` (Task 3).
- Produces:
  ```rust
  // app/fields.rs
  pub(super) struct FieldView {
      pub field: u64,
      /// Values of nodes read under this overlay, by node name; pruned to the
      /// loaded set when the histogram is rebuilt.
      pub values: Arc<Mutex<HashMap<String, Arc<[f32]>>>>,
      pub histogram: Option<(Vec<String>, Vec<u32>)>, // loaded set it was built from, bins
  }
  /// Reads the node's values from `file` and keeps a copy in `values`. A
  /// missing file, unknown node or a count other than `data.positions.len()`
  /// gives all-NaN (grey), never None (raw intensity).
  pub(super) fn field_overlay(file: Option<Arc<FieldFile>>, values: Arc<Mutex<HashMap<String, Arc<[f32]>>>>) -> ScalarOverlay;
  impl CirrusApp {
      /// Installs, swaps or removes overlays so every open cloud with a
      /// `shown` entry draws its field; skips the cloud registration's
      /// residual map holds (`residual_shown`) and reinstalls once it is
      /// released. Each change: `set_scalar_overlay` then `reload_nodes(loaded)`.
      pub(super) fn sync_fields(&mut self);
      /// The selected cloud's legend at the viewport's bottom left (above the
      /// residual legend when both show): name, ramp, clamp, grey line,
      /// stale line, LoD line, as Global Constraints.
      pub(super) fn field_legend(&self, ctx: &egui::Context, viewport: egui::Rect);
  }
  ```
- `FieldFile::open` failure: overlay with `None` file and
  `edit_tool.message = Some("Scalar field file missing: <field name>")` once
  per install.

- [ ] **Step 1: Write the failing tests** (fields.rs)
  - `overlay_reads_nodes_and_greys_mismatches` (Review Focus):
    `lattice_cloud` + `write_field` with value = point index as f32 → the
    overlay on the root's `NodeData` returns those values and stores them in
    `values`; the same overlay with `None` file returns all NaN of the node's
    length; a `NodeData` with one position fewer returns all NaN; an unknown
    node name returns all NaN.
  - `sync_installs_and_removes` (kittest `app_harness`, no engine): with a
    `shown` entry on cloud 1, `sync_fields` puts cloud 1 in `fields_shown`;
    removing the entry empties it; with `residual_shown` on cloud 1 it stays
    out.
  - `legend_lists_field_and_staleness` (kittest): selected cloud showing a
    field with `lod: Some(0.0042)`, cloud moved → labels
    `C2C to Scan 1`, `−0.100 … +0.100 m`, `grey: no value or beyond the range`,
    `Not current: <name> moved since`, `LoD95 4.2 mm` are present.
- [ ] **Step 2: Run** `cargo test -p cirrus-app -- fields::` — expected FAIL.
- [ ] **Step 3: Implement** per Interfaces.
- [ ] **Step 4: Run** the gate — expected PASS.
- [ ] **Step 5: Commit** `feat: draw scalar fields from their files with a legend` (PROGRESS row 4, row 3 Commit cell).

### Task 5: Display popover — Scalar entry, chooser, clamp, histogram

**Files:**
- Modify: `crates/cirrus-app/src/app/panels.rs` (`display_controls` gains
  `scalar: Option<&mut ScalarControls>`; grid row 2 is Elevation, Uniform,
  `Scalar`; the popover caller builds `ScalarControls` from the selected
  cloud, then applies `show_field` / `set_clamp`)
- Modify: `crates/cirrus-app/src/app/fields.rs` (`ScalarControls`,
  `scalar_controls(ui, &mut ScalarControls)`, histogram rebuild)

**Interfaces:**
- Produces:
  ```rust
  pub(super) struct ScalarControls {
      pub fields: Vec<(u64, String)>,   // newest first
      pub shown: Option<u64>,           // edited by the chooser
      pub clamp: [f32; 2],              // edited by Low/High and the handles
      pub range: [f32; 2],              // histogram_range of the shown field
      pub bins: Option<Vec<u32>>,
  }
  impl CirrusApp {
      /// Rebuilds the selected cloud's histogram when its loaded node set
      /// changed, at most every 250 ms, from `FieldView::values`, pruning
      /// entries not loaded.
      pub(super) fn field_histogram(&mut self, cloud: CloudKey) -> Option<Vec<u32>>;
  }
  ```
- `Scalar` button: enabled when the cloud has fields, else disabled with the
  hover copy; clicking it with no field shown shows the newest. While Scalar
  is on: `Field` `ComboBox` of names, `Low` and `High`
  `DragValue`s (monospace, 3 decimals, speed `(high - low) / 200`), then the
  histogram: 64 `INK_3` bars in a `POPOVER_WIDTH − 24` × 48 rect over
  `range`, two `ACCENT` handle lines at `low` and `high`, each draggable
  horizontally (`Sense::drag`), dragging writes the clamp every frame.
  `ponytail:` comment on the rebuild: rescans loaded values; per-node bins if
  it shows in frame time.

- [ ] **Step 1: Write the failing tests**
  - panels.rs (kittest `Harness::new_ui` around `display_controls`)
    `scalar_entry_greys_without_fields`: `scalar: Some(controls with no fields)`
    → `Scalar` is disabled; hover text
    `No scalar fields: run an Analyse command`.
  - panels.rs `scalar_entry_chooser_and_clamp`: two fields, none shown →
    click `Scalar` → `shown == Some(newest)` and the colour is
    `Scalar { .. }`; the `Field` combo lists both names; typing `0.05` into
    `High` sets `clamp[1] == 0.05`.
  - fields.rs `handle_drag_moves_the_clamp`: drag the high handle left by a
    quarter of the histogram width over range `[-0.2, 0.2]` → `clamp[1]`
    within 1e-3 of `0.0`.
- [ ] **Step 2: Run** `cargo test -p cirrus-app -- scalar_entry handle_drag` — expected FAIL.
- [ ] **Step 3: Implement** per Interfaces.
- [ ] **Step 4: Run** the gate — expected PASS.
- [ ] **Step 5: Commit** `feat: choose a scalar field and its clamp in the Display popover` (PROGRESS row 5, row 4 Commit cell).

### Task 6: Analysis rows in Results, Remove with undo

**Files:**
- Modify: `crates/cirrus-app/src/app/results_panel.rs` (`ResultRow::Analysis(u64)`;
  `result_rows` chains `analysis.runs` by `created`; `row_text`; context
  menu; empty text; tests)
- Modify: `crates/cirrus-app/src/app/charts_window.rs` (`ResultRow::Analysis(_) => return None`)
- Modify: `crates/cirrus-app/src/undo.rs` (`EditCommand::RemoveRun`; `touches`
  → false; `pub fn removed_fields(&self) -> Vec<String>` over undo and redo)
- Modify: `crates/cirrus-app/src/scene.rs` (`remove_run`; `apply` and
  `commit_preview_as` arms)
- Modify: `crates/cirrus-app/src/scene_file.rs` (`#[serde(skip)] pub
  kept_fields: Vec<String>` on `SceneFileV1`, filled by `snapshot` from
  `history.removed_fields()`; `save_to` deletes `*.field` files in the edits
  folder whose file name is in neither `analysis.fields` nor `kept_fields`)
- Modify: `crates/cirrus-app/src/app/fields.rs` (`recompute`)

**Interfaces:**
- Produces:
  ```rust
  // undo.rs
  EditCommand::RemoveRun { run: AnalysisRun, fields: Vec<FieldRecord>, shown: Vec<(u64, Shown)> }
  // scene.rs
  /// Removes the run, its fields and their `shown` entries as one undo step;
  /// undo puts all three back. False for an unknown id.
  pub fn remove_run(&mut self, id: u64) -> bool;
  // app/fields.rs
  /// Reruns the run with its params. Plan 01 knows no kind:
  /// Err("Recompute is not available for <kind> yet").
  pub(super) fn recompute(&mut self, run: u64) -> Result<(), String>;
  ```
- Row actions: `Colour by this` → `show_field(first field of the run)` and
  selects that cloud; disabled with hover `Cloud not open` when it is not
  open. `Recompute` is listed only when a field of the run is stale; its
  enabled state is `recompute`'s dry check (plan 01: always disabled with the
  Err text as hover). `Remove` → `remove_run`, status copy as Global
  Constraints, the row leaves `results_selected`.

- [ ] **Step 1: Write the failing tests**
  - results_panel.rs `analysis_rows_sort_and_read`: a registration at 10, a
    run at 15 (field stale) and a section at 20 → rows in that order; the run
    row reads `#2`, `Test · Cloud 1`, metric `Not current`.
  - results_panel.rs (kittest) `analysis_row_menu`: right-click the run row →
    `Colour by this`, `Recompute` (disabled, hover
    `Recompute is not available for Test yet`), `Remove`; `Colour by this`
    makes cloud 1 show the field; `Remove` empties `analysis` and the status
    reads `Removed “Test · Cloud 1”. Ctrl Z restores it.`; `scene.undo()`
    restores the run, field and `shown` entry; `redo` removes them again.
  - scene_file.rs `removed_field_file_lives_while_undo_holds_it` (Review
    Focus): saved scene with a written field file in its edits folder;
    `remove_run`, save → the file exists; undo, save → exists and the record
    is back; remove, then push 128 `Views` commands (the remove falls off),
    save → the file is gone; a stray `9.field` in the folder is gone too.
- [ ] **Step 2: Run** `cargo test -p cirrus-app -- analysis_row removed_field_file` — expected FAIL.
- [ ] **Step 3: Implement** per Interfaces; update the empty-text assertion
  in the existing Results tests.
- [ ] **Step 4: Run** the gate — expected PASS.
- [ ] **Step 5: Commit** `feat: list analysis runs in Results with Remove and undo` (PROGRESS row 6, row 5 Commit cell).

### Task 7: LAS extra bytes export

**Files:**
- Modify: `crates/cirrus-core/src/export.rs` (`ExportField`,
  `ExportOptions.fields`, `ExportCloud.fields`, `extra_bytes_vlr`, point
  format `extra_bytes = 4 × fields`, per-point bytes)
- Modify: `crates/cirrus-core/tests/export_las.rs` (existing literals take
  `fields: Vec::new()`; new test)
- Modify: `crates/cirrus-app/src/export.rs` (`ExportSource.fields`,
  `ExportRequest.skipped: Vec<String>`, `ExportFile.skipped`, report section)
- Modify: `crates/cirrus-app/src/app/export_dialog.rs` (`ExportDialog.fields:
  bool` default true, checkbox, building `options.fields` and per-cloud paths)

**Interfaces:**
- Produces:
  ```rust
  // cirrus_core::export
  #[derive(Clone, Debug, PartialEq)]
  pub struct ExportField { pub name: String, pub description: String }
  pub struct ExportOptions { /* … */ pub fields: Vec<ExportField> }
  pub struct ExportCloud { /* … */ /// One per `ExportOptions::fields`; None writes NaN.
      pub fields: Vec<Option<PathBuf>> }
  /// `LASF_Spec` record 4, one 192-byte float descriptor per field.
  pub fn extra_bytes_vlr(fields: &[ExportField]) -> las::Vlr;
  // cirrus_app::export
  pub struct ExportSource { /* … */ /// (field name, run title, path) of current whole-cloud fields.
      pub fields: Vec<(String, String, PathBuf)> }
  ```
- Field values per node come from `FieldFile::values(name)`; a missing node
  or wrong count writes NaN for that node. A field file that fails to open
  aborts nothing: the app checks `FieldFile::open` when building the request
  and lists the field as `file missing` instead.
- App: options.fields = unique names over the exported clouds' fields, in
  scene order; a cloud with two fields of one name exports the newest. Fields
  with `coverage == VisiblePart` are skipped `preview only`; stale ones
  `not current`.

- [ ] **Step 1: Write the failing tests**
  - tests/export_las.rs `scalar_fields_round_trip_bit_exact` (Review Focus):
    two `multi_node` clouds merged; field `d` written for cloud A only with
    value per point `i as f32 * 1e-3`, one node's first value NaN, one
    `-0.0`; class filter drops class 2 (some points of A carry it);
    `for laz in [false, true]` export → `parse_extra_bytes_vlr(header.vlrs())`
    is one descriptor `d`, data type 9; `vlr.data[3] & 1 == 1`; bytes 40..48
    are `f64::NAN` bits; each read point's `extra_bytes` as f32 bits equals
    the expected value of the written points in order (B's all NaN bits).
  - export.rs (core, unit) `descriptor_truncates_long_names`: a 40-byte ASCII
    name and a name of 31 ASCII bytes plus `é` → names 32 and 31 bytes.
  - app export.rs `report_lists_scalar_fields`: `report(..)` with an
    `ExportFile` whose options hold field `C2C to Scan 1` and skipped
    `["C2C to Scan 1 — Scan 2: not current"]` → contains `## Scalar fields`
    and both lines.
  - export_dialog.rs (kittest) `include_scalar_fields_checkbox`: without
    fields the checkbox is disabled with hover
    `No current whole-cloud scalar fields`; with one current whole-cloud
    field it is on by default.
- [ ] **Step 2: Run** `cargo test -p cirrus-core --test export_las scalar_fields` and `cargo test -p cirrus-app -- scalar_fields include_scalar` — expected FAIL.
- [ ] **Step 3: Implement** per Interfaces.
- [ ] **Step 4: Run** the gate — expected PASS.
- [ ] **Step 5: Commit** `feat: export scalar fields as LAS extra bytes` (PROGRESS row 7, row 6 Commit cell).

### Task 8: Design system, manual and snapshots

**Files:**
- Modify: `docs/design/design-system.md` (§6 Display popover: grid adds
  `Scalar`, the Scalar block — Field, Low/High, histogram with handles; the
  scalar legend at the viewport's bottom left; §16 dock: Results analysis
  rows and their menu; Export dialog `Include scalar fields`)
- Modify: `docs/design/divergences.md` (row D-135, "Scalar fields": the
  Display popover had no Scalar entry, so this round adds it; points beyond
  the clamp draw grey, which also changes registration's residual map;
  Show chart and Export report… for analysis rows arrive with plan 02's first
  operation; Recompute is listed but disabled until an operation registers;
  the field file's node table is written first with offsets computed from
  node counts; ruling `revise design (agent, owner to confirm)`)
- Modify: `docs/site/src/navigation.md` (Display: Scalar, chooser, clamp,
  histogram, legend, "Not current"), `docs/site/src/results.md` (analysis
  rows and menu), `docs/site/src/tools/export.md` (Include scalar fields,
  NaN no-data, what is skipped), `docs/site/src/files.md` (`.field` files in
  the edits folder, kept while undo can restore them)
- Modify: `docs/README.md` (round 08 plan 01 row), `docs/plans/done/round-08/PROGRESS.md`
- Test: in-crate ignored snapshot `display_scalar` in
  `crates/cirrus-app/src/app/panels.rs` (two fields, one shown, clamp
  `[-0.05, 0.1]`, histogram bins from a fixed vector); refresh
  `results_panel` (add a stale run) and `export_dialog`; PNGs in
  `crates/cirrus-app/tests/snapshots/`, copied to `docs/site/src/images/`

- [ ] **Step 1: Add** the `display_scalar` snapshot (ignored,
  `failed_pixel_count_threshold(300)` as `snapshot_results_panel`) and the
  run in `snapshot_results_panel`.
- [ ] **Step 2: Refresh** `UPDATE_SNAPSHOTS=1 cargo test -p cirrus-app -- --ignored display_scalar results_panel export_dialog`
  and inspect the PNGs (Scalar button in row 2, Field combo, Low/High,
  histogram with two handles; Results shows `Not current` in amber; Export
  dialog shows the checkbox under LAZ).
- [ ] **Step 3: Edit** the docs.
- [ ] **Step 4: Gate** — expected PASS; then `cargo test --workspace -- --ignored`
  (known failures only, as listed under round 06 plan 12; this machine has
  no hardware GPU).
- [ ] **Step 5: Commit** `docs: describe scalar fields` (PROGRESS row 8, row 7 Commit cell); then a final docs commit fills row 8.
- [ ] **Owner, real app:** with a field written by a test helper into a
  converted fixture's scene (`write_field` on a real octree, run record added
  via a scratch test that saves the scene), run
  `cargo run -p cirrus-app -- --open <octree> --screenshot .shots/scalar.png`
  after opening the saved scene and switching to Scalar; check the ramp, grey
  beyond the clamp, the legend, the histogram handles live, "Not current"
  after a nudge, Remove and Ctrl Z, and a LAS export read back in CloudCompare
  showing the extra-bytes field with NaN as no-data. This machine has no GPU,
  so these checks are owed to the owner.

## Rulings

See `PROGRESS.md`, "Plan 01 rulings".
