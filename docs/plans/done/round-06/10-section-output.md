# Plan 10 — Section extraction, line fitting and DXF

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** A section's slab points are extracted at full detail, fitted with
straight lines (shown in `GUIDE`, removable by click), and exported per
section as a DXF R12 drawing and a report folder; the Charts panel also shows
a Results row's charts, and section rows multi-select for Export section.

**Architecture:** The maths lives in a new `cirrus_core::section` module:
`fit_lines` (sequential RANSAC on 2D points), `extract_slab` (octree walk
pruned by the slab, reusing `ClipFrame`, `merge_classes` and `ExportCloud`)
and `write_dxf`. The app turns the scene into `SlabCloud`s, runs one
background job per request (`FileJob` plus a `CancelToken`, Activity row
under a new reserved id `SECTION_JOB`), and stores the returned point count
and lines on the `Section`, which the scene file already saves as-is.

**Tech Stack:** Rust, egui 0.33.3, egui_kittest, egui_plot, rayon, serde,
glam, criterion (dev).

**Spec:** [extract-and-document.md](../../../specs/done/round-06/extract-and-document.md)
sections 4 (Show chart, multi-select), 5.4, 6, 7 (7.1–7.3, without PNG), 12–14
as they apply, and 16 (plan 10 row). Builds on plan 09 (Results panel,
`Section`, Section tool), merged on main.

## Global Constraints

- No new dependency. `cirrus-core` gains `pub mod section`; `cirrus-app`
  keeps `default-features = false` on it.
- Scene file stays `SCENE_VERSION` 4. New `Section` fields arrive with
  `#[serde(default)]`: `lines` (empty), `tolerance` (0.01), `min_length`
  (0.20).
- Line fit, exactly as spec section 6: thin to one point per cell of
  tolerance/2; sequential RANSAC, at most 1,000 iterations per line, fixed
  seed; split inliers where the gap along the line exceeds 0.05 m; runs at
  least Min length become segments refined by a closed-form 2x2 least-squares
  fit, endpoints the extreme projected inliers; remove all the line's
  inliers; stop below 30 inliers or at 500 segments. Defaults tolerance
  0.01 m, min length 0.20 m.
- Extraction keeps a point only when it is inside the slab, kept by the
  cloud box and the scene box, not deleted (class index < 256) and in a
  visible class. Only clouds shown in the view (`Scene::shown`) take part.
- 2D frame (spec 7.1): horizontal u = world X, v = world Y; vertical u =
  distance along the line from pick A, v = world Z.
- DXF: ASCII, `$ACADVER AC1009`, layers `CIRRUS_POINTS` colour 8 and
  `CIRRUS_LINES` colour 1, `POINT` and `LINE` only, Z 0, 4 decimals, `999`
  comments `Cirrus <version>`, `Section <name>`, `Frame: <frame text>`,
  `units: metres`. LF line ends.
- Copy, exactly: command `Export section…` (icon `icons::BLUEPRINT`, id
  `export_section`); dialog title `Export section`; rows `Sections`, `DXF`,
  `Points, one per`, `Fitted lines`, `Folder`, `Choose…`; primary
  `Export 1 section` / `Export N sections`; buttons `Fit lines`,
  `Export section…`, `Show chart`; fields `Tolerance` and `Min length`
  (metres); Activity row `Section 2 · extracting` or `3 sections ·
  exporting`; chart `Line-fit residuals`; table file `lines.csv`.
- Disabled-state hovers: `Select or apply a section`, `A section job is
  running`, `Wait for edits to finish`, `Open a cloud first`.
- Files per section: `<name>.dxf` and `<name>-report/` in the chosen folder;
  nothing is ever overwritten; a failed or cancelled run removes what it
  wrote.
- Cancel returns within 500 ms (checked per node and per RANSAC line).
- Windows and macOS: no platform-specific code.
- Each task commit updates `docs/plans/done/round-06/PROGRESS.md`; task N's Commit
  cell is filled in task N+1's commit, task 7's in a final docs commit. Commit
  messages end with the trailer
  `Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>`.
- Gate: `cargo fmt --all --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace`.
  Tasks 1 and 2 also run their bench once (`cargo bench -p cirrus-core --bench <name> -- --quick`)
  and record the time in PROGRESS.md.

## Review Focus

- A slab with no points (a section in empty air): Fit lines finishes with
  `points: Some(0)`, no lines, message `No lines found on Section 1.`, no
  panic. Test in Task 2.
- The section is removed (Results > Remove) while its job runs: the outcome
  for the missing id is dropped, no panic, nothing re-created. Test in Task 2.
- Export into a folder that already holds `<name>.dxf` or `<name>-report`:
  primary disabled naming the clash; the job re-checks and refuses. Test in
  Task 5.
