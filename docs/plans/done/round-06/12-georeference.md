# Plan 12 — Georeference and EPSG

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** A Register-group tool, Georeference, takes surveyed control points
(typed or imported from CSV), picks each on the cloud, solves them live with
the registration point-pair solver, and applies one similarity to every cloud
as one undo step; the scene keeps the record and an EPSG code, which Results,
reports and section DXF comments state.

**Architecture:** A new pure module `cirrus_app::georef` holds the control
points, the session (rows, selection, options), the CSV parser, the solve
(`solve_pairs` with moving = picked world point, target = surveyed point),
Apply, the record and the report. The app side is one new file,
`app/georef_panel.rs`: the floating Control points panel (a contextual dock
panel placed like Pairs), the pick hand-off, the hint and the CSV picker. Apply
goes through the existing group preview (`Scene::preview_transforms` then
`commit_preview_as`), which already makes one undo command with a history step
per cloud. The record and the EPSG code are two `#[serde(default)]` scene-file
fields. The Results row and its charts reuse plan 09/10's `ResultRow` and
`shown_charts`. The EPSG line reaches section DXF comments, section reports,
ortho reports and registration reports through one helper, `report::crs_row`.

**Tech Stack:** Rust, egui 0.33.3, egui_kittest, egui_phosphor, glam, serde,
rfd.

**Spec:** [extract-and-document.md](../../../specs/done/round-06/extract-and-document.md)
section 10, section 4's georeference rows (click shows control-point markers;
context Show chart, Export report…; no Remove), 11 (`georeference`, `crs`),
12–14 as they apply, and 16 (plan 12 row). Builds on plan 09 (Results), plan
10 (DXF comments, section report, Results charts) and plan 11 (ortho report),
merged on main. Plan 10's ruling "no EPSG line in DXF comments or the report
yet" is closed here.

## Global Constraints

- No new dependency. CSV is parsed by hand; the file picker is `rfd`, as the
  other pickers.
- Scene file stays version 4. New fields `georeference: Option<GeorefRecord>`
  and `crs: Option<u32>`, both `#[serde(default)]`; older files open with
  neither.
- Solver: `cirrus_core::register::solve_pairs` with `Pair { moving: picked
  world point, target: surveyed point, sigma_moving: pick sigma
  (`register_tool::pick_sigma`), sigma_target: 0.0 }`. At least 3 enabled,
  picked points on open clouds, else `Pick at least 3 points.` (checked
  before calling the solver, whose own message says "pairs").
- Defaults: Keep vertical on, Estimate scale off (spec decision 22).
- Apply moves every open cloud, hidden ones included, by the same similarity:
  value `register_tool::moved(&c.view.transform, c.metadata.offset, &delta)`,
  one `preview_transforms` call, then `commit_preview_as(StepSource::Georeference, Some(rmse))`.
  History label `Georeference`. Apply is refused while any saved cloud is not
  open (`CirrusApp::unresolved_clouds`), so no cloud is left behind (spec
  anti-goal).
- EPSG: a bare `u32` above 0, no lookup, no reprojection, no LAS CRS record,
  no `.prj` beside world files. Shown as `EPSG:25829`. Report metadata row
  `CRS` = `EPSG:25829`; DXF comment `CRS: EPSG:25829`; both omitted when no
  code is set.
- Copy, exactly: tool `Georeference` (icon `icons::MAP_PIN_AREA`, member id
  `georeference`, no key, Shift R cycles); panel `Control points` (dock panel
  name, icon `MAP_PIN_AREA`), header note `3 needed, 4+ better`; columns `#`,
  `Name`, `X (E)`, `Y (N)`, `Z`, `Picked`, `Residual`; picked cell `✓`,
  awaited cell `Click the point for CP03`, otherwise `—`; disabled residual
  `off`; buttons `+ Point`, `Import CSV…`; checkboxes `Keep vertical`,
  `Estimate scale`; metric `RMS 5.2 mm`; field label `EPSG`; footer `Cancel`,
  `Apply to 4 clouds` (`Apply to 1 cloud`); new row names `CP01`, `CP02`, …
  (two digits, the row number).
