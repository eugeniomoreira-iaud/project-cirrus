# Plan 05 — LAS export Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Export the full-resolution clouds to LAS 1.4 (PDRF 7 or 6, optionally LAZ), one file per cloud or merged, with effective class codes, the cloud transform applied, deleted points left out or withheld, and a Markdown processing report next to each file.

**Architecture:** `cirrus-core` gains an `export` module: `export_las` streams the octree node by node (one node in memory), merges the given layers with the existing `merge_classes`, and writes through the `las` crate. `cirrus-app` gains an `export` module: a background job that waits for committed edit jobs, snapshots the active layers, calls `export_las` per file and writes the report from the layer specs and the `filter_info` records. The dialog, the File menu items and `Ctrl E` drive the job; progress and cancel reuse the activity popover.

**Tech stack:** Rust; `las` 0.11 with `laz` (already in `cirrus-core`); egui 0.33. No new dependencies.

**Spec:** [editing-classes-design.md](../../../specs/done/round-03/editing-classes-design.md) §5.1–5.2 (class codes, deletion classes, withheld, export toggles), §7.4–7.5 (merge rule, "Export waits for queued jobs"), §9, §11, as amended by [editing-ux-design.md](../../../specs/done/round-03/editing-ux-design.md) §6.3 (Deleted group export off by default, §7 report lists layers in order). UI: [design-system.md](../../../design/design-system.md) §7 File menu, §10 Export LAS / LAZ dialog, §13 `Ctrl E`.

## Decisions for the owner

Calls made while writing; each is the simplest reading of the spec.