- Two sections with the same name in one export: the second gets
  `Name (2).dxf`, never a clash between its own files. Test in Task 5.
- A cancelled export leaves no `.dxf` and no report folder behind. Test in
  Task 5.

---

### Task 1: RANSAC line fit in core, with bench

**Files:**
- Create: `crates/cirrus-core/src/section/mod.rs`, `crates/cirrus-core/src/section/fit.rs`
- Modify: `crates/cirrus-core/src/lib.rs` (`pub mod section;`),
  `crates/cirrus-core/src/register/mod.rs` (`pub(crate) use linalg::SplitMix64;`
  so the fit reuses the registration PRNG)
- Create: `crates/cirrus-core/benches/fit_lines.rs`; Modify
  `crates/cirrus-core/Cargo.toml` (`[[bench]] name = "fit_lines" harness = false`)

**Interfaces:**
- Produces:
  ```rust
  // cirrus_core::section (re-exported from fit.rs)
  #[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
  pub struct Segment { pub u1: f64, pub v1: f64, pub u2: f64, pub v2: f64, pub inliers: u32, /** metres */ pub rms: f64 }
  impl Segment { pub fn length(&self) -> f64; }
  pub const GAP: f64 = 0.05;
  pub const MIN_INLIERS: usize = 30;
  pub const MAX_SEGMENTS: usize = 500;
  pub const MAX_ITERATIONS: u32 = 1000;
  pub const SEED: u64 = 0x5EC7_10E5;
  /// The first point of each `cell`-sized grid cell, in input order.
  pub fn thin(points: &[[f64; 2]], cell: f64) -> Vec<[f64; 2]>;
  /// Spec section 6. `Err(Error::Cancelled)` when `cancel` is set.
  pub fn fit_lines(points: &[[f64; 2]], tolerance: f64, min_length: f64, cancel: &CancelToken) -> Result<Vec<Segment>>;
  ```
- Algorithm (not determined by the tests): thin with cell tolerance/2. Per
  line: `SplitMix64(SEED)` created once per call; each iteration samples two
  distinct points (skip pairs closer than tolerance), counts points within
  tolerance of the infinite line, keeps the best; the iteration budget is
  `min(MAX_ITERATIONS, ceil(ln 0.01 / ln(1 - w²)))` with w the best inlier
  ratio so far. Stop when the best has fewer than `MIN_INLIERS`. Project the
  inliers on the line, sort, split at gaps > `GAP`; each run with extent ≥
  `min_length` and ≥ 2 points becomes a segment: centroid plus the major
  eigenvector of the run's 2x2 covariance (closed form), endpoints the extreme
  projections, `rms` the root mean square perpendicular distance, `inliers`
  the run's count. Remove every inlier of the line (also from short runs),
  repeat until `MAX_SEGMENTS`. Check `cancel` once per line.
- `ponytail:` the inlier count is a serial scan; if the bench is over 1 s,
  count with rayon `par_iter` (already a dependency) and note the time.

- [ ] **Step 1: Write the failing tests** (fit.rs `#[cfg(test)]`). Fixture
  `room()`: a 4 × 3 m rectangle whose four walls stop 0.10 m short of each
  corner, one point every 2 mm along each wall, perpendicular offset
  `±0.001 m` from a deterministic `SplitMix64(7)`; the 4 m wall at v = 0 has a
  door gap from u = 1.5 to u = 2.4.
  - `fit_finds_the_walls_of_a_room_slice`: `fit_lines(&room(), 0.01, 0.20, &cancel)`
    → exactly 5 segments; each true wall piece has one segment whose
    endpoints (either order) lie within 0.01 m of its ends; every `rms <
    0.002`.
  - `fit_repeats_exactly`: two calls on `room()` return equal vectors.
  - `fit_ignores_fewer_than_30_points`: 29 collinear points → empty.
  - `fit_keeps_no_run_under_min_length`: 200 points on a 0.15 m line →
    empty.
  - `fit_stops_on_cancel`: cancel set → `Err(Error::Cancelled)`.
  - `thin_keeps_the_first_point_per_cell`: `[[0.0,0.0],[0.004,0.0],[0.006,0.0]]`
    with cell 0.005 → `[[0.0,0.0],[0.006,0.0]]`.
- [ ] **Step 2: Run** `cargo test -p cirrus-core section::` — expected FAIL
  (module missing).
- [ ] **Step 3: Implement** per Interfaces.
- [ ] **Step 4: Bench** `fit_lines.rs`: 1,000,000 points of the room slice
  scaled to 20 × 15 m with ±3 mm noise, `fit_lines(.., 0.01, 0.20, ..)`,
  `sample_size(10)`. Run `cargo bench -p cirrus-core --bench fit_lines -- --quick`;
  record the median in PROGRESS.md (target 1 s, spec 13).