- Messages, exactly: pick `Picked CP03 ±2.1 mm at this zoom · zoom in to
  refine`; no row `Add a point first`; all picked, none selected `Select a
  point to re-pick it`; import `Imported 5 points.`; import error `Not
  imported: line 3 needs a name, X, Y and Z.`; apply `Georeferenced 4 clouds.
  Ctrl Z undoes it.`; blocked Apply hover `Open or relink <name> first`;
  invalid EPSG hover `EPSG codes are whole numbers above 0`; flagged residual
  hover `Check this point`.
- Hints: no rows `Add a point or Import CSV…`; selected row `Click the new
  point for CP02`; awaited row `Click the point for CP03 · Esc leaves`; all
  picked `Apply moves every cloud as one undo step`.
- Results row, exactly: title `Georeference · 5 points · EPSG:25829` (no
  ` · EPSG:…` without a code; 5 = points in the solve), metric `RMS 5.2 mm`
  (`registration::mm`, one decimal). Context menu `Show chart`, `Export
  report…`; no Remove (spec decision 19).
- Report folder files: `report.md`, `control_points.csv` (columns `name`,
  `surveyed_x_m`, `surveyed_y_m`, `surveyed_z_m`, `picked_x_m`, `picked_y_m`,
  `picked_z_m`, `residual_mm`, `enabled`), chart `Residual per point`
  (x `Point`, y `Residual (mm)`) as SVG, as `OperationReport::write` does.
- Windows and macOS: no platform-specific code.
- Each task commit updates `docs/plans/done/round-06/PROGRESS.md`; task N's Commit
  cell is filled in task N+1's commit, task 6's in a final docs commit. Commit
  messages end with the trailer
  `Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>`.
- Gate: `cargo fmt --all --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace`.

## Review Focus

- A surveyor's CSV from a European locale: semicolon separators with decimal
  commas (`CP01;512034,112;4381220,905;41,233`), a header row, blank lines and
  CRLF. Expected: every point imported with the right values; a short line
  names its line number and imports nothing. Test in Task 1.
- National coordinates (E 512 034, N 4 381 220): the solve and Apply keep
  millimetres; after Apply each pick sits on its surveyed point within its
  residual and the view frames the moved clouds. Test in Task 3.
- A saved cloud still opening or missing at Apply: Apply is disabled and
  names it, nothing moves (the "some clouds and not others" anti-goal). Test
  in Task 3.
- Ctrl Z after Apply: every cloud returns in one step and loses its
  `Georeference` history step; the record stays, and reopening the tool
  re-solves from the picks as the clouds now are. Test in Tasks 3 and 4.
- A picked cloud closed or removed: its rows show unpicked, leave the solve
  and the marks, and nothing panics. Test in Task 2.

---

### Task 1: Control points panel, picking and CSV import

**Files:**
- Create: `crates/cirrus-app/src/georef.rs` (`pub mod georef;` in `lib.rs`)
- Create: `crates/cirrus-app/src/app/georef_panel.rs` (`mod georef_panel;` in
  `app.rs`)
- Modify: `crates/cirrus-app/src/app.rs` (`Tool::Georeference` after
  `Register`; field `georef: Option<crate::georef::GeorefSession>`, `None` at
  start and in the scene reset beside `self.align = None` ~2184; pick
  dispatch beside the `AlignPairs | Register` arm ~1323; pick gating
  `|| self.tool == Tool::Georeference` ~2978; marks into `pair_marks` ~2772;
  Escape ~2716; hint ~2497; command state `Georeference needs a cloud` when
  `scene.clouds` is empty; `DialogKind::ControlPointsCsv` with
  `rfd::FileDialog::new().set_title("Control points").add_filter("Coordinates", &["csv", "txt"]).pick_file()`,
  listed as stale with the other scene-bound kinds)
- Modify: `crates/cirrus-app/src/commands.rs` (label, icon `MAP_PIN_AREA`,
  Tools menu after `Fine align (ICP)`, `RailGroup::Register` members, member
  id `georeference`; test lists and `seen.len()` 43 → 44)
- Modify: `crates/cirrus-app/src/app/panels.rs` (`set_tool`: entering
  Georeference calls `start_georef`)
- Modify: `crates/cirrus-app/src/app/dock.rs` (`Panel::ControlPoints`, name
  `Control points`, icon `MAP_PIN_AREA`, not closable, not in `MENU`;
  `sync_panels` wants it while `tool == Georeference && georef.is_some()`;
  `insert_panel` floats it like Pairs, `GEOREF_WIDTH` 600 × `PAIRS_HEIGHT`;
  `panel_ui` calls `control_points_ui`)
