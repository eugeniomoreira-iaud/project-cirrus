# Plan 03 — Operation report and registration records Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** A shared operation report (Markdown, SVG charts written as text, CSV tables) with registration as its first adopter, a registration record saved in the scene file, and the hooks that read it: the processing report's "Registered to …" line, the Inspector's Registration section and its "Export report…" entry point.

**Architecture:** `report.rs` holds plain data (`Chart`, `Table`, `OperationReport`) and turns it into files; it knows nothing about registration. `registration.rs` holds `RegistrationRecord`, one serde type used both in memory (`Scene::registrations`) and in the scene JSON, embedding the engine's `Setup` and `Refinement` unchanged, and builds the registration report and its charts from a record alone. The Register tool (plan 04) creates records and draws the same `Chart` values with `egui_plot`; this plan only reads them.

**Tech Stack:** Rust; `serde`, `serde_json` (with `float_roundtrip`), glam f64, egui 0.33 and `egui_kittest` for the one UI test. No new dependencies (`egui_plot` arrives in plan 04).

**Spec:** [registration-design.md](../../../specs/done/round-05/registration-design.md) goal 8, §7.4 (Inspector Registration section), §9.1 last two table rows (processing report), §9.2–9.3 (scene file, record), §10 (report, charts, CSV), §12 "Scene file" and "Report" test lines. Engine types: `crates/cirrus-core/src/register/` (plan 02). Repo rules: [AGENTS.md](../../../../AGENTS.md).

## Decisions for the owner

Calls made while writing; each is the simplest reading of the spec.

- **Record in the app.** `RegistrationRecord` lives in `cirrus-app` (it names clouds, transforms and source identities) and embeds `register::Setup` (region, pairs with σ, pair solve, parameters and seed) and `Option<Refinement>` (log, sampling, both qualities with histograms, σ, condition, scale report, warnings, timings, levels with stop reasons) as they are. Nothing in §9.3 is copied into a second shape.
- **Skip refine.** `refinement: None` when the user skipped Refine. Its report has the Pairs chart, the pair rows of the summary and no iteration, histogram or sampling tables.
- **Picks.** Stored per pair as `[moving, target]` `PickRef { node, record, local }`; the cloud ID and source identity live once in each `RecordCloud`, not per pick.
- **Record clouds** store ID, name, octree path, source files, source identity, point count, offset and transform at solve, so the report regenerates with no cloud open. Paths are kept as they were at solve time (not relocated with the scene); they are history.
- **Dates.** `created` is Unix seconds (UTC). A 10-line civil-date conversion replaces a date crate.
- **Current and moved.** "Not current" and "moved after" compare transforms with translation, pivot and scale exactly and the quaternion within 1e-12, because reopening a scene normalises the quaternion (`restore_cloud`) and would otherwise mark every record "not current".
- **Removed clouds.** Records whose moving cloud is gone are dropped when the scene is snapshotted for saving, which also covers a discarded missing cloud; `remove_cloud` is untouched. "Target removed" is derived when the target ID is not open.
- **Reference cloud** (`reference: Option<u64>`) stays in plan 04, as plan 01 decided; this plan adds `registrations` only.
- **Record IDs** are the largest existing ID plus 1, counted before a new run replaces the moving cloud's record (spec 7.2.1: one record per moving cloud). An unapplied record (ID 0, plan 04's Review export) prints "not applied yet".
- **Report folder.** The report is written into the folder the user picks. A non-empty folder is refused with a message instead of a confirmation dialog, as the export dialog refuses existing files today.
- **Overlap chart** plots overlap % only. Correspondence counts need a second unit, which one y axis cannot show; `egui_plot` has no second data axis, and screen and file must agree. The counts are in `iterations.csv`.
- **Scale chart** draws the scale bound only when it was hit. At ±2 % the bound would flatten a ±2σ band of about 0.04 %. The bound is stated in the parameters table either way.
- **Numbers.** CSV: Rust `{}` (shortest round trip, full precision). Markdown: 7 significant digits, trailing zeros trimmed, integers whole. `summary.csv` uses natural units per row (mm, %, deg, 1) in its `unit` column, as the Review table does; the other CSVs use SI units in their column names.
- **Extra tables.** The parameters table is a Table, so §10.1 writes it as a sixth CSV, `parameters.csv`. Timings are a text list. `iterations.csv` keeps the §10.4 header exactly; when scale is estimated, the finest level's scaled run follows its fixed run with the same level number.
- **World matrix** in the report maps the moving cloud's source coordinates (the original file's) to world coordinates, offset included, so it can be applied to the source file elsewhere.
- **Inspector Registration section (§7.4) is in this plan**, because its "Export report…" link is the only file-writing entry point for a saved record. Review's "Export report…" and the chart window are plan 04 and call the same functions.
- **Charts** are built from `(&Setup, Option<&Refinement>)`, not from a record, so plan 04 can show them before Apply.
- **Chart series colours** are the Okabe–Ito blue, vermillion and bluish green (colour-blind safe), added to the design system's data colour table.
- **Plane tolerance unit.** The processing report always prints `(cloud-local source units)` after the tolerance, the Clip box's wording. This fixes the plan 01 parked item without passing the cloud scale down.
- **Not picked up:** plan 02's parked "refuse a non-positive start scale before the I/O" is engine work, not part of the report.
- **Citations** (spec "verify" settled against Crossref): Chen and Medioni, ICRA 1991, pp. 2724–2729; Chetverikov et al., ICPR 2002, vol. 3, pp. 545–548.