- [ ] **Step 5: Run** the gate — expected PASS.
- [ ] **Step 6: Commit** `feat: fit lines to 2D section points` (PROGRESS row 1 `done`).

### Task 2: Slab extraction job and Fit lines

**Files:**
- Create: `crates/cirrus-core/src/section/extract.rs` (re-export from `section/mod.rs`)
- Create: `crates/cirrus-core/tests/section_slab.rs`,
  `crates/cirrus-core/benches/slab_extract.rs` (`[[bench]]` in Cargo.toml)
- Modify: `crates/cirrus-app/src/section.rs` (fields, `uv_rows`,
  `uv_to_world`, `check`)
- Create: `crates/cirrus-app/src/section_job.rs` (`pub mod section_job;` in `lib.rs`)
- Create: `crates/cirrus-app/src/app/section_output.rs` (`mod section_output;` in `app.rs`)
- Modify: `crates/cirrus-app/src/app.rs` (`const SECTION_JOB: u64 = u64::MAX - 2;`
  ~59; field `section_job: Option<(FileJob<cirrus_core::Result<Vec<SectionOutcome>>>, CancelToken)>`;
  `cancel_job` arm ~985 `"Cancelling section job"`; `self.poll_section_job()`
  next to `self.poll_export()` ~2571)
- Modify: `crates/cirrus-app/src/app/panels.rs` (open-job filter ~785 and the
  Activity popover ~1888: reserved ids start at `SECTION_JOB`; popover
  `SECTION_JOB` shows `Working`; `inspector` ~1505 Section header gains
  `Tolerance`, `Min length`, `Fit lines`), `crates/cirrus-app/src/app/states.rs`
  ~28 (same filter), `crates/cirrus-app/src/app/results_panel.rs` (section
  menu `Fit lines` after `Look along section`)

**Interfaces:**
- Consumes: `Segment`, `fit_lines` (Task 1); `ExportCloud` (core export.rs);
  `ClipBox::frame(DMat4) -> ClipFrame`; `ClipBox::cloud_clip()`;
  `Scene::{shown, all_bounds, applied_section, update_section, visible_classes}`;
  `EditStack::{layers, incomplete}`; `FileJob::spawn`.
- Produces:
  ```rust
  // cirrus_core::section (extract.rs)
  pub struct SlabCloud {
      /// Octree, active layers (stack order) and column-major local_to_world.
      pub cloud: ExportCloud,
      pub visible: Vec<ClassIndex>,
      pub clip: Option<CloudClip>,        // local frame
      pub scene_clip: Option<ClipFrame>,  // local frame, as LayerSpec.scene_clip
      pub slab: ClipFrame,                // local frame
  }
  /// Kept slab points as (u, v): `to_uv` rows map world to the drawing frame.
  pub fn extract_slab(clouds: &[SlabCloud], to_uv: [[f64; 4]; 2], cancel: &CancelToken) -> Result<Vec<[f64; 2]>>;

  // cirrus_app::section
  pub const DEFAULT_TOLERANCE: f64 = 0.01;
  pub const DEFAULT_MIN_LENGTH: f64 = 0.20;
  // Section gains (serde defaults as Global Constraints):
  //   pub lines: Vec<Segment>, pub tolerance: f64, pub min_length: f64
  impl Section {
      pub fn uv_rows(&self) -> [[f64; 4]; 2];           // world → (u, v)
      pub fn uv_to_world(&self, uv: [f64; 2]) -> DVec3; // horizontal: z = origin z
  }

  // cirrus_app::section_job
  pub struct SectionWork { pub section: Section, pub clouds: Vec<SlabCloud>, pub names: Vec<String>, pub fit: bool }
  pub struct SectionOutcome { pub id: u64, pub points: u64, pub lines: Option<Vec<Segment>> }
  /// Shown clouds with an octree, as `SlabCloud`s for `section`; empty with no bounds.
  pub fn slab_clouds(scene: &Scene, octrees: &HashMap<CloudKey, Arc<Octree>>, section: &Section) -> (Vec<SlabCloud>, Vec<String>);
  /// Extracts each section, fits when `fit`; Task 5 adds the export argument.
  pub fn run(work: Vec<SectionWork>, cancel: &CancelToken) -> cirrus_core::Result<Vec<SectionOutcome>>;

  // app/section_output.rs
  impl CirrusApp {
      /// Err with the hover copy when no job may start.
      pub(super) fn section_job_state(&self) -> Result<(), &'static str>;
      pub(super) fn start_fit_lines(&mut self, ctx: &egui::Context, id: u64);
      pub(super) fn poll_section_job(&mut self);
  }
  ```