- Modify: `crates/cirrus-app/src/layout.rs` (`to_json` drops
  `Panel::ControlPoints` with Pairs and FineAlign)

**Interfaces:**
- Consumes: `register_tool::{cloud, pick_sigma}`, `registration::PickRef`,
  `viewport::PickMark`, `theme::{MUTED, SKY, PAIR_COLOURS}`, `PointRef`.
- Produces:
  ```rust
  // cirrus_app::georef
  #[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
  pub struct ControlPick { pub cloud: u64 /* persistent id */, pub at: PickRef, pub sigma: f64 }
  #[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
  pub struct ControlPoint {
      pub name: String,
      pub surveyed: [f64; 3],
      #[serde(default)]
      pub pick: Option<ControlPick>,
      pub enabled: bool,
  }
  pub struct GeorefSession {
      pub points: Vec<ControlPoint>,
      pub selected: Option<usize>,
      pub options: PairOptions,
      /// The EPSG field's text (Task 4).
      pub epsg: String,
  }
  impl GeorefSession {
      /// Empty rows, Keep vertical on, Estimate scale off (Task 4 loads the record).
      pub fn new(scene: &Scene) -> GeorefSession;
      /// Appends `CP<nn>` at (0, 0, 0), enabled, unpicked.
      pub fn add_point(&mut self);
      /// Appends the parsed rows; nothing on error. Returns the count.
      pub fn import(&mut self, text: &str) -> Result<usize, String>;
      /// The first enabled unpicked row, while no row is selected.
      pub fn awaiting(&self) -> Option<usize>;
      /// Stores the pick on the selected row, else the awaited one; clears
      /// the selection. Returns the row index.
      pub fn pick(&mut self, scene: &Scene, point: &PointRef) -> Result<usize, String>;
      pub fn remove(&mut self, index: usize);
  }
  /// The pick's world point under its cloud's current transform; None when
  /// unpicked or the cloud is not open.
  pub fn picked_world(scene: &Scene, point: &ControlPoint) -> Option<[f64; 3]>;
  /// One mark per picked row on a shown cloud: number = row + 1, `MUTED`
  /// when disabled, `SKY` when selected, else `PAIR_COLOURS[row % len]`; no label.
  pub fn marks(scene: &Scene, points: &[ControlPoint], selected: Option<usize>) -> Vec<PickMark>;
  /// name, X, Y, Z per line (spec 10).
  pub fn parse_control_points(text: &str) -> Result<Vec<(String, [f64; 3])>, String>;
  ```
- CSV rule: skip blank lines; a line's separator is `;` if it holds one, else
  tab, else `,`, else runs of spaces; fields are trimmed; with `;` or tab
  separators a `,` inside a number is a decimal comma. The first non-blank
  line is a header when its X field does not parse. Fewer than 4 fields or a
  number that does not parse → `Not imported: line N needs a name, X, Y and Z.`
  (1-based file line). Extra fields are ignored.
- `CirrusApp` methods in georef_panel.rs: `start_georef`, `control_points_ui`,
  `georef_pick(hit: Option<PickHit>)` (status message as in Global
  Constraints, sigma in mm via `registration::mm`), `georef_hint() -> String`,
  `import_control_points(path: &Path)` (reads the file, `edit_tool.message`
  carries the result). Name and X/Y/Z cells are editable: `TextEdit` for the
  name, `DragValue::new(..).speed(0.0).fixed_decimals(3)` for coordinates. A
  number click selects the row (again deselects); each row has an enable
  checkbox (`Use CP01`) and a trash button (`Remove point`).
- Esc in the tool: deselects the row, else leaves to Navigate. The session
  is kept when the tool is left, as Align by pairs keeps its session.