## Global Constraints

- New files: `crates/cirrus-app/src/report.rs`, `crates/cirrus-app/src/registration.rs` (`pub mod report; pub mod registration;` in `lib.rs`). Unit tests in each file; the SVG snapshot at `crates/cirrus-app/tests/snapshots/report_chart.svg`.
- Scene file stays at version 4 (plan 01). `SceneFileV1.registrations: Vec<RegistrationRecord>` with `#[serde(default)]`; versions 1 to 3 open with none.
- `OperationReport::write(folder)` creates `report.md`, `chart-{n}-{slug}.svg` (n from 1 in order of appearance, slug = lowercase ASCII alphanumerics, other runs → `-`), `{name}.csv` per table, and refuses a non-empty folder.
- SVG: `viewBox="0 0 640 360"`, white background, `font-family="Inter, system-ui, sans-serif"`; title 14 px weight 600 `#1F2328` at (16, 24); legend at y 44 from x 64; plot area x 64–624, y 56–304; grid `#E4E7EB`, frame `#C9CED6`; tick labels 11 px `#4B535C` (x centred at y 320, y end-anchored at x 58); axis labels 12 px `#3D444C` (x centred at y 346, y rotated −90° at x 18); series colours `#0072B2`, `#D55E00`, `#009E73` by index; lines 1.5 px, dashed `stroke-dasharray="6 4"`, points r 3; markers `#8A939E` 1 px `stroke-dasharray="2 3"`; band = first series colour at `fill-opacity="0.15"`; coordinates `{:.1}`; text XML-escaped; no scripts, no `href`.
- Axes: ticks at 1-2-5 steps, about 5 per axis; range snapped outward to the step; tick decimals `max(0, −⌊log10 step⌋)`; `−0` prints `0`.
- CSV: comma separated, `.` decimals, header row, UTF-8, `\n` line ends, numbers via `{}`, text quoted (RFC 4180) when it holds `,`, `"` or a line break.
- Markdown table only up to 30 rows; above, ``{n} rows: see `{name}.csv`.``
- `{mm}` = metres × 1000 with one decimal (the engine's copy rule).
- Copy (exact):
  - Report title `Registration — {moving} to {target}`; metadata `- Date: {d} {HH:MM} UTC`, `- Software: Cirrus {software}`, `- Record: #{id}` (`not applied yet` for ID 0), `- Seed: {seed} ({register::PRNG})`.
  - `Applied: refined result.` · `Applied: pair result.` · `Refine was skipped; the pair result was applied.`
  - `Refine passed the never-worse check: score {mm} mm to {mm} mm, pair RMSE {mm} mm to {mm} mm (allowed {mm} mm).` · `Refine did not pass the never-worse check: score {mm} mm to {mm} mm, pair RMSE {mm} mm to {mm} mm (allowed {mm} mm). The pair result was kept.` (allowed = `max(pair RMSE of the pair result, pair_slack)`)
  - Reproducibility: `Registration uses no randomness except the bootstrap generator, whose seed is above, and its parallel sums run over fixed chunks in a fixed order, so results are bit-identical across runs and thread counts on one machine. Re-running with these inputs and parameters gives the same transform.`
  - Metric `score {mm} mm` (applied result) or `pair RMSE {mm} mm` (no refine). Inspector headline `Aligned to {target} · {d} · {metric} · scale {s:.4}`, plus ` ± {σ:.4}` when the applied result estimated scale. Notes: `Not current: the transform changed since` · `{target} moved after this alignment` · `{target} was removed after this alignment`. Link `Export report…`.
  - Processing report: `- Registered to {target}, {metric}, see registration report #{id}` · `plane, tolerance {t:.3} (cloud-local source units)`.
  - Folder refusal `{folder} is not empty. Choose an empty folder.`, shown as `Report not saved: {error}`.
- Gate per AGENTS.md: `cargo fmt --all --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace`. Update the plan's PROGRESS row in each task commit (SHAs in a final docs commit, as plans 01 and 02 did).

## Review Focus

- A record saved and reopened must still read as current, although reopening normalises the quaternion — `reloaded_transform_stays_current` (Task 2).
- A chart with no points, one point or a constant series (one iteration, a scale that never moved) must give finite axes and an SVG without `NaN` — `degenerate_charts_stay_finite` (Task 1).
- An existing report folder must never be overwritten or mixed with older files — `write_refuses_a_non_empty_folder` (Task 1), `registration_report_command_writes_and_refuses` (Task 4).
- Cloud names with `<`, `&`, `"`, `,` or `|` must not break the SVG, the CSV or the Markdown tables — `escapes_names_in_svg_csv_and_markdown` (Task 1).
- A scene whose moving cloud is missing on disk must keep its record, and one whose moving cloud was closed must save without it and still validate — `snapshot_keeps_missing_and_drops_closed_moving_clouds` (Task 2).

---

### Task 1: The operation report

**Files:**
- Create: `crates/cirrus-app/src/report.rs`, `crates/cirrus-app/tests/snapshots/report_chart.svg`
- Modify: `crates/cirrus-app/src/lib.rs`, `docs/design/design-system.md` (data colour table: rows `Chart series 1 | #0072B2`, `Chart series 2 | #D55E00`, `Chart series 3 | #009E73`, use "Report and chart window series, by order.")

**Interfaces:**
- Produces (`crate::report`):
  - `pub const SERIES_COLOURS: [[u8; 3]; 3]` (the three hex values above).
  - `#[derive(Clone, Copy, Debug, PartialEq)] pub enum Kind { Line, Dashed, Step /* holds each y until the next x */, Points }`
  - `#[derive(Clone, Debug, PartialEq)] pub struct Series { pub name: String, pub kind: Kind, pub points: Vec<[f64; 2]> }`
  - `#[derive(Clone, Debug, PartialEq)] pub struct Chart { pub title: String, pub x_label: String, pub y_label: String, pub series: Vec<Series>, pub markers: Option<(String, Vec<f64>)> /* vertical lines, one legend entry */, pub band: Option<(String, [f64; 2])> /* horizontal band low..high */, pub y_from_zero: bool }`
  - `#[derive(Clone, Copy, Debug, PartialEq)] pub struct Axis { pub min: f64, pub max: f64, pub step: f64 }`
  - `impl Chart { pub fn axes(&self) -> (Axis, Axis); pub fn svg(&self) -> String }` — x from series points and markers, y from series points and the band (and 0 when `y_from_zero`); no data → `[0, 1]`; equal ends padded by `±|v|·0.01` (±1 at 0); plan 04 sets `egui_plot` bounds from `axes()`.
  - `#[derive(Clone, Debug, PartialEq)] pub enum Cell { Num(f64), Text(String) }`
  - `#[derive(Clone, Debug, PartialEq)] pub struct Table { pub title: String, pub name: String /* CSV stem */, pub columns: Vec<String> /* units in names: rmse_m */, pub rows: Vec<Vec<Cell>> }` with `pub fn csv(&self) -> String`.
  - `#[derive(Clone, Debug, PartialEq)] pub enum Block { Text(String) /* raw Markdown, headings included */, Table(Table), Chart(Chart) }`
  - `#[derive(Clone, Debug, PartialEq)] pub struct OperationReport { pub title: String, pub metadata: Vec<(String, String)>, pub blocks: Vec<Block> }` with `pub fn files(&self) -> Vec<(String, String)>` (`report.md` first, then charts, then CSVs, in block order) and `pub fn write(&self, folder: &Path) -> Result<(), String>` (`create_dir_all`, refuse when any entry exists, then write `files()`).
  - Markdown: `# {title}`, blank line, `- {label}: {value}` per metadata entry, then blocks separated by blank lines. Table: `**{title}**`, then the table (`|` in text escaped as `\|`) and ``Data: `{name}.csv`.``, or above 30 rows only the pointer. Chart: `![{title}](chart-{n}-{slug}.svg)`.
  - `fn short(v: f64) -> String` (private): Markdown numbers per Decisions.

- [ ] **Step 1: Write failing tests** (unit, in `report.rs`):
  - `axes_snap_to_1_2_5_steps` — the snapshot chart below: `axes() == (Axis { min: 0.0, max: 8.0, step: 2.0 }, Axis { min: 0.0, max: 20.0, step: 5.0 })`.
  - `chart_svg_matches_snapshot` — chart "Convergence", x "Iteration", y "RMSE (mm)", Line "RMSE" `(1, 9.3) (2, 6.1) (3, 4.0) (4, 3.2) (5, 3.1) (6, 2.0) (7, 1.9)`, Dashed "Threshold" `(1, 20) (2, 15) (3, 11) (4, 8) (5, 8) (6, 6) (7, 6)`, markers `("Level start", [1, 5])`, `y_from_zero`: `svg()` equals `tests/snapshots/report_chart.svg` (read at run time from `CARGO_MANIFEST_DIR`; with `UPDATE_SNAPSHOTS` set, write it first, as `egui_kittest` does); it starts with `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 640 360"`, contains `Inter, system-ui, sans-serif`, `stroke-dasharray="6 4"`, `#0072B2`, `>20<`, and no `<script` or `href`.
  - `degenerate_charts_stay_finite` — no series: both axes `{0, 1, 0.2}` within 1e-12; one point `(1, 5)`: finite axes with `min < max`; constant y `1.0127` over x 1–3, `y_from_zero` false: y axis `{1.0, 1.025, 0.005}` within 1e-12; none of the three SVGs contains `NaN` or `inf`.
  - `escapes_names_in_svg_csv_and_markdown` — title `A<B & "C"`: SVG contains `A&lt;B &amp; &quot;C&quot;` and not `A<B`; text cell `a,"b"` → CSV field `"a,""b"""`; text cell `x|y` → Markdown `x\|y`.
  - `csv_keeps_full_precision` — columns `a_m,b`; `Num(0.1 + 0.2)`, `Num(3.0)` → `a_m,b\n0.30000000000000004,3\n`.
  - `markdown_numbers_use_7_significant_digits` — `short`: `6.123456789 → "6.123457"`, `1.0127 → "1.0127"`, `0.00012345678 → "0.0001234568"`, `42.0 → "42"`, `-0.0 → "0"`, `1234.56789 → "1234.568"`.
  - `tables_over_30_rows_point_to_their_csv` — 30 rows give a Markdown table of 30 body rows; 31 rows give ``31 rows: see `t.csv`.`` and no table; both write `t.csv`.
  - `files_are_named_in_order` — blocks Text, Chart "Convergence", Table `pairs`, Chart "Residual histogram": names `["report.md", "chart-1-convergence.svg", "chart-2-residual-histogram.svg", "pairs.csv"]`, and `report.md` holds `![Convergence](chart-1-convergence.svg)` before `**` of the table.
  - `write_refuses_a_non_empty_folder` — writing into a new subfolder creates it with exactly `files()`; a second `write` returns an error containing `is not empty. Choose an empty folder.` and leaves the files unchanged.
- [ ] **Step 2: Run** `cargo test -p cirrus-app report::` — Expected: compile FAIL (no module `report`).
- [ ] **Step 3: Implement** per Interfaces and Global Constraints; create the snapshot with `UPDATE_SNAPSHOTS=1`, open it in a browser, and check the title, legend, ticks, dashes and markers before committing it.
- [ ] **Step 4: Run** the gate — Expected: PASS.
- [ ] **Step 5: Commit** `feat: write operation reports with SVG charts and CSV tables` with the PROGRESS row.

### Task 2: Registration records in the scene

**Files:**
- Create: `crates/cirrus-app/src/registration.rs`
- Modify: `crates/cirrus-app/src/lib.rs`; `export.rs` (`plain_path` → `pub(crate)`); `scene.rs` (`Scene.registrations`, `add_registration`, `two_cloud_scene`); `scene_file.rs` (field, validation, `snapshot`, `scene_from_file`, `TransformDto` conversions used by `snapshot` and `restore_cloud`, tests); the other `Scene { .. }` literals in `app.rs`, `view_cube.rs`, `tests/scene_roundtrip.rs`; `test_support.rs` (fixture).

**Interfaces:**
- Consumes: `cirrus_core::register::{Setup, Refinement, Which, Similarity, Pair, PairOptions, Params, solve_pairs, refine_points, CloudPoints}`, `SourceIdentity`, `SourceFingerprint`.
- Produces (`crate::registration`, all `#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]`):
  - `pub struct PickRef { pub node: String, pub record: u32, pub local: [f64; 3] }`
  - `pub struct RecordCloud { pub id: u64, pub name: String, pub octree: String, pub sources: Vec<SourceFingerprint>, pub identity: SourceIdentity, pub points: u64, pub offset: [f64; 3], pub transform: TransformDto }` with `pub fn of(cloud: &CloudState) -> RecordCloud` (`octree` = `plain_path(output_path)`, `sources` = `metadata.sources`, transform now).
  - `pub struct RegistrationRecord { pub id: u64, pub created: i64 /* Unix seconds, UTC */, pub software: String, pub moving: RecordCloud, pub target: RecordCloud, pub picks: Vec<[PickRef; 2]> /* moving, target; setup.pairs order */, pub setup: Setup, pub refinement: Option<Refinement>, pub applied: Which, pub result: TransformDto /* moving cloud after Apply */ }`
  - `impl RegistrationRecord { pub fn metric_text(&self) -> String; pub fn headline(&self) -> String; pub fn source_line(&self) -> String /* without "- " */; pub fn is_current(&self, moving: &Transform) -> bool; pub fn notes(&self, scene: &Scene) -> Vec<String> }` — copy per Global Constraints; the score is `quality_refined.score` when `applied == Refined`, else `quality_pairs.score`; σ in the headline is `sigma[6] · result.scale / refined.scale`, shown when `applied == Refined` and `sigma[6]` is `Some`.
  - `pub fn utc_date(secs: i64) -> String` (`"12 Dec 2026"`, Hinnant's days-to-civil).
  - `scene_file`: `impl From<&Transform> for TransformDto`, `impl From<&TransformDto> for Transform` (normalises the quaternion, as `restore_cloud` does today).
  - `Scene.registrations: Vec<RegistrationRecord>`; `pub fn add_registration(&mut self, record: RegistrationRecord) -> u64` (ID per Decisions, replaces the record with the same `moving.id`, marks dirty).
  - `SceneFileV1.registrations` (`#[serde(default)]`); `validate` refuses `registrations[{i}].id: {id} is not unique` and `registrations[{i}].moving.id: no cloud with ID {id}`; `snapshot` keeps records whose `moving.id` is among the file's clouds (open and unresolved); `scene_from_file` copies them.
  - `test_support::registration_record(refine: bool) -> RegistrationRecord` — moving = `two_cloud_scene()` cloud 2, target = cloud 1, ID 4, `created` 1 797 033 600 + 14 h 3 min (12 Dec 2026 14:03 UTC), `software` `"0.1.0"`; scene: floor z 0 over x, y 0–4 and walls x 0, y 0 (4 × 2.5 m) on a 0.05 m lattice offset by 0.37·h (the `corridor` trick in `cirrus-core/tests/register.rs`), target = lattice, moving = lattice through yaw 0.4° about Z and translation (0.03, −0.02, 0); 4 pairs at target (3.5, 0.5, 0), (0.5, 3.5, 0), (0, 2, 2), (2, 0, 2), moving through the same truth plus (0.003, 0, 0) on pair 1 and (0, −0.002, 0) on pair 3, σ 0.002; `PairOptions { keep_vertical: true, .. }`; `Params { levels: 2, estimate_scale: true, keep_vertical: true, ..Default::default() }`; with `refine`, `refine_points` on two `CloudPoints` at spacing 0.05 and `applied = offered`, else `None` and `Pairs`; `result` = cloud 2's transform. The refined record is built once (`OnceLock`). If the run ends in `TooLittleOverlap`, densify the lattice; the record needs a non-empty log and `scale.is_some()`.

- [ ] **Step 1: Write failing tests:**
  - registration.rs `utc_date_counts_days` — `0 → "1 Jan 1970"`, `1_709_164_800 → "29 Feb 2024"`, `1_797_033_600 + 50_000 → "12 Dec 2026"`, `-1 → "31 Dec 1969"`.
  - registration.rs `notes_follow_the_scene` — fixture (refined) on `two_cloud_scene()`: no notes; cloud 2 moved 1 mm → `["Not current: the transform changed since"]`; restored, cloud 1 moved → `["cloud 1 moved after this alignment"]`; cloud 1 removed → `["cloud 1 was removed after this alignment"]`. `headline()` starts `Aligned to cloud 1 · 12 Dec 2026 · score ` and contains ` mm · scale `; `source_line()` starts `Registered to cloud 1, score ` and ends `, see registration report #4`; the skipped fixture's metric starts `pair RMSE `.
  - registration.rs `reloaded_transform_stays_current` — moving transform with rotation 0.7 rad about (1, 2, 3)/√14, translation (1e6, 2e6, 50), scale 1.0127; `Transform::from(&TransformDto::from(&t))` is current; translation + 0.001 is not.
  - scene.rs `add_registration_replaces_and_numbers` — record for moving 2 → ID 1; another for moving 2 → ID 2 and one record; one for moving 1 → ID 3; the scene is dirty.
  - scene_file.rs `version_3_file_opens_with_scale_1` gains `assert!(file.registrations.is_empty())` (its JSON also lacks the key).
  - scene_file.rs `validation_rejects_bad_records_with_field_context` gains `registrations[1].id` (the skipped fixture twice, moving ID 1) and `registrations[0].moving.id` (moving ID 9).
  - scene_file.rs `registrations_round_trip` — `sample()` plus the refined fixture: `save_to` then `open_from` gives an equal file.
  - scene_file.rs `snapshot_keeps_missing_and_drops_closed_moving_clouds` — `two_cloud_scene()` with the record (moving 2, target 1): cloud 1 removed → the snapshot keeps it; cloud 2 removed and cloud 2's `CloudDto` passed as `unresolved` → kept; cloud 2 removed and not unresolved → dropped, and `validate` passes.
- [ ] **Step 2: Run** `cargo test -p cirrus-app -- registration snapshot_keeps version_3 validation_rejects` — Expected: compile FAIL.
- [ ] **Step 3: Implement** per Interfaces.
- [ ] **Step 4: Run** the gate — Expected: PASS.
- [ ] **Step 5: Commit** `feat: save registration records in the scene` with the PROGRESS row.

### Task 3: The registration report

**Files:**
- Modify: `crates/cirrus-app/src/registration.rs`; `crates/cirrus-app/src/export.rs` (extract, output unchanged: `pub(crate) fn transform_text(t: &Transform) -> String` (the Transform line after `- Transform: `), `pub(crate) fn file_lines(sources: &[SourceFingerprint], identity: &SourceIdentity) -> String` (the `- Source:` / `- Octree file:` lines with today's fallback), `pub(crate) fn citation_line(c: &Citation) -> String`; make `op_text` `pub(crate)`)

**Interfaces:**
- Consumes: Task 1 `report::*`, Task 2 record and fixture.
- Produces:
  - `pub fn charts(setup: &Setup, refinement: Option<&Refinement>) -> Vec<Chart>`, in this order, mm = ×1000, x of log charts = row index from 1 over the whole log, level 1-based:
    1. "Convergence" — x `Iteration (all levels)`, y `RMSE (mm)`; Line "RMSE", Dashed "Threshold"; markers "Level start" at each row where `(level, scale_estimated)` changes (the first row included); from zero.
    2. "Overlap" — y `Overlap (%)`; Line "Overlap"; same markers; from zero.
    3. "Residuals" — x `Signed point-to-plane residual (mm)`, y `Points`; Step "Pair result" and Step "Refined result", 62 points each (61 bin lows over `±half_width`, then the last high with the last count); markers "±d_final" at `±d_final`; from zero.
    4. "Pairs" — x `Pair`, y `Distance (mm)`; Points "Error, pair result" (`start.errors`), "Error, refined result" (`quality_refined.pair_errors`, with a refinement), "Pick precision" (`√(σ_m² + σ_t²)`); x = 1..n; from zero.
    5. "Scale", only with `refinement.scale` — x `Iteration (finest level, scale estimated)`, y `Scale`; Line "Scale" over the `scale_estimated` rows; band "±2σ" `estimate ± 2·sigma`; with `bound_hit`, Dashed "Bound" at `pair_scale·(1 ± bound)` on the estimate's side over the same x span.
    Without a refinement only chart 4.
  - `pub const CITATIONS: [Citation; 5]` (`cirrus_core::edits::Citation`):
    - B. K. P. Horn, "Closed-form solution of absolute orientation using unit quaternions", Journal of the Optical Society of America A 4(4), 629–642, 1987, https://doi.org/10.1364/JOSAA.4.000629
    - S. Umeyama, "Least-squares estimation of transformation parameters between two point patterns", IEEE Transactions on Pattern Analysis and Machine Intelligence 13(4), 376–380, 1991, https://doi.org/10.1109/34.88573
    - Y. Chen, G. Medioni, "Object modeling by registration of multiple range images", IEEE International Conference on Robotics and Automation (ICRA), 2724–2729, 1991, https://doi.org/10.1109/ROBOT.1991.132043
    - D. Chetverikov, D. Svirko, D. Stepanov, P. Krsek, "The Trimmed Iterative Closest Point algorithm", 16th International Conference on Pattern Recognition (ICPR) 3, 545–548, 2002, https://doi.org/10.1109/ICPR.2002.1047997
    - A. E. Beaton, J. W. Tukey, "The fitting of power series, meaning polynomials, illustrated on band-spectroscopic data", Technometrics 16(2), 147–185, 1974, https://doi.org/10.1080/00401706.1974.10489171
  - `pub fn report(record: &RegistrationRecord) -> OperationReport` — title and metadata per Global Constraints (date `utc_date` plus `HH:MM UTC`), blocks in §10.2 order:
    1. `## Result`: `Applied: …`, the guard sentence (or the skip sentence), `Transform of {moving}: {transform_text(result)}`, the rotation (no scale) as a 3×3 code block, and `World matrix, source coordinates of {moving} to world:` as a 4×4 code block of `local_to_world_matrix(offset) · translate(−offset)`, `{:.9}`, row-major.
    2. `## Inputs`: `### Moving: {name}` and `### Target: {name}`, each `- Octree:`, `file_lines`, `- Points: {n}`, `- Transform at solve: {transform_text}`; `### Region`: `Whole clouds (no region).`, or `Shapes on {target}: {op_text …}.` and/or `Clip box of {target}, cloud-local: min {x} {y} {z}, max {x} {y} {z}, keeping inside|outside.` (`{:.3}`); Table `pairs` "Point pairs" (§10.4 columns; world points of `setup.pairs`; `error_refined_m` empty without a refinement).
    3. `## Method`: these paragraphs (the first always, the rest with a refinement, `Scale.` only with `estimate_scale`), then Table `parameters` "Parameters" (`parameter, unit, value`; every `Params` field, booleans `yes`/`no`, the seed as text), Table `sampling` "Sampling" (§10.4; `cloud` = `moving`/`target`, `octree_levels` = `levels_read`), then `### Citations` with `citation_line` for each entry, the first two always, all five with a refinement.
       - `Point pairs. The transform that best maps the moving picks onto the target picks in the least-squares sense is solved in closed form with unit quaternions (Horn 1987), with the uniform scale of Umeyama (1991) when scale is estimated. With Keep vertical axis, only the rotation about the world Z axis is solved. A pick's precision is half the drawn point spacing where it was picked.`
       - `Sampling. Both clouds are read down to the finest octree level whose nodes in the overlap hold at most the sample budget, keeping visible points inside the region. Each level thins both clouds to one point per cell of a common spacing h, set by the sparser cloud and doubled per coarser level.`
       - `Fine alignment. At each level every moving sample is matched to the nearest planar target sample within a threshold, if their normals agree, and point-to-plane distances are minimised (Chen and Medioni 1991) with Tukey biweights (Beaton and Tukey 1974), dropping matches beyond the threshold as trimmed ICP does (Chetverikov et al. 2002). The picked pairs stay in the solve as weighted anchors. The threshold shrinks with the spread of the residuals, from the coarsest level to the finest.`
       - `Scores and guard. Both results are scored on the same evaluation set, the moving samples of the finest level. The refined result is offered only if its score is not worse than the pair result's and it keeps the pairs within their pick precision.`
       - `Uncertainty. Standard deviations come from a spatial block bootstrap: the normal equations of the last iteration are summed per cell of a grid over the region ({cells} cells per diagonal) and {draws} resamples of the cells are solved again.`
       - `Scale. Scale is estimated at the finest level only, bounded to ±{b} % of the pair scale, and kept only if it differs from the pair scale by more than twice its standard deviation without a worse score.`
    4. `## Quality`: Table `summary` "Summary" (`metric, unit, pairs, refined, sigma, definition`; rows `score`, `rmse`, `overlap`, `pair_rmse`, `median_abs_residual`, `p95_abs_residual` (mm or %), `scale` (1, σ = `sigma[6]`), `rotation_x|y|z` (deg) and `translation_x|y|z` (mm) with σ only, `condition` (1, refined only), and with a scale report `score_estimated_scale`, `score_fixed_scale` (mm); each definition names its threshold in mm (`d_eval`, `d_final`, `pair_slack`) or the bootstrap draws; without a refinement only `pair_rmse` and `scale`), then `### Warnings` (one bullet each, or `None.`), the charts, Table `iterations` "Iterations" and Table `histogram` "Residual histogram" (§10.4; one row per bin, then an underflow row with `bin_low_m` empty and an overflow row with `bin_high_m` empty).
    5. `## Reproducibility`: the copy above, then `Timings:` as `- {name}: {s:.3} s` bullets.

- [ ] **Step 1: Write failing tests** (registration.rs):
  - `csv_headers_match_the_spec` — refined fixture: first lines of `iterations.csv`, `pairs.csv`, `histogram.csv`, `summary.csv`, `sampling.csv` equal the §10.4 column lists joined by `,`; `histogram.csv` has 64 lines.
  - `report_follows_the_spec_order` — `report.md` starts `# Registration — cloud 2 to cloud 1\n`, holds `- Date: 12 Dec 2026 14:03 UTC` and `- Record: #4`, the headings `## Result`, `## Inputs`, `## Method`, `## Quality`, `## Reproducibility` in that order, every chart file name, each citation title once, and `Re-running with these inputs and parameters gives the same transform.`; the files include `chart-1-convergence.svg` … `chart-5-scale.svg`.
  - `charts_follow_the_record` — convergence points = log length, markers = number of distinct `(level, scale_estimated)` in the log, residual steps have 62 points, the scale chart exists iff `scale.is_some()`, pairs x = 1..=4.
  - `skipped_refine_reports_pairs_only` — skipped fixture: file names exactly `report.md`, `chart-1-pairs.svg`, `pairs.csv`, `parameters.csv`, `summary.csv`; holds `Refine was skipped; the pair result was applied.`
  - `rejected_refine_says_so` — refined fixture with `offered` and `applied` set to `Pairs`: holds `Applied: pair result.` and a line starting `Refine did not pass the never-worse check: score `.
  - `registration_report_regenerates_from_a_saved_scene` — `save_to` a scene file holding the refined record, `open_from`, and `report(&loaded.registrations[0]).files() == report(&record).files()`.
- [ ] **Step 2: Run** `cargo test -p cirrus-app registration` — Expected: FAIL.
- [ ] **Step 3: Implement** per Interfaces; the existing `export.rs` report tests must pass unchanged.
- [ ] **Step 4: Run** the gate — Expected: PASS.
- [ ] **Step 5: Commit** `feat: write the registration report` with the PROGRESS row.

### Task 4: Processing report line, Inspector section and report export

**Files:**
- Modify: `crates/cirrus-app/src/export.rs` (`ExportSource.registration`, `source_section`, `kind_text`, tests); `crates/cirrus-app/src/app/export_dialog.rs` (`export_sources`, now `pub(super)` for the test; `save_registration_report`); `crates/cirrus-app/src/app/panels.rs` (Inspector); `crates/cirrus-app/src/app.rs` (`DialogKind::RegistrationReport { id: u64 }`: `pick_folder` titled `Report folder`, stale with a replaced scene like `SaveReport`, result → `save_registration_report`); `crates/cirrus-app/src/app/dialogs.rs` (tests)

**Interfaces:**
- Consumes: Task 2 `headline`, `notes`, `source_line`, `is_current`; Task 3 `report`.
- Produces:
  - `ExportSource.registration: Option<String>` — `export_sources` sets `source_line()` of the cloud's record when `is_current(&cloud.view.transform)`; `source_section` prints `- {line}` after the Transform line (the blank line moves after it).
  - Inspector, after Clip box, on a cloud with a record: `CollapsingHeader` `Registration` (open by default) with `headline()`, each note in `theme::WARNING`, and a `ui.link("Export report…")` that starts the `RegistrationReport` picker.
  - `pub(super) fn save_registration_report(&mut self, id: u64, folder: &Path)` — writes `report(record)`; an error sets `transient_error` to `Report not saved: {error}`.

- [ ] **Step 1: Write failing tests:**
  - export.rs `report_lists_registration_and_tolerance_unit` — source with `registration: Some("Registered to TLS_01, score 6.1 mm, see registration report #4")` → `- Registered to TLS_01, score 6.1 mm, see registration report #4` follows the Transform line; a plane layer prints `plane, tolerance 0.050 (cloud-local source units)`; without a record no `Registered` line.
  - dialogs.rs `inspector_shows_registration_record` — `export_harness()`, refined fixture added with `add_registration`, cloud 2 selected: labels `headline()` and `Export report…` exist and no note, and `export_sources(None)` gives cloud 2 `Some(source_line())`; after `set_transform` moves cloud 2 by 1 m, `Not current: the transform changed since` exists and cloud 2's `registration` is `None`.
  - dialogs.rs `registration_report_command_writes_and_refuses` — `save_registration_report(id, empty dir)` with the ID `add_registration` returned writes `report.md` starting `# Registration — `; a second call into the same folder sets `transient_error` containing `is not empty`.
- [ ] **Step 2: Run** `cargo test -p cirrus-app -- registration report_lists` — Expected: FAIL.
- [ ] **Step 3: Implement** per Interfaces.
- [ ] **Step 4: Run** the gate, then `cargo test --workspace -- --ignored` — Expected: PASS except the known `potree_compat` fixture failures; the Inspector snapshot images are unchanged because no snapshot scene has a record.
- [ ] **Step 5: Commit** `feat: link registration records from the Inspector and processing report` with the PROGRESS row.