- `extract_slab`: DFS from the root; skip a node whose global box (minus
  `metadata.offset`) maps, through `slab.unit` on its 8 corners, to an AABB
  missing `[-1, 1]³`; collect the rest, then rayon `par_iter` over them:
  `read_node`, effective classes `merge_classes(base, name, &layers)` (base =
  classification or zeros, as `export.rs`), keep per Global Constraints, map
  through `local_to_world` then `to_uv`. Check `cancel` per node. No colour
  is kept (Rulings).
- `uv_rows`: horizontal `[[1,0,0,0],[0,1,0,0]]`; vertical `[[cos, sin, 0,
  -(cos·Ax + sin·Ay)], [0,0,1,0]]` with yaw's cos/sin.
- `slab_clouds`: per shown cloud with an octree, `m =
  transform.local_to_world_matrix(offset)`; layers = active layers of the
  cloud from `scene.edits.layers()`; `clip` = active cloud box
  `cloud_clip()`; `scene_clip` = active scene box `frame(m)`; `slab =
  section.clip_box(bounds).frame(m)`; visible = `scene.visible_classes()`.
- `section_job_state`: `Open a cloud first` when no shown cloud has an
  octree; `A section job is running` when `section_job` is set; `Wait for
  edits to finish` when a shown cloud has `edits.incomplete(id)` non-empty.
- `start_fit_lines`: one `SectionWork { fit: true }`, Activity row
  `JobStatus { name: "Section 2 · extracting", fraction: None, message: "Extracting" }`.
- `poll_section_job`: on `Ok(Ok(outcomes))` update each still-existing section
  (`points = Some(n)`, `lines` when `Some`) via `update_section`; message
  `Fitted N lines on Section 2.` or `No lines found on Section 2.`; on
  `Cancelled` `Section job cancelled.`; any other error `transient_error =
  "Section job failed: …"`. Removes the `SECTION_JOB` row.
- Inspector Section header, under the existing line: `Tolerance` and `Min
  length` `DragValue`s (metres, speed 0.001, ranges 0.001..=1.0 and
  0.0..=10.0; a change calls `update_section`), then `Fit lines` enabled by
  `section_job_state` with its Err as hover.

- [ ] **Step 1: Write the failing tests**
  - `crates/cirrus-core/tests/section_slab.rs` (with `mod common;`, fixture
    `common::synth::octree` on a 2 m grid at 0.05 m pitch):
    - `slab_keeps_exactly_the_points_inside`: cloud turned 30° about Z and
      moved `(10, 5, 0)`; horizontal slab z 1.0, thickness 0.08; a scene box
      keeping world x < 10.8; cloud box keeping local y < 1.5. Expected = a
      brute-force pass over every node with the same predicates (no pruning);
      `extract_slab` returns the same (u, v) multiset (sorted, ±1e-9).
    - `slab_skips_deleted_and_hidden_classes`: one layer targets 256 on root
      indices 0..10, one targets 5 on 10..20, visible `[0..=4]` → none of those
      20 points is returned (compare with the brute force).
    - `slab_extraction_cancels`: cancel set → `Err(Error::Cancelled)`.
  - `crates/cirrus-app/src/section.rs`:
    - `uv_rows_follow_the_drawing_frame`: vertical A `(1,1,0)`, B `(1,5,0)`;
      world `(1,3,2)` → `(2.0, 2.0)`; `uv_to_world([2.0, 2.0]) == (1,3,2)`;
      horizontal → `(x, y)`.
    - `old_sections_load_with_fit_defaults`: a section JSON without the new
      fields → `lines` empty, tolerance 0.01, min length 0.20; `check` rejects
      tolerance 0.
  - `crates/cirrus-app/src/section_job.rs`:
    - `fit_lines_job_finds_the_walls` (with `test_support::lattice_cloud` on
      the Task 1 room slice lifted to z ∈ {0.95, 1.0, 1.05}): horizontal
      section z 1.0 thickness 0.2, `run(.., fit: true)` → `points ==` the
      cloud's point count, 5 lines.
    - `empty_slab_fits_nothing`: section at z 50 → `points == 0`, `lines ==
      Some(vec![])`.
  - `crates/cirrus-app/src/app/section_output.rs` (kittest, `app_harness`
    plus the lattice room):
    - `fit_lines_from_the_inspector_stores_lines`: apply the section, click
      `Fit lines`, step until `SECTION_JOB` is gone → section has 5 lines,
      Results metric shows its point count, message `Fitted 5 lines on
      Section 1.`.
    - `removing_a_section_mid_job_drops_its_outcome`: start, `remove_section`,
      finish → no section, no panic.
    - `fit_lines_waits_for_edits`: an incomplete layer on the cloud →
      `section_job_state() == Err("Wait for edits to finish")`.
- [ ] **Step 2: Run** `cargo test -p cirrus-core --test section_slab` and
  `cargo test -p cirrus-app -- uv_rows old_sections_load fit_lines empty_slab removing_a_section` — expected FAIL.