- [ ] **Step 1: Write the failing tests**
  - georef.rs `csv_import_variants` (Review Focus): each of
    `"name,X,Y,Z\nCP01,1.5,2,3\n"`, `"CP01;1,5;2;3\r\n\r\n"`,
    `"CP01\t1,5\t2\t3"`, `"CP01   1.5  2 3"` parses to
    `[("CP01", [1.5, 2.0, 3.0])]`; `"a,b,c,d\nCP01,1,2\n"` → `Err` containing
    `line 2`; `GeorefSession::import` of that leaves `points` empty.
  - georef.rs `picks_fill_the_awaited_then_the_selected_row`: two_cloud_scene,
    three `add_point`s → names `CP01..CP03`, `awaiting() == Some(0)`; a pick on
    cloud 1 fills row 0 and its `cloud` is cloud 1's persistent id;
    `awaiting() == Some(1)`; `selected = Some(0)`, pick on cloud 2 replaces
    row 0's pick and clears `selected`; with all three picked and none
    selected, `pick` → `Err("Select a point to re-pick it")`; with no rows →
    `Err("Add a point first")`.
  - georef.rs `marks_number_and_colour_picked_rows`: rows 0 and 2 picked,
    row 2 disabled, row 0 selected → two marks numbered 1 and 3, colours
    `SKY` and `MUTED`; `picked_world` returns the world point the pick was
    made at within 1e-9.
  - georef_panel.rs (kittest) `control_points_panel_follows_the_tool`:
    choose `Georeference` from the Tools menu → a `Control points` tab
    floats; `+ Point` twice → labels `CP01`, `CP02`; Esc (no row selected)
    → the tab is gone and `app.georef` is still `Some`.
- [ ] **Step 2: Run** `cargo test -p cirrus-app -- georef` — expected FAIL (no module).
- [ ] **Step 3: Implement** per Interfaces; fix the `match self.tool` /
  `Tool` lists the compiler names.
- [ ] **Step 4: Run** the gate — expected PASS.
- [ ] **Step 5: Commit** `feat: pick control points for the georeference` (PROGRESS row 1).

### Task 2: Live solve

**Files:**
- Modify: `crates/cirrus-app/src/georef.rs` (`pairs`, `solve`)
- Modify: `crates/cirrus-app/src/app/georef_panel.rs` (Residual column,
  options row, RMS line)

**Interfaces:**
- Produces:
  ```rust
  impl GeorefSession {
      /// (row index, pair) for each enabled row picked on an open cloud, in row order.
      pub fn pairs(&self, scene: &Scene) -> Vec<(usize, Pair)>;
      /// `Pick at least 3 points.` below three pairs, else `solve_pairs(.., self.options)`.
      pub fn solve(&self, scene: &Scene) -> Result<PairSolve, String>;
  }
  ```
- Panel: Residual is `off` for a disabled row, empty for a row not in the
  solve, `4.1 mm` (`registration::mm`) for solved row j, in `theme::ERROR`
  with hover `Check this point` when `flagged[j]`. Under the rows:
  `Keep vertical` and `Estimate scale` checkboxes bound to `options`, with
  the implied tilt and scale beside them as Pairs shows them, and
  `RMS 5.2 mm` on the right; a solve error from three pairs on is shown in
  `theme::WARNING` instead. Recomputed every frame, as the Pairs panel does.

- [ ] **Step 1: Write the failing tests** (georef.rs)
  - `solve_recovers_a_known_similarity`: S = rotation 30° about Z, scale 1,
    translation (512 000, 4 381 000, 40); four rows picked on two_cloud_scene's
    clouds at world p_i (not collinear, spread over both clouds), surveyed
    `S.apply(p_i)` → `solve` transform equals S (rotation within 1e-9,
    translation within 1e-6), `rmse < 1e-6`.
  - `disabled_rows_leave_the_solve`: disable one of four → `pairs` lists
    rows 0, 2, 3; disable two → `Err("Pick at least 3 points.")`.
  - `rows_on_a_closed_cloud_leave_the_solve` (Review Focus): remove the
    cloud holding one pick → `pairs` skips that row, `marks` has no mark for
    it, `picked_world` is None, and the panel draws (kittest frame with no
    panic) showing `—` in its Picked cell.
- [ ] **Step 2: Run** `cargo test -p cirrus-app -- georef` — expected FAIL.
- [ ] **Step 3: Implement** per Interfaces.
- [ ] **Step 4: Run** the gate — expected PASS.
- [ ] **Step 5: Commit** `feat: solve the georeference live` (PROGRESS row 2, row 1 Commit cell).

### Task 3: Apply to all clouds with undo and history

**Files:**
- Modify: `crates/cirrus-app/src/transform_steps.rs` (`StepSource::Georeference`,
  label `Georeference`)