- **Scale and offset (spec §12 leaves the rule to the builder).** Scale per axis = the smallest `metadata.scale` among the file's clouds (the octree quantum: 0.1 mm under a 100 m cube, else 1 mm; the octree holds no finer data). Offset = the world position of the first cloud's local origin (`metadata.offset` after its transform). One untransformed cloud therefore keeps its stored integers exactly; anything else rounds to the nearest step (error ≤ scale/2 per axis). A coordinate that does not fit `i32` fails the export with the `las` error.
- **Scope.** The clip box and class visibility do not limit the export; only the class export toggles and the cloud checkboxes do. Pending selections, undone, restored and source-changed layers are not applied and not reported.
- **Files.** Names: `<cloud name>.las|.laz` per cloud (duplicates become `<name> (2)`), `<scene name>.las|.laz` merged; report `<file stem>.report.md`. The export refuses to start when any target file exists: nothing is ever overwritten, so a source file can never be replaced. Cancel or failure deletes every file the job wrote (all or nothing). Files are written as `<file>.part` and renamed when complete.
- **Code 12 (Overlap).** LAS 1.4 PDRF 6–10 marks overlap with a flag; the `las` crate refuses code 12. A point of a class with code 12 is written as code 1 with the overlap flag set.
- **Point fields.** Return number 1 of 1, GPS time 0, point source ID 0; RGB 0 for a cloud without RGB in PDRF 7; intensity 0 without intensity. Points are written in node order (depth-first, child-index order), each node's points in index order.
- **Waiting.** The export waits only for jobs of committed (active) layers of the exported clouds; it never waits for the pending selection.
- **Report.** One per LAS file, listing that file's clouds. No date line (the file time carries it). **Export processing report…** writes the same report for every open cloud without the Export section.
- **Dialog.** Clouds sit in a collapsing header "Clouds · N of M" (the design's "N visible · change"), defaulting to the visible clouds. The footer size estimate is shown for LAS only (LAZ size depends on the data): divergence row D-104.

## Global Constraints

- Output: LAS 1.4, point format 7 when RGB is on, else 6; LAZ when the LAZ box is checked. `las` 0.11 writes both.
- Full resolution: every point of every node of each exported cloud is visited; whether it is written depends only on its effective class's export toggle.
- Effective class: `merge_classes` over the cloud's active layers in stack order (spec §7.4). Class index < 256 is the LAS code. Index ≥ 256 is a deletion class: such a point is written only when that class's export toggle is on, with the withheld flag and the code from `merge_classes` over the non-deletion layers only (spec §5.2).
- Transform: world = `local_to_world` · local, where local = stored integer · `metadata.scale` (relative to `metadata.offset`), and `local_to_world` = `translate(offset + pivot + translation) · rotate(rotation) · translate(−pivot)` (the same frame as `Transform::local_to_world`).
- Memory: one node's records, its classes and the `las` writer's buffer at a time; layers are the in-memory members already held by the edit stack.
- Export waits for queued jobs of committed layers; cancelling the export stops within one node.
- Copy (exact): menu `Export LAS/LAZ…` (`Ctrl E`), `Export processing report…`; dialog title `Export LAS/LAZ`; header `Clouds · {n} of {m}`; radios `One per cloud`, `Merged`, `LAS 1.4 PDRF 7 (RGB)`, `LAS 1.4 PDRF 6`; checkbox `LAZ (compressed)`; caption `Classes to include`; note `Deleted points are left out unless checked; checked ones carry the withheld flag.`; checkbox `Processing report`; folder row `Folder`, button `Choose…`, empty `No folder chosen`; primary `Export {n} file` / `Export {n} files`; disabled reasons `Choose a folder`, `Pick at least one cloud`, `Check at least one class`, `{file} already exists there. Choose another folder.`; status `Export waiting for edits`, `Exporting — {p}%`, `Exported {points} points to {n} file.` / `… {n} files.`, `Export cancelled.`; error toast `Export failed: {reason}`; command reasons `Open a cloud first`, `An export is running`.
- Gate per AGENTS.md: `cargo fmt --all --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace`. Fixture tests may be `#[ignore]` only if slower than 2 s; snapshot tests stay `#[ignore]`.

## Review Focus

- A target file that already exists (including a source LAS in the chosen folder with the cloud's name) must never be overwritten — test `conflict_names_an_existing_file` (Task 4) and `existing_file_blocks_export` (Task 5).
- Two clouds with the same name exported one per cloud must land in two files — test `file_paths_number_duplicates` (Task 4).
- A user class with code 12 must export instead of failing — test `code_12_becomes_overlap` (Task 2).
- Exporting while a committed lasso or filter is still filling must wait and export its full result, and a pending selection must not leak into the file — tests `export_waits_for_incomplete_layers` and `pending_selection_is_not_exported` (Task 4).
- Cancel or failure must leave no partial or half-set files — tests `cancel_removes_the_partial_file` (Task 1) and `cancel_removes_written_files` (Task 4).

---

### Task 1: Quantized positions and the LAS writer (`cirrus-core`)

**Files:**
- Modify: `crates/cirrus-core/src/reader/octree.rs` (`read_positions`), `crates/cirrus-core/src/lib.rs` (`pub mod export;`)
- Create: `crates/cirrus-core/src/export.rs`
- Test: `crates/cirrus-core/tests/export_las.rs` (new; `mod common;` and the `fixture(points, spacing)` converter helper copied from `tests/edit_filters.rs`)

**Interfaces:**
- Produces:
  - `Octree::read_positions(&self, id: NodeId) -> crate::Result<Vec<[i32; 3]>>` — the stored integers of the node's records (`layout.position_of` over the node's byte range, as `read_node` slices it).
  - `#[derive(Clone, Debug)] pub struct ExportCloud { pub octree: Arc<Octree>, pub layers: Vec<Layer>, pub local_to_world: [[f64; 4]; 4] }` — `layers` are the cloud's active layers in stack order; `local_to_world` is column-major (glam `DMat4::to_cols_array_2d`, as `LassoGeometry::local_to_clip`).
  - `#[derive(Clone, Debug, PartialEq)] pub struct ExportOptions { pub classes: Vec<ClassIndex>, pub rgb: bool, pub laz: bool }` — `classes` = class indices whose export toggle is on.
  - `#[derive(Clone, Debug, PartialEq)] pub struct ExportSummary { pub points: u64, pub scale: [f64; 3], pub offset: [f64; 3] }`
  - `pub fn export_las(clouds: &[ExportCloud], path: &Path, options: &ExportOptions, cancel: &CancelToken, progress: &dyn Fn(u64, u64)) -> Result<ExportSummary>` — writes every cloud into one file. `progress(done, total)` after each node, counting visited points; `total` = Σ `metadata.points`. Cancel is checked before each node → `Error::Cancelled`. `las` errors map to `Error::Invalid(format!("LAS write failed: {e}"))`.
- Writing: header `las::Builder::from((1, 4))`, `point_format = Format::new(7 or 6)`, `point_format.is_compressed = options.laz`, transforms from the Decisions rule, `generating_software = format!("Cirrus {}", env!("CARGO_PKG_VERSION"))`. Write to `<path>.part` through `las::Writer::new(BufWriter::new(File::create(..)?), header)` — not `Writer::from_path`, which picks compression from the extension and would write `.part` uncompressed. `close()` the writer, then rename to `path`; on any error or cancel, remove the `.part` file.
- Order: depth-first pre-order from `octree.root()` via `try_children`, nodes with `num_points == 0` skipped; per node, effective classes = `merge_classes(base, name, &layers)` where `base` = `read_node(id).classification` or zeros; a point is written when its class index is in `options.classes` (this task writes class index < 256 as its code; Task 2 handles ≥ 256 and code 12).
- [ ] **Step 1: Write failing tests** (all classes = `(0..=255).collect()`, identity = `translate(metadata.offset)`):
  - `read_positions_match_read_node` — for every node, `quantizer.dequantize_local(q) == read_node(id).positions[i]`.
  - `untransformed_cloud_keeps_stored_integers` — fixture of 2 000 points in a 10 m cube; read back with `las::Reader::from_path(..).read_all()`: header version `(1, 4)`, format number 7, scale `== metadata.scale`, offset `== metadata.offset`, point count `== metadata.points`; `x_raw/y_raw/z_raw` equal `read_positions` in node order; colour and intensity equal `read_node`; every point `return_number == 1 && number_of_returns == 1`; `summary.points == metadata.points`.
  - `transform_is_applied` — `local_to_world` = `translate(offset + (100, 200, 5)) · rotate_z(90°)`; each read point lies within `scale / 2 + 1e-9` per axis of `M · (q · scale)`, in node order.
  - `merged_clouds_use_the_finest_scale` — a 10 m-cube cloud (scale 0.0001) then a 200 m-cube cloud (scale 0.001): one file, count = sum, header scale 0.0001, offset = first cloud's offset.
  - `pdrf6_and_laz_round_trip` — `rgb: false, laz: true`, path `out.laz`: format number 6, `is_compressed`, no colour, count = `metadata.points`.
  - `layers_set_classes_and_unexported_classes_are_dropped` — a layer with target 6 over every index of node `r`: `classes: vec![6]` writes exactly `r`'s points, all code 6; `classes: vec![0]` writes the rest, all code 0.
  - `cancel_removes_the_partial_file` — cancel token set before the call: `Err(Error::Cancelled)`, neither `path` nor `<path>.part` exists.
  - `progress_reaches_the_total` — the last call is `(total, total)` with `total == metadata.points`.
- [ ] **Step 2: Run** `cargo test -p cirrus-core --test export_las` — Expected: compile FAIL (`export` missing).
- [ ] **Step 3: Implement** per Interfaces.
- [ ] **Step 4: Run** gate — Expected: PASS.
- [ ] **Step 5: Commit** `feat: write the full-resolution cloud to LAS` with the PROGRESS row.

### Task 2: Deleted points and code 12 (`cirrus-core`)

**Files:**
- Modify: `crates/cirrus-core/src/export.rs`
- Test: `crates/cirrus-core/tests/export_las.rs`

**Interfaces:**
- Consumes: Task 1 `export_las`.
- Rule: a written point whose effective index is ≥ 256 gets `is_withheld = true` and the code from `merge_classes` over the cloud's layers with `spec.target < 256` (computed only for nodes holding such a point). A written code 12 becomes `Classification::Unclassified` with `is_overlap = true`.
- [ ] **Step 1: Write failing tests:**
  - `deleted_points_are_withheld_with_their_kept_code` — on node `r` (written first): layer 1 target 6 over indices 0..10, layer 2 target 256 over indices 5..15. `classes [0, 6, 256]`: indices 5..15 withheld, 5..10 code 6, 10..15 code 0; no other point withheld. `classes [0, 6]`: indices 5..15 absent, count = `metadata.points − 10`.
  - `code_12_becomes_overlap` — a layer target 12 over `r`; read back: those points `Classification::Unclassified` and `is_overlap`.
  - `nothing_exported_writes_an_empty_file` — `classes: vec![]`: the file opens with 0 points.
- [ ] **Step 2: Run** `cargo test -p cirrus-core --test export_las` — Expected: FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run** gate — Expected: PASS.
- [ ] **Step 5: Commit** `feat: export deleted points as withheld` with the PROGRESS row.

### Task 3: Processing report (`cirrus-app`)

**Files:**
- Create: `crates/cirrus-app/src/export.rs` (report part)
- Modify: `crates/cirrus-app/src/lib.rs` (`pub mod export;`)
- Test: unit tests in `crates/cirrus-app/src/export.rs` (octrees from `test_support::write_test_tree`)

**Interfaces:**
- Consumes: core `ExportOptions`, `ExportSummary`, `filter_info`, `FilterSpec::name`; app `EditLayer`, `LayerState`, `ClassTable`, `SourceIdentity`, `cirrus_render::Transform`, `scene::rotation_degrees`.
- Produces:
  - `#[derive(Clone)] pub struct ExportSource { pub id: u64, pub name: String, pub octree: Arc<Octree>, pub octree_path: PathBuf, pub identity: SourceIdentity, pub transform: Transform, pub offset: [f64; 3] }` — `id` is the persistent cloud ID.
  - `pub struct ExportFile<'a> { pub path: &'a Path, pub options: &'a ExportOptions, pub summary: &'a ExportSummary }`
  - `pub fn report(title: &str, sources: &[&ExportSource], layers: &[EditLayer], classes: &ClassTable, file: Option<ExportFile>) -> String` — lists only `LayerState::Active` layers whose cloud is in `sources`, in the order given.
- Template (exact; `{..}` filled, `[..]` conditional; numbers: scale `{}`, offsets, translations and pivots `{:.4}`, degrees `{:.3}`):

```markdown
# Processing report — {title}

Written by Cirrus {version}. Source point data is never modified.

[## Export

- File: `{file name}`
- Format: LAS 1.4, point format {7|6}[, LAZ]
- Points written: {points}
- Coordinates: scale {sx} {sy} {sz}, offset {ox} {oy} {oz}. Scale is the finest octree step of the clouds in this file; offset is the first cloud's origin in world coordinates.
- Classes: {code name, …}
- Deleted points: left out.   |   - Deleted points written with the withheld flag: {name, …}
]
## Sources

### {cloud name}

- Octree: `{octree path}`
- Source: `{path}`, {size} bytes, modified {mtime} (Unix time)      ← one line per file
- Transform: translation {tx} {ty} {tz}, rotation {rx}° {ry}° {rz}° (XYZ) about pivot {px} {py} {pz}

## Edits

Edits in stack order. A point takes the class of the last edit that contains it. Each edit keeps the points it selected when it ran.

| # | Cloud | Selection | Target | Points |
|---|---|---|---|---|
| {layer id} | {cloud name} | {ops} | {target} | {member count}[ (running)] |
                                                    ← or the line "No edits."
[## Citations

### {FilterInfo name}

- {authors}, "{title}", {venue}, {year}. {link}
]
```

- `{ops}`: each op, joined by a space: `+ {shape}` / `− {shape}` / `invert`; shapes `lasso, {n} corners`, `plane, tolerance {t:.3}`, and for filters `{FilterSpec::name()} (k = {k}, n = {n:.2})`, `(r = {radius:.3}, N = {min_neighbours})`, `(v = {voxel:.3}, M = {min_points})`. `{target}`: `{code} {name}` for an entry with a code, `{name}` for a deletion class, `class {index}` when the table has no entry. Citations: one section per distinct filter record used by the listed layers, in first-use order.
- [ ] **Step 1: Write failing tests:**
  - `report_lists_sources_edits_and_citations` — one source; layers: 1 active lasso (4 corners) target 6, 2 active SOR (k 6, n 1.0) target a deletion class `Deleted — Statistical outlier #2`, 3 undone lasso, 4 pending, 5 active SOR again. Asserts: contains the cloud's octree path and each source line; rows `| 1 | {name} | + lasso, 4 corners | 6 Building | {n} |` and `| 2 | {name} | + Statistical outlier (k = 6, n = 1.00) | Deleted — Statistical outlier #2 | {n} |`; no row for 3 or 4; the SOR citation title appears exactly once; row 1 comes before row 2; no `## Export` without a file.
  - `report_without_filters_has_no_citations`.
  - `report_describes_the_file` — with a file (`rgb: true, laz: true`, classes `[2, 6, 256]`, summary 42 points, scale `[0.001; 3]`): contains `` - File: `scan.laz` ``, `point format 7, LAZ`, `Points written: 42`, `scale 0.001 0.001 0.001`, and the withheld line naming the deletion class.
- [ ] **Step 2: Run** `cargo test -p cirrus-app export` — Expected: FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run** gate — Expected: PASS.
- [ ] **Step 5: Commit** `feat: write the processing report` with the PROGRESS row.

### Task 4: Export job (`cirrus-app`)

**Files:**
- Modify: `crates/cirrus-app/src/export.rs`
- Test: unit tests in `crates/cirrus-app/src/export.rs`

**Interfaces:**
- Consumes: Task 1–2 `export_las`, `ExportCloud`; Task 3 `ExportSource`, `ExportFile`, `report`; `EditStack::layers`.
- Produces:
  - `pub fn local_to_world(transform: &Transform, offset: [f64; 3]) -> [[f64; 4]; 4]` (formula in Global Constraints).
  - `pub fn file_paths(folder: &Path, names: &[String], laz: bool) -> Vec<PathBuf>` — `{name}.las|.laz`; a repeated name gets ` (2)`, ` (3)`, … before the extension.
  - `pub fn report_path(file: &Path) -> PathBuf` — `a.las` → `a.report.md`.
  - `pub fn export_conflict(files: &[PathBuf], report: bool) -> Option<PathBuf>` — the first target (file, then its report when `report`) that exists.
  - `pub struct ExportRequest { pub sources: Vec<ExportSource>, pub files: Vec<PathBuf>, pub options: ExportOptions, pub report: bool, pub classes: ClassTable }` — `files.len() == sources.len()`: one file per source; `files.len() == 1`: every source into it.
  - `#[derive(Clone, Debug, PartialEq)] pub enum ExportEvent { Waiting, Progress { done: u64, total: u64 }, Finished { points: u64, files: usize }, Failed(String), Cancelled }`
  - `pub struct ExportJob` with `pub fn start(request: ExportRequest, stack: EditStack, wake: impl Fn() + Send + Sync + 'static) -> Result<ExportJob, String>`, `pub fn cancel(&self)`, `pub fn poll(&mut self) -> Vec<ExportEvent>`; `Drop` cancels and joins.
- Thread: (1) while any layer of an exported cloud is `Active` and not `complete`, send `Waiting` once and sleep 50 ms, checking cancel; (2) snapshot `stack.layers()`; (3) per file, build `ExportCloud`s from the snapshot's `Active` layers of each source (cloned, stack order) and `local_to_world`, call `export_las` with progress offset by the points of earlier files over the grand total, then write the report when `request.report`; (4) on cancel or error, delete every file and report this job wrote, then send `Cancelled` or `Failed(error.to_string())`; else `Finished`.
- [ ] **Step 1: Write failing tests:**
  - `local_to_world_matches_the_transform` — a rotated, translated `Transform` with a pivot: the matrix maps three local points like `Transform::local_to_world` within 1e-9.
  - `file_paths_number_duplicates` — names `["a", "a", "b"]` → `a.las`, `a (2).las`, `b.las`; `laz` → `.laz`; `report_path("x/a.las") == "x/a.report.md"`.
  - `conflict_names_an_existing_file` — none exist → `None`; create `a.report.md` → `Some` with report on, `None` with report off.
  - `per_cloud_export_writes_files_and_reports` — two `write_test_tree` octrees (3 points each): `Finished { points: 6, files: 2 }`; both LAS files read back with 3 points; both reports exist and contain their cloud name.
  - `export_waits_for_incomplete_layers` — an `Active` layer with `complete: false` targeting 6 over every point: `Waiting` arrives and no `Finished` within 200 ms; `stack.update(id, |l| l.complete = true)` → `Finished`; the file's points are code 6.
  - `pending_selection_is_not_exported` — a `Pending` layer targeting 6, classes `[0]`: every point is written with code 0.
  - `cancel_removes_written_files` — merged export kept waiting by an incomplete layer; `cancel()` → `Cancelled`; the folder holds no file.
- [ ] **Step 2: Run** `cargo test -p cirrus-app export` — Expected: FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run** gate — Expected: PASS.
- [ ] **Step 5: Commit** `feat: run LAS export as a background job` with the PROGRESS row.

### Task 5: Export dialog, File menu and report command (`cirrus-app` UI)

**Files:**
- Create: `crates/cirrus-app/src/app/export_dialog.rs`
- Modify: `crates/cirrus-app/src/commands.rs`, `crates/cirrus-app/src/app.rs` (fields, `run_command`, `command_state`, `DialogKind`, pickers, `cancel_job`, polling), `crates/cirrus-app/src/app/panels.rs` (scene panel skips the export job), `crates/cirrus-app/src/app/dialogs.rs` (tests and snapshot), `docs/design/divergences.md`
- Test: `commands.rs` and `dialogs.rs` unit tests; snapshot `crates/cirrus-app/tests/snapshots/export_dialog.png`

**Interfaces:**
- Consumes: Task 4 everything; `scene::rotation_degrees`; dialog `modal`, `Footer`.
- Produces:
  - `Command::ExportLas` (label `Export LAS/LAZ…`, icon `icons::EXPORT`, `Ctrl E`; in `KEYED` before `Command::ToggleEdl`, as `Ctrl I` precedes `I`) and `Command::ExportReport` (label `Export processing report…`, icon `icons::FILE_TEXT`). File menu: `… SaveSceneAs, S, ExportLas, ExportReport, S, Quit`. Both get `variant_index` entries. `command_state`: both `Err("Open a cloud first")` with no cloud; `ExportLas` `Err("An export is running")` while one runs.
  - `pub(super) struct ExportDialog { pub open: bool, pub clouds: Vec<u64>, pub merged: bool, pub rgb: bool, pub laz: bool, pub report: bool, pub folder: Option<PathBuf> }` — `Default` has `report: true`. `open(&mut self, scene: &Scene)` sets `open`, `clouds` = visible clouds' persistent IDs and `rgb` = any of them has an `rgb` attribute; `merged`, `laz`, `report` and `folder` persist for the session. `folder` starts as the scene file's folder when saved.
  - `CirrusApp` fields `export_dialog: export_dialog::ExportDialog`, `export: Option<ExportJob>`; `const EXPORT_JOB: u64 = u64::MAX` keys the job in `jobs` (name `Export LAS`), so the status line and activity popover show progress and cancel; `cancel_job(EXPORT_JOB)` cancels the export; `scene_panel` skips `EXPORT_JOB`.
  - `DialogKind::ExportFolder` (`pick_folder`, sets `export_dialog.folder`) and `DialogKind::SaveReport` (`save_file`, filter `md`, default name `{scene name} report.md`; writes `report(scene name, all clouds, layers, classes, None)` on the UI thread).
- Dialog body (width `theme::DIALOG_WIDE`, icon `icons::EXPORT`): collapsing `Clouds · {n} of {m}` with a checkbox per cloud that has an octree; `Files` radios; `Format` radios and the LAZ checkbox; `Classes to include`: per class-table entry a checkbox bound to `entry.export` (marks the scene dirty on change), swatch, code (blank for deletion classes), name, then the note; `Processing report` checkbox; `Folder` row with the path (or `No folder chosen`) and `Choose…`. Footer note `{n} file(s) · up to {size}` for LAS (`points × 36` bytes for PDRF 7, `× 30` for 6, shown as `{:.1} GB` from 1 GB up, else `{:.0} MB`) and `{n} file(s)` for LAZ. Primary `Export {n} file(s)`; disabled reasons in Global Constraints order. Primary → build `ExportRequest` (names from `file_paths`, merged name = `scene_name()`, classes = entries with `export`), `ExportJob::start` with `ctx.request_repaint` as wake, insert the job, close the dialog.
- Events: `Waiting` → job message `Export waiting for edits`, fraction `None`; `Progress` → message `Exporting`, fraction `done / total`; `Finished` → drop the job, `edit_tool.message = Exported {points} points to {n} file(s).`; `Failed` → `transient_error = Export failed: {reason}`; `Cancelled` → `edit_tool.message = Export cancelled.`
- Divergences: D-009 "App does" → `` `Ctrl E` opens the Export LAS/LAZ dialog; `Ctrl ,` is not bound. ``; D-029 "App does" → `Export LAS/LAZ… (Ctrl E) and Export processing report… exist; New scene, Open recent and Close scene do not.`; new row `| D-104 | later | Dialogs, Export LAS / LAZ (design-system section 10) | Footer shows the size and file estimate. | LAZ exports show the file count only; LAZ size depends on the data. | data | | |`.
- [ ] **Step 1: Write failing tests:**
  - `export_commands_sit_in_the_file_menu` (commands.rs) — labels and `ExportLas.shortcut_text() == Some("Ctrl E")`; File menu holds both before `Quit`.
  - dialogs.rs helper `export_harness()`: `app_harness`, `startup_error = None`, `scene = two_cloud_scene()` with classes registered for codes 0 and 6, octrees from `write_test_tree` inserted for both cloud keys.
  - `ctrl_e_opens_the_export_dialog` — press `Ctrl E`: `export_dialog.open`, both clouds checked.
  - `export_needs_a_folder` — the `Export 2 files` button is disabled; Enter starts nothing.
  - `existing_file_blocks_export` — folder = tempdir holding `{first cloud name}.las`: primary disabled.
  - `export_runs_and_reports` — folder = empty tempdir, Enter: `jobs` holds `EXPORT_JOB`; step (with 2 ms sleeps, 10 s deadline) until it leaves; two LAS files and two reports exist; status text is `Exported 2 points to 2 files.`
  - `report_command_writes_markdown` — the `SaveReport` write path called with a temp file produces `# Processing report — Untitled scene`.
  - `#[ignore] snapshot_export_dialog` — `export_harness`, folder `C:/exports`, dialog open, snapshot `export_dialog` (threshold 300, as the other dialogs).
- [ ] **Step 2: Run** `cargo test -p cirrus-app export` — Expected: FAIL.
- [ ] **Step 3: Implement** per Interfaces; update `divergences.md`.
- [ ] **Step 4: Run** gate, then `UPDATE_SNAPSHOTS=1 cargo test -p cirrus-app snapshot_export_dialog -- --ignored` and open `export_dialog.png` — Expected: PASS; the dialog shows every section of the design table.
- [ ] **Step 5: Manual smoke** (owner): open a real scan, lasso-delete vegetation and run SOR, `Ctrl E`, export LAZ one per cloud; CloudCompare opens the file with no deleted points, class codes as in the tree and the transform applied; re-export with the Deleted group checked: deleted points present and withheld; the report lists the lasso and SOR rows and the SOR citation; cancel mid-export leaves no file.
- [ ] **Step 6: Commit** `feat: add the LAS export dialog and menu` with the PROGRESS row (`smoke pending` until Step 5 passes).