- [ ] **Step 3: Implement** per Interfaces. Update every `Section` literal
  (`Section::horizontal`) for the new fields.
- [ ] **Step 4: Bench** `slab_extract.rs`: 10,000,000 points written as a PLY
  fixture (as `benches/convert.rs` does), converted once, then
  `extract_slab` for a 0.05 m horizontal slab; `sample_size(10)`. Run
  `cargo bench -p cirrus-core --bench slab_extract -- --quick`; record the
  median in PROGRESS.md.
- [ ] **Step 5: Run** the gate — expected PASS.
- [ ] **Step 6: Commit** `feat: extract section slabs and fit their lines` (PROGRESS row 2 `done`, row 1 Commit cell).

### Task 3: Fitted lines display and click removal

**Files:**
- Modify: `crates/cirrus-app/src/viewport.rs` (`SectionView.lines`,
  `paint_section` ~456)
- Modify: `crates/cirrus-app/src/app/section_tool.rs`
  (`update_section_handle` ~120)

**Interfaces:**
- Consumes: `Section::{lines, uv_to_world}` (Task 2); `project_segment`,
  `segment_distance`, `HANDLE_HIT`.
- Produces: `SectionView.lines: Vec<[DVec3; 2]>` — the applied section's
  segments through `uv_to_world`; painted with
  `Stroke::new(theme::GUIDE_WIDTH, theme::GUIDE)` before the outline.
- Removal: in `update_section_handle`, a press not on the arrow whose pixel is
  within `HANDLE_HIT * ppp` of a projected line removes the nearest such line
  (`update_section`, outside undo) and sets `captured = true`, so the press
  never becomes a pick. The arrow wins when both are near.