- Modify: `crates/cirrus-app/src/georef.rs` (`apply`)
- Modify: `crates/cirrus-app/src/app/georef_panel.rs` (footer)

**Interfaces:**
- Consumes: `register_tool::moved`, `Scene::{preview_transforms, commit_preview_as, fit_all}`.
- Produces:
  ```rust
  impl GeorefSession {
      /// Moves every open cloud by the solve as one undo command with one
      /// `Georeference` history step each (rms = the solve's RMSE). Returns
      /// the number of clouds moved.
      pub fn apply(&self, scene: &mut Scene) -> Result<usize, String>;
  }
  ```
- Footer: `Cancel` (drops the session, tool to Navigate) and the primary
  `Apply to N clouds`, enabled when the solve is Ok and
  `unresolved_clouds` is empty; disabled hovers: the solve's error, or
  `Open or relink <first unresolved name> first`. After Apply: status
  `Georeferenced N clouds. Ctrl Z undoes it.`, `scene.fit_all(self.viewport)`,
  and the session restarts with `GeorefSession::new` (Task 4 makes that
  reload the record).

- [ ] **Step 1: Write the failing tests**
  - georef.rs `apply_moves_every_cloud_in_one_undo_step` (Review Focus):
    the Task 2 setup; `apply` → `Ok(2)`; for each cloud a local point's world
    position equals `S.apply(old world)` within 1e-6; each pick's
    `picked_world` is within 1e-6 of its surveyed point; `history.undo_len()`
    grew by 1; each cloud's last step label is `Georeference` with
    `rms == Some(rmse)`; `undo()` → both transforms back exactly, the
    `Georeference` steps gone.
  - georef_panel.rs (kittest) `apply_waits_for_unresolved_clouds` (Review
    Focus): push a `CloudDto` named `Scan 9` into `unresolved_clouds`, three
    solvable rows → `Apply to 2 clouds` is disabled with hover
    `Open or relink Scan 9 first`; clear it → click Apply → message
    `Georeferenced 2 clouds. Ctrl Z undoes it.`
- [ ] **Step 2: Run** `cargo test -p cirrus-app -- georef apply_waits` — expected FAIL.
- [ ] **Step 3: Implement** per Interfaces.
- [ ] **Step 4: Run** the gate — expected PASS.
- [ ] **Step 5: Commit** `feat: georeference every cloud as one undo step` (PROGRESS row 3, row 2 Commit cell).

### Task 4: Record, scene file and EPSG

**Files:**
- Modify: `crates/cirrus-app/src/georef.rs` (`GeorefRecord`, `record`,
  `apply` stores it, `new` loads it)
- Modify: `crates/cirrus-app/src/scene.rs` (`Scene.georeference:
  Option<GeorefRecord>`, `Scene.crs: Option<u32>`; `set_georeference`,
  `set_crs`; every `Scene { .. }` literal the compiler names, in scene.rs,
  app.rs, states.rs, scene_file.rs, test_support.rs, view_cube.rs)
- Modify: `crates/cirrus-app/src/scene_file.rs` (`SceneFileV1.georeference`,
  `SceneFileV1.crs`, both `#[serde(default)]`; `snapshot` and
  `scene_from_file` copy them)
- Modify: `crates/cirrus-app/src/app/georef_panel.rs` (EPSG row)

**Interfaces:**
- Produces:
  ```rust
  #[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
  pub struct Residual { pub picked: [f64; 3] /* world, before Apply */, pub error: f64 /* m */ }
  #[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
  pub struct GeorefRecord {
      /// Unix seconds, UTC.
      pub created: i64,
      pub software: String,
      pub points: Vec<ControlPoint>,
      pub options: PairOptions,
      pub transform: Similarity,
      pub rms: f64,
      /// One per point; None when the point was not in the solve.
      pub residuals: Vec<Option<Residual>>,
  }
  impl GeorefSession {
      /// What Apply stores now (created = now, software = CARGO_PKG_VERSION).
      pub fn record(&self, scene: &Scene) -> Result<GeorefRecord, String>;
  }
  impl Scene {
      /// Replaces the record (one per scene); outside undo, as registrations.
      pub fn set_georeference(&mut self, record: GeorefRecord);
      /// Marks dirty only on change.
      pub fn set_crs(&mut self, crs: Option<u32>);
  }
  ```
- `GeorefSession::new` takes `points` and `options` from
  `scene.georeference` when present, and `epsg` = the code as text or empty.
  `apply` calls `record` before moving the clouds, then `set_georeference`.
- EPSG row: label `EPSG`, a 80 px `TextEdit` on `epsg`; on change, empty →
  `set_crs(None)`, a `u32` above 0 → `set_crs(Some(code))`, anything else
  leaves `crs` as it is and shows the field in `theme::ERROR` with hover
  `EPSG codes are whole numbers above 0`. The code is scene data, written as
  typed, not held until Apply (Rulings).

- [ ] **Step 1: Write the failing tests**
  - georef.rs `apply_stores_the_record`: after the Task 3 apply,
    `scene.georeference` holds 4 points, the options, the transform S, rms,
    and `residuals[i].picked` = the pre-apply world point; a row left
    unpicked has `None`.
  - georef.rs `reopening_resolves_the_rest` (Review Focus): after apply,
    `GeorefSession::new(&scene)` has the same rows and its `solve` has
    `rmse < 1e-6` and a near-identity transform; after `scene.undo()`, the
    new session's solve is S again and `scene.georeference` is still `Some`.
  - scene_file.rs `georeference_and_crs_round_trip`: a scene with a record
    and `crs = Some(25829)` → `snapshot` → JSON → `scene_from_file` gives both
    back; the JSON with both keys removed opens with `None` and `None`.
  - georef_panel.rs (kittest) `epsg_field_sets_the_crs`: type `25829` →
    `scene.crs == Some(25829)`; type `abc` → still `Some(25829)`; clear →
    `None`.
- [ ] **Step 2: Run** `cargo test -p cirrus-app -- georef georeference_and_crs epsg_field` — expected FAIL.
- [ ] **Step 3: Implement** per Interfaces.
- [ ] **Step 4: Run** the gate — expected PASS.
- [ ] **Step 5: Commit** `feat: keep the georeference and EPSG code in the scene` (PROGRESS row 4, row 3 Commit cell).

### Task 5: Results row, report and EPSG in DXF and reports

**Files:**
- Modify: `crates/cirrus-app/src/report.rs` (`crs_row`)
- Modify: `crates/cirrus-app/src/registration.rs` (`numbered`, `series`,
  `chart` become `pub(crate)`)
- Modify: `crates/cirrus-app/src/georef.rs` (`charts`, `report`)
- Modify: `crates/cirrus-app/src/app/results_panel.rs` (`ResultRow::Georeference`
  in `result_rows` by `created`, `row_text`, click, context menu; empty
  text `Registrations, sections and the georeference appear here.`)
- Modify: `crates/cirrus-app/src/app/charts_window.rs` (`shown_charts` arm)
- Modify: `crates/cirrus-app/src/app.rs` (`DialogKind::GeorefReport`, a
  `Report folder` folder picker, stale-listed; record marks while the row is
  selected and the tool is not Georeference)