- [ ] **Step 1: Write the failing tests** (section_tool.rs, existing
  `harness()` and the drag test's projection helpers)
  - `fitted_lines_are_drawn`: applied section with one segment → the returned
    `SectionView.lines` holds its two world endpoints (±1e-9).
  - `clicking_a_line_removes_it`: press and release on the projected midpoint
    of one of two segments → one left, no new section, applied one unchanged
    otherwise, `scene.is_dirty()`.
  - `clicking_beside_a_line_picks`: a press 20 px away → both lines kept.
- [ ] **Step 2: Run** `cargo test -p cirrus-app -- fitted_lines_are_drawn clicking_a_line clicking_beside` — expected FAIL.
- [ ] **Step 3: Implement** per Interfaces.
- [ ] **Step 4: Run** the gate — expected PASS.
- [ ] **Step 5: Commit** `feat: draw fitted lines and remove them by click` (PROGRESS row 3, row 2 Commit cell).

### Task 4: DXF R12 writer

**Files:**
- Create: `crates/cirrus-core/src/section/dxf.rs` (re-export `write_dxf`)

**Interfaces:**
- Consumes: `Segment` (Task 1).
- Produces:
  ```rust
  /// Spec 7.2: `999` per comment, HEADER, TABLES/LAYER, ENTITIES, EOF.
  pub fn write_dxf(out: &mut dyn std::io::Write, comments: &[String], points: &[[f64; 2]], lines: &[Segment]) -> std::io::Result<()>;
  ```
- Layer entries carry `2` name, `70 0`, `62` colour, `6 CONTINUOUS`; the
  table header `70 2`. Numbers `{:.4}`.

- [ ] **Step 1: Write the failing tests** (dxf.rs)
  - `dxf_matches_the_golden_text`: comments `["Section 1"]`, points
    `[[1.0, 2.0]]`, one segment `(0,0)–(3,4)` → output equals the inline
    `GOLDEN` const, which spells the whole file: `999/Section 1`, HEADER with
    `9/$ACADVER/1/AC1009`, TABLES with the two layers, ENTITIES with
    `0/POINT/8/CIRRUS_POINTS/10/1.0000/20/2.0000/30/0.0000` and
    `0/LINE/8/CIRRUS_LINES/10/0.0000/20/0.0000/30/0.0000/11/3.0000/21/4.0000/31/0.0000`,
    `0/ENDSEC`, `0/EOF` (one value per line, LF).
  - `dxf_parses_back`: 100 random points and 7 segments → a test-only reader
    of (code, value) line pairs finds every `POINT` (10, 20) and `LINE`
    (10, 20, 11, 21) equal to the input at 4 decimals, every 30/31 `0.0000`,
    and pairs count = lines / 2.
- [ ] **Step 2: Run** `cargo test -p cirrus-core dxf` — expected FAIL.
- [ ] **Step 3: Implement** per Interfaces.
- [ ] **Step 4: Run** the gate — expected PASS.
- [ ] **Step 5: Commit** `feat: write section drawings as DXF R12` (PROGRESS row 4, row 3 Commit cell).

### Task 5: Export section dialog, files and report

**Files:**
- Modify: `crates/cirrus-app/src/section.rs` (`frame_text`)
- Modify: `crates/cirrus-app/src/section_job.rs` (export, report, charts, paths)
- Modify: `crates/cirrus-app/src/app/section_output.rs` (dialog, targets)
- Modify: `crates/cirrus-app/src/commands.rs` (`Command::ExportSection`: label,
  icon `icons::BLUEPRINT`, id `export_section`, File menu between `ExportLas`
  and `ExportReport` ~330, `RailGroup::Export` members `[ExportLas,
  ExportSection, ExportReport]` ~546, ordinal `41` ~693, both explicit test
  lists ~737/~803, the `at(ExportLas) + 1 == at(ExportReport)` test ~868
  becomes `+ 2`)
- Modify: `crates/cirrus-app/src/app.rs` (`command_state` gate,
  `run_command` arm opening the dialog, `DialogKind::SectionFolder` picker
  ~844 / result ~926, `self.export_section_dialog_ui(ctx)` next to
  `export_dialog_ui` ~2657)
- Modify: `crates/cirrus-app/src/app/results_panel.rs` (multi-select, menu
  `Export section…`), `crates/cirrus-app/src/app/panels.rs` (Inspector
  `Export section…` button)

**Interfaces:**
- Consumes: Tasks 1, 2 and 4; `export::file_paths`; `report::{OperationReport, Block, Table, Chart, Cell, Kind}`.
- Produces:
  ```rust
  // cirrus_app::section
  impl Section {
      /// "u = world X, v = world Y" or
      /// "u = distance along the line from A (x, y, z) towards (dx, dy, 0), v = world Z" (3 decimals).
      pub fn frame_text(&self) -> String;
  }
  // cirrus_app::section_job
  pub struct SectionExport { pub folder: PathBuf, pub spacing: f64, pub points: bool, pub lines: bool }
  /// (`<name>.dxf`, `<name>-report`) per name: `file_paths(folder, names, false)`
  /// with extension `dxf`, report folder from its stem.
  pub fn section_files(folder: &Path, names: &[String]) -> Vec<(PathBuf, PathBuf)>;
  /// The first of the files or folders that already exists.
  pub fn section_conflict(files: &[(PathBuf, PathBuf)]) -> Option<PathBuf>;
  /// "Line-fit residuals": step series of segment counts per 0.5 mm RMS bin; empty with no lines.
  pub fn section_charts(section: &Section) -> Vec<Chart>;
  /// Spec 7.3; `timings` = extract, fit, write.
  pub fn section_report(section: &Section, clouds: &[String], timings: [Duration; 3]) -> OperationReport;
  pub fn run(work: Vec<SectionWork>, export: Option<&SectionExport>, cancel: &CancelToken) -> cirrus_core::Result<Vec<SectionOutcome>>;
  // app/section_output.rs
  pub(super) struct SectionExportDialog { pub open: bool, pub sections: Vec<u64>, pub points: bool, pub spacing: f64, pub lines: bool, pub folder: Option<PathBuf> }
  // defaults: points true, spacing 0.01, lines true; all but open/sections persist for the session
  impl CirrusApp {
      /// Section ids selected in Results, else the applied one.
      pub(super) fn export_section_targets(&self) -> Vec<u64>;
      pub(super) fn export_section_dialog_ui(&mut self, ctx: &egui::Context);
  }
  ```
- `run` with an export: per section extract, fit when `fit` (set by the
  dialog when Fitted lines is ticked and the section has no lines), `thin`
  the points to `spacing` when Points is ticked, re-check
  `section_conflict`, write the DXF with `File::create_new` and the report
  with `OperationReport::write`; on any error remove the files and folders
  this run created. DXF comments per Global Constraints.
- Report: title the section name; metadata `Clouds`, `Frame`, `Plane`
  (`z = 3.200 m`, or `A (x, y, z), direction (dx, dy, 0), length L m`),
  `Thickness`, `Points`, `Extract`, `Fit`, `Write` (seconds, 2 decimals); a
  `Table` `lines` (`lines.csv`) with columns `u1_m, v1_m, u2_m, v2_m,
  length_m, inliers, rms_mm`; `Block::Chart` from `section_charts`.
- `command_state(ExportSection)`: Err `Select or apply a section` when
  `export_section_targets()` is empty, else `section_job_state()`.
- Dialog (`modal`, `theme::DIALOG_WIDE`, `icons::BLUEPRINT`, `Export
  section`): `Sections` line with the name or `N sections`; `DXF` row with
  `Points, one per` (`DragValue` metres, 0.001..=1.0) and `Fitted lines`;
  `Folder` row as the LAS dialog. Primary states, in order: `Choose a
  folder`; `Check points or fitted lines`; `<file> already exists there.
  Choose another folder.` Primary starts the job (`N sections · exporting`
  or `Section 2 · extracting`), message `Exported N sections to <folder>.`
  No PNG row (Rulings).
- Results multi-select: a plain click on a section row toggles applied as
  today and sets `results_selected` to `[row]` when it becomes applied, `[]`
  when not; Ctrl or Shift toggles the row in `results_selected` without
  touching applied. A section row draws selected when applied or in
  `results_selected`.

- [ ] **Step 1: Write the failing tests**
  - section.rs `frame_text_states_the_frame`: horizontal → `u = world X, v =
    world Y`; vertical A `(1,2,3)` yaw 0 → contains `from A (1.000, 2.000,
    3.000) towards (1.000, 0.000, 0)`.
  - section_job.rs:
    - `section_files_name_each_section`: `["Section 1", "Section 1"]` →
      `Section 1.dxf`, `Section 1-report`, `Section 1 (2).dxf`,
      `Section 1 (2)-report`.
    - `export_writes_dxf_and_report` (tempdir, lattice room): one section →
      `Section 1.dxf` parses as DXF (starts with `999`), its `LINE` count is 5;
      `Section 1-report/report.md`, `lines.csv` (6 rows with header) and one
      `chart-1-line-fit-residuals.svg` exist.
    - `export_refuses_an_existing_file`: `Section 1-report` pre-created → Err
      naming it, no `.dxf` left.
    - `cancelled_export_leaves_nothing`: cancel set → `Err(Cancelled)`, folder
      empty.
  - section_output.rs (kittest):
    - `export_section_needs_a_section`: no section →
      `command_state(ExportSection) == Err("Select or apply a section")`;
      applied → Ok.
    - `ctrl_click_multi_selects_sections`: three sections; click row 1, Ctrl
      click rows 2 and 3 → `export_section_targets() == [1, 2, 3]`, only
      section 1 applied; open the dialog → label `3 sections`, button
      `Export 3 sections`.
    - `export_dialog_names_the_clash`: folder holding `Section 1.dxf` → hover
      on the disabled primary contains `Section 1.dxf already exists there.`
  - commands.rs: the File menu and label assertions for `Export section…`.
- [ ] **Step 2: Run** `cargo test -p cirrus-app -- frame_text section_files export_ cancelled_export ctrl_click_multi` — expected FAIL.
- [ ] **Step 3: Implement** per Interfaces.
- [ ] **Step 4: Run** the gate — expected PASS.
- [ ] **Step 5: Commit** `feat: export sections as DXF with a report` (PROGRESS row 5, row 4 Commit cell).

### Task 6: Charts panel shows Results charts

**Files:**
- Modify: `crates/cirrus-app/src/app/charts_window.rs` (`shown_charts`)
- Modify: `crates/cirrus-app/src/app/dock.rs` ~380, `crates/cirrus-app/src/app.rs`
  ~1764 (use `shown_charts`)
- Modify: `crates/cirrus-app/src/app/results_panel.rs` (registration menu
  `Show chart` first)

**Interfaces:**
- Consumes: `registration::report(&RegistrationRecord) -> OperationReport`;
  `section_charts` (Task 5); `results_selected`.
- Produces:
  ```rust
  impl CirrusApp {
      /// The live session's charts, else those of the last selected Results row.
      pub(super) fn shown_charts(&self) -> Option<Vec<Chart>>;
  }
  ```
  Registration row charts: the `Block::Chart`s of `registration::report`.
  Section row charts: `section_charts`. `None` when empty. `session_charts`
  stays; `charts_panel`, `sync_panels` and the `TogglePanel(Charts)` gate call
  `shown_charts`.
- Copy: empty text `Charts appear here while Align by pairs or Fine align has
  a result, or for a Results row.`; gate `Charts open from Align by pairs,
  Fine align or a Results row`.
- `Show chart`: `results_selected = vec![row]`, `charts = Some(String::new())`
  (the dock opens the panel on the next `sync_panels`). Shown only when the
  row has charts.

- [ ] **Step 1: Write the failing tests** (results_panel.rs, kittest)
  - `show_chart_opens_a_registration_s_charts`: a refined record, no session;
    context menu `Show chart` → `Panel::Charts` in the dock, `shown_charts()`
    titles equal the report's chart titles.
  - `live_session_wins_over_the_row`: with a Fine align session that has
    charts, `shown_charts() == session_charts()`.
  - `selecting_a_section_with_lines_charts_it`: section with lines applied
    from Results → `shown_charts()` holds `Line-fit residuals`.
- [ ] **Step 2: Run** `cargo test -p cirrus-app -- show_chart live_session_wins selecting_a_section_with_lines` — expected FAIL.
- [ ] **Step 3: Implement** per Interfaces.
- [ ] **Step 4: Run** the gate — expected PASS.
- [ ] **Step 5: Commit** `feat: show a Results row's charts` (PROGRESS row 6, row 5 Commit cell).

### Task 7: Design system, manual and snapshots

**Files:**
- Modify: `docs/design/design-system.md` (§5 icon map: Export section
  `BLUEPRINT`; §7 File menu: Export section… after Export LAS/LAZ…; §9 tool
  states: fitted lines `GUIDE`, click removes; §10 dialogs: Export section
  (420); §16 rail Export group members)
- Modify: `docs/design/divergences.md` (row D-132, "Section output": no PNG
  row until plan 11, fitted lines show only in the Section tool, Results
  section rows multi-select with Ctrl/Shift, `Show chart` on registration
  rows only; ruling `revise design (agent, owner to confirm)`)
- Modify: `docs/site/src/tools/section.md` (Fit lines, tolerance and min
  length, click to remove, the 2D frame), `docs/site/src/results.md` (Show
  chart, Ctrl/Shift on section rows), `docs/site/src/tools/export.md`
  (Export section, files written, report contents)
- Modify: `docs/README.md` (plan 10 row), `docs/plans/done/round-06/PROGRESS.md`
- Test: `crates/cirrus-app/src/app/section_output.rs` in-crate ignored
  snapshot `export_section_dialog` (three sections selected, a folder set);
  refresh `menu_file_open` and `results_panel`; PNGs in
  `crates/cirrus-app/tests/snapshots/`, copied to `docs/site/src/images/`

- [ ] **Step 1: Add** the `export_section_dialog` snapshot test (ignored, like `snapshot_results_panel`).
- [ ] **Step 2: Refresh** `UPDATE_SNAPSHOTS=1 cargo test -p cirrus-app -- --ignored export_section_dialog menu_file_open results_panel`
  and inspect the PNGs (`Export section…` between the LAS and report items;
  dialog 420 wide, primary `Export 3 sections`).
- [ ] **Step 3: Edit** the docs.
- [ ] **Step 4: Gate** — expected PASS; then `cargo test --workspace -- --ignored`
  (known failures only, as listed under Plan 09).
- [ ] **Step 5: Commit** `docs: describe section extraction, line fitting and DXF` (PROGRESS row 7, row 6 Commit cell); then a final docs commit fills row 7.
- [ ] **Owner, real app:** cut a plan and a vertical section, Fit lines,
  remove a stray line by click, export both to DXF, open them in a CAD
  program and check the frame against the report; Show chart on a
  registration row.

## Rulings

- Ruling: RANSAC (Task 1) comes before extraction (Task 2), against the spec row's order — the extraction job then ships with its consumer, Fit lines — none.
- Ruling: the Export section dialog has no PNG row at all; plan 11 adds it with the orthophoto renderer — a disabled control with no behaviour is noise — plan 11 edits the dialog it would have edited anyway.
- Ruling: extracted points carry no colour — no plan-10 consumer reads it and plan 11's PNG uses the renderer — a field to add if a coloured DXF is wanted.
- Ruling: a section job refuses to start while a shown cloud has a filling edit layer (`Wait for edits to finish`) instead of waiting like `ExportJob` — no wait loop or Waiting event — an extra click after a large edit.
- Ruling: one section job at a time under `SECTION_JOB = u64::MAX - 2`; the open-job filters move from `< REGISTER_JOB` to `< SECTION_JOB` — reuses `FileJob`; no progress fraction — the Activity row shows `Working` without a percentage.
- Ruling: fitted lines draw only in the Section tool, on the applied section — `SectionView` already exists only there — lines invisible outside the tool.
- Ruling: `Segment` stores `u1, v1, u2, v2, inliers, rms` (rms in metres; mm only in the CSV and chart) — matches spec 11 field names — none.
- Ruling: `Show chart` is on registration rows only (spec 4); a section row's residual chart shows when the row is selected and Charts is open — the spec lists Show chart for registration and georeference — one extra menu item later.
- Ruling: section rows join `results_selected` on Ctrl/Shift without changing applied; a plain click selects the row only when it becomes applied — keeps plan 09's toggle and makes Export targets explicit — none.
- Ruling: no EPSG line in DXF comments or the report yet; plan 12 adds it with the CRS — there is no `crs` field before plan 12 — none.
- Ruling: the DXF golden text is an inline const, not a checked-in file — `core.autocrlf` would rewrite a file's line ends — none.
- Ruling: Export section writes the report folder even when only points are exported — the spec writes `<name>-report/` per section — none.
- Ruling: the Activity row name is `Section N · extracting` for the whole job (extract, fit, write) — spec copy, one status string — the row does not show the fit or write phase.