- Modify: `crates/cirrus-app/src/app/export_dialog.rs`
  (`save_georef_report(folder)`; `save_registration_report` extends the
  report's metadata with `crs_row(self.scene.crs)`)
- Modify: `crates/cirrus-app/src/section_job.rs` (`SectionExport.crs:
  Option<u32>`; DXF comment `CRS: EPSG:<code>` after `Frame: `;
  `section_report(.., crs: Option<u32>)` adds the row after `Frame`)
- Modify: `crates/cirrus-app/src/app/section_output.rs` (`crs:
  self.scene.crs` in `SectionExport` and its `OrthoRequest`s)
- Modify: `crates/cirrus-app/src/ortho.rs` (`OrthoRequest.crs: Option<u32>`;
  `ortho_report` adds the row after `Frame`), `crates/cirrus-app/src/app/ortho_export.rs`
  (`crs: self.scene.crs`)

**Interfaces:**
- Produces:
  ```rust
  // report.rs
  /// `("CRS", "EPSG:25829")`, or None without a code.
  pub fn crs_row(crs: Option<u32>) -> Option<(String, String)>;
  // georef.rs
  /// "Residual per point": one `Kind::Points` series, x = row number, y = mm.
  pub fn charts(record: &GeorefRecord) -> Vec<Chart>;
  /// Title `Georeference`; metadata Date (as registration), Software, CRS,
  /// Keep vertical, Estimate scale (`yes`/`no`), RMS (`5.2 mm`); blocks: a
  /// `## Transform` text (scale 6 decimals, rotation quaternion 9 decimals,
  /// translation 3 decimals, m), the `control_points` table, the charts.
  pub fn report(record: &GeorefRecord, crs: Option<u32>) -> OperationReport;
  // results_panel.rs
  pub(crate) enum ResultRow { Registration(u64), Section(u64), Georeference }
  ```
- Results row click selects the row (Ctrl/Shift extends as for the other
  kinds); while it is selected and the tool is not Georeference, the
  viewport shows `georef::marks(scene, &record.points, None)`. Context menu:
  `Show chart` (sets `results_selected = vec![row]`, `charts = Some(String::new())`),
  `Export report…` (`DialogKind::GeorefReport`). No Rename, no Remove.
- `control_points` rows: name as `Cell::Text`, numbers as `Cell::Num`,
  picked X Y Z and residual empty text for a point not in the solve,
  `enabled` as `yes`/`no`.

- [ ] **Step 1: Write the failing tests**
  - report.rs `crs_row_names_the_code`: `crs_row(Some(25829))` ==
    `Some(("CRS", "EPSG:25829"))`; `crs_row(None)` is None.
  - georef.rs `report_lists_points_and_chart`: the Task 4 record with
    `Some(25829)` → metadata holds `("CRS", "EPSG:25829")` and `RMS`; table
    `control_points` has 5 rows (one unpicked) and the spec's 9 columns; one
    chart titled `Residual per point` with 4 points; `report.write` into a
    temp dir creates `report.md` and `control_points.csv`.
  - results_panel.rs (kittest) `georeference_row_and_menu`: a scene with a
    record of 4 solved points created between two registrations, crs
    25829 → the rows read `#2` `Georeference · 4 points · EPSG:25829` with
    `RMS 0.0 mm`; its context menu has `Show chart` and `Export report…`
    and no `Remove`; `Show chart` opens the Charts tab with
    `Residual per point`; clicking the row makes `pair_marks` hold 4 marks.
  - section_job.rs `export_writes_dxf_and_report` (extend): with
    `crs: Some(25829)` the DXF holds a `999` comment `CRS: EPSG:25829` and
    the report metadata row `CRS`; with `None`, neither.
  - ortho.rs `ortho_report_states_the_crs`: `request(..)` with
    `crs: Some(25829)` → `ortho_report` metadata holds
    `("CRS", "EPSG:25829")` right after `Frame`.
- [ ] **Step 2: Run** `cargo test -p cirrus-app -- crs_row report_lists georeference_row export_writes_dxf ortho_report_states` — expected FAIL.
- [ ] **Step 3: Implement** per Interfaces; existing `SectionExport` and
  `OrthoRequest` literals in tests take `crs: None`.
- [ ] **Step 4: Run** the gate — expected PASS.
- [ ] **Step 5: Commit** `feat: list the georeference in Results and state the EPSG code in outputs` (PROGRESS row 5, row 4 Commit cell).

### Task 6: Design system, manual and snapshots

**Files:**
- Modify: `docs/design/design-system.md` (§5 icon map: Georeference
  `MAP_PIN_AREA`, Shift R; §7 Tools menu: Georeference after Fine align
  (ICP); §9 tool states: Georeference row (tool icon, name, hint; control-point
  markers numbered as pair markers); §15 Registration: Georeference
  paragraph (Control points panel, Apply to every cloud, history step
  `Georeference`, EPSG); §16 dock: Control points panel (contextual,
  floating, not saved in the layout), Results Georeference row, Register
  group members)
- Modify: `docs/design/divergences.md` (row D-134, "Georeference": control
  picks may sit on any cloud, so each stores its cloud id beside the
  `PickRef`; the EPSG field writes the scene as typed, outside Apply and
  undo; Import CSV appends rows; the record stays after Ctrl Z; the LAS
  processing report and world files carry no CRS; ruling `revise design
  (agent, owner to confirm)`)
- Create: `docs/site/src/registration/georeference.md` (control points,
  CSV formats with an example, picking, Keep vertical and Estimate scale,
  Apply to every cloud and undo, EPSG and where it appears, report); add it
  to `docs/site/src/SUMMARY.md` after `Undo and revert`
- Modify: `docs/site/src/results.md` (Georeference row and its menu),
  `docs/site/src/tools/section.md` and `docs/site/src/tools/export.md` (the
  `CRS` line in DXF comments and reports)
- Modify: `docs/README.md` (plan 12 row), `docs/plans/done/round-06/PROGRESS.md`
- Test: in-crate ignored snapshot `control_points_panel` in
  `crates/cirrus-app/src/app/georef_panel.rs` (two_cloud_scene, 4 rows, 3
  picked and solved, row 4 awaited, EPSG 25829); refresh `results_panel`
  (add a georeference record to its scene) and `rail_groups` if the Register
  flyout shows; PNGs in `crates/cirrus-app/tests/snapshots/`, copied to
  `docs/site/src/images/`

- [ ] **Step 1: Add** the `control_points_panel` snapshot test (ignored,
  `failed_pixel_count_threshold(300)` as `snapshot_results_panel`) and the
  georeference record in `snapshot_results_panel`.
- [ ] **Step 2: Refresh** `UPDATE_SNAPSHOTS=1 cargo test -p cirrus-app -- --ignored control_points_panel results_panel rail_groups`
  and inspect the PNGs (panel columns as the spec's sketch, `RMS` line,
  `EPSG` field, footer `Apply to 2 clouds`; Results shows the Georeference
  row with its metric).
- [ ] **Step 3: Edit** the docs.
- [ ] **Step 4: Gate** — expected PASS; then `cargo test --workspace -- --ignored`
  (known failures only, as listed under Plan 11).
- [ ] **Step 5: Commit** `docs: describe the georeference` (PROGRESS row 6, row 5 Commit cell); then a final docs commit fills row 6.
- [ ] **Owner, real app:** import a surveyor's control list, pick 4+ targets
  on two TLS clouds, Apply, check the residuals against the survey, orbit at
  national coordinates (no jitter at mm zoom), Ctrl Z and redo; set EPSG,
  export a section DXF and an orthophoto and find `CRS: EPSG:<code>` in the
  DXF and both reports.

## Rulings

- Ruling: each control point stores its cloud's persistent id beside the `PickRef` (`ControlPick { cloud, at, sigma }`) — spec 11 lists only a `PickRef`, but control points may be picked on any cloud and a `PickRef` names no cloud — a record field the spec does not list.
- Ruling: the survey side of each pair has sigma 0 — Cirrus has no survey precision to read, and the flag rule then judges by pick precision alone — a precise pick against a poor survey point is flagged a little early.
- Ruling: fewer than 3 points are refused in `georef` with `Pick at least 3 points.` before the solver — the solver's message says "pairs" — none.
- Ruling: Apply moves every open cloud, hidden ones included, and is disabled while a saved cloud is not open — the spec's anti-goal forbids moving some clouds and not others — a missing cloud blocks the georeference until it is relinked or removed.
- Ruling: the record is set outside undo, as registration records are — spec decision 19; Ctrl Z moves the clouds back and the record stays — the Results row then describes a transform the clouds no longer carry, and reopening the tool re-solves (Review Focus).
- Ruling: the EPSG field writes `Scene.crs` as typed, outside Apply and undo — data already in national coordinates needs a code without control points — Cancel does not revert a typed code.
- Ruling: Import CSV appends rows and does not merge by name — surveyors hand over one list — importing twice duplicates rows (trash removes them).
- Ruling: CSV `;` or tab lines read `,` inside numbers as a decimal comma — European survey exports — a `;` file using `,` as a thousands separator misreads (none seen).
- Ruling: the CRS reaches section DXF comments, section reports, ortho reports, registration reports and the georeference report through `report::crs_row`; the LAS processing report (Markdown text, not an `OperationReport`) and world files carry none — world files have no CRS field and `.prj` needs WKT (spec decision 23) — a GIS user sets the CRS by hand on import.
- Ruling: Show chart for the georeference row reuses plan 10's `shown_charts` with a `ResultRow::Georeference` arm — one charts path — none.
- Ruling: the session survives leaving the tool, as Align by pairs does, and Cancel drops it — matches the Register group — none.
- Ruling: the Commit cell of task N is filled in task N+1's commit, task 6's in a final docs commit — a commit cannot hold its own SHA — none.
