# Plan 04 — Geometric segmentation

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Analyse > Segment planes… labels the planes of one round-08
Detect planes run as Wall, Floor, Ceiling or Roof by tilt and stacking,
lists the labels with plane and point counts, turns a label into a pending
selection of its planes (one `Add(Plane)` per plane), creates the Wall,
Floor, Ceiling and Roof user classes by name on first use and points the
Assign suggestion at them, lets the user relabel any plane, and exports an
operation report.

**Architecture:** One new pure core module, `cirrus_core::segment`, labels a
slice of `DetectedPlane` (world coordinates, as round 08 stores them) with
the spec 8 table; no octree read and no job, since 1,000 planes take
milliseconds. The app gets `app/segment.rs` in the shape of `app/planes.rs`:
a non-modal dialog whose state holds the run id and one label per plane,
select-by-label built from `planes_job::plane_selection` and
`Scene::select`, class creation through `ClassTable::add_class` and
`suggest_class`, and a report written through a new `DialogKind`.

**Tech Stack:** Rust, egui 0.33.3, egui_kittest, serde_json.

**Spec:** [classify.md](../../../specs/done/round-09/classify.md) sections 8, 9
(Segment planes row), 10 decisions D12 and D13, 11 (segmentation labels on
the generator building) and 13 item 4, tasks 1 to 5. Task 6 (round
acceptance and `PROGRESS.md` close) is not in this plan; see Rulings. Builds
on round 08 plan 06 (plane detection, merged). Independent of plans 01 to 03:
no ground, CSF, HAG or contour code is touched.

## Global Constraints

- No new dependency, no new crate. Scene file unchanged: labels live in the
  dialog, not in the run record (Rulings).
- Tilt = `acos(|n_z|)` in degrees, the same fold as `planes_job`'s rows.
- Rules, in this order, for each plane (constants in `cirrus_core::segment`):
  1. tilt `> 80°` → Wall.
  2. tilt `>= 10°` → Roof.
  3. Otherwise the plane is level. Its height `z` is `plane.centre[2]`, its
     footprint the plan bounding rectangle of its hull. Two footprints
     overlap when their intersection is wider than 0.1 m in both x and y
     (so a wall's edge-on rectangle never overlaps).
  4. Level and no non-wall plane whose footprint overlaps has a hull vertex
     more than 0.5 m above `z` → Roof.
  5. Level and the highest level plane below `z` with an overlapping
     footprint is at least 1.8 m lower → Ceiling.
  6. Otherwise (including the lowest) → Floor.
- Classes (D13): names exactly `Wall`, `Floor`, `Ceiling`, `Roof`. A class
  is reused when an entry with index `< 256` has that name ignoring ASCII
  case; otherwise it is added with `suggest_class(name, &classes)`'s code
  (lowest free code from 64) and colour Wall `[214, 160, 96]`, Floor
  `[120, 144, 156]`, Ceiling `[176, 190, 197]`, Roof `[198, 40, 40]`, and
  the scene is marked dirty. After a Select, `edit_tool.last_class` is that
  class's index, so Assign last class assigns it.
- Run choice: the Planes run shown in Results (`shown_planes_run`), else the
  last Planes run in `scene.analysis.runs` with at least one plane.
- Copy, exactly:
  - Analyse menu: `… Detect planes…`, `Segment planes…` (icon
    `icons::BUILDINGS`; disabled hover `Detect planes first`).
  - Dialog: title `Segment planes · <n> planes`; one row per label in the
    order Wall, Floor, Ceiling, Roof: label, `<k> planes · <points> points`
    (`format_count` of the planes' `plane.count` sum), button `Select`
    (disabled hover `No <label> planes`); then a scroll list, sorted by
    area descending, rows `Plane <i+1> · <area:.2> m²` (click frames it)
    with a label combo box; footer secondary `Export report…`, primary
    `Close`. Esc closes.
  - Status after Select: `Selected <k> <label> planes.`; errors to
    `transient_error`: `Cloud not open`.
  - Report: title `Segment planes · <cloud>`; metadata `Planes run` (run
    title), `Rules` (`wall over 80°, roof 10–80° or nothing above, ceiling
    1.8 m or more over the level below`); tables `labels` (`label`,
    `planes`, `points`, `area_m2`; one row per label) and `planes`
    (`plane`, `label`, `area_m2`, `tilt_deg`, `z`, `inliers`; one row per
    plane, 1-based); `timings` (`segment`, seconds).
- `Command::SegmentPlanes` is variant index 50; `keyed_lists_every_shortcut`
  rises from 50 to 51. Divergence D-150 (Rulings).
- Each task commit updates `docs/plans/round-09/PROGRESS-plan04.md`; task
  N's Commit cell is filled in task N+1's commit, task 4's in a final docs
  commit. Messages are Conventional Commits ending with
  `Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>`.
- Gate: `cargo fmt --all --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace`.
  Snapshots record headless: `UPDATE_SNAPSHOTS=1 cargo test -p cirrus-app snapshot -- --ignored`.

## Review Focus

- A storey's ceiling 0.3 m under the next storey's floor: the floor stays
  Floor (0.3 m is under 1.8 m) and the ceiling stays Ceiling (the floor 0.3 m
  above is not "more than 0.5 m above"). Test in Task 1
  (`two_storey_building_labels`).
- A wall rising over a slab's edge does not count as "above": walls never
  cover, and edge-on footprints never overlap. Test in Task 1
  (`walls_do_not_cover`).
- Select of a label holding planes of a closed cloud: `Cloud not open`, no
  selection, no class created. Test in Task 2 (`closed_cloud_selects_nothing`).
- Select twice: one class, not two; an existing `wall` class is reused.
  Test in Task 2 (`select_reuses_the_class`).

---

### Task 1: Labelling rules and the two-storey generator

**Files:**
- Create: `crates/cirrus-core/src/segment.rs` (`pub mod segment;` in `lib.rs`)
- Create: `crates/cirrus-core/tests/segment.rs` (`mod common;`; the
  generator lives here, not in `common/synth.rs`, which plan 01 edits)

**Interfaces:**
- Consumes: `planes::{detect, DetectedPlane, PlaneParams}`, `plane::Plane`,
  `common::synth::patch`.
- Produces:
  ```rust
  // cirrus_core::segment
  #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
  pub enum Label { Wall, Floor, Ceiling, Roof }
  impl Label {
      pub const ALL: [Label; 4] = [Label::Wall, Label::Floor, Label::Ceiling, Label::Roof];
      pub fn name(self) -> &'static str; // "Wall", ...
  }
  /// Tilt in degrees, 0 level, 90 vertical.
  pub fn tilt(plane: &DetectedPlane) -> f64;
  /// One label per plane, by the Global Constraints rules.
  pub fn label_planes(planes: &[DetectedPlane]) -> Vec<Label>;
  ```
- Generator (test file): `building(spacing, noise, seed) -> (Vec<Vec3>,
  Vec<Vec3>, Vec<(Vec3, Vec3, Label)>)` — points, exact normals, and each
  true face's centre, normal and label. Main block 8 × 6 m on
  `[0, 8] × [0, 6]`: floors z 0 and 3.0, ceilings z 2.7 and 5.7, four
  exterior walls z 0 to 6.0, gable roof of two 30° planes from eaves z 6.0
  at y 0 and y 6 to a ridge along x at y 3. Detached annex `[10, 14] ×
  [0, 3]`: floor z 0, flat roof z 3.2, no walls. Labels: 4 walls Wall,
  floors 0 and 3.0 Floor, ceilings 2.7 and 5.7 Ceiling, both pitches and the
  annex roof Roof, annex floor Floor (12 faces).

- [ ] **Step 1: Write the failing tests**
  - `tests/segment.rs::two_storey_building_labels` (Review Focus):
    `building(0.05, 0.002, 1)`, `detect` with the exact normals, spacing
    0.05, `PlaneParams::default()` → 12 planes; each true face matched by
    exactly one plane (normal within 1°, centre within 0.05 m of the face's
    plane and inside its rectangle grown by 0.1 m) whose `label_planes`
    label is the face's.
  - Unit tests in `segment.rs` on hand-built `DetectedPlane`s (helper:
    rectangle at height z with a given normal):
    - `tilt_bounds`: tilt 81° Wall, 79° Roof, 11° Roof, 9° a lone level
      plane → Roof.
    - `storey_gap`: two overlapping level planes 1.79 m apart with a third
      plane 1 m above the top → lower Floor, upper Floor; at 1.8 m → upper
      Ceiling.
    - `roof_clearance`: a level plane with an overlapping level plane
      exactly 0.5 m above → Roof; 0.6 m above → not Roof.
    - `walls_do_not_cover` (Review Focus): a 4 × 4 m level plane with four
      3 m walls on its edges and nothing else → Roof.
    - `small_overlap_is_none`: two level planes whose rectangles share a
      0.05 m strip, 3 m apart → both Roof.
    - `thousand_planes_quickly`: 1,000 planes on a 10 × 10 × 10 lattice of
      1 m² squares → labelled in under 1 s in a debug build (spec 9 binds
      100 ms in release; Rulings).
- [ ] **Step 2: Run** `cargo test -p cirrus-core segment` — expected FAIL (no module).
- [ ] **Step 3: Implement** per Interfaces and Global Constraints. Level
  planes sorted by `z`; one O(n²) pass with a `ponytail:` comment naming
  the ceiling (a plan grid if 10k-plane runs appear).
- [ ] **Step 4: Run** the gate — expected PASS.
- [ ] **Step 5: Commit** `feat: label detected planes as wall, floor, ceiling or roof` (PROGRESS row 1).

### Task 2: Select a label's planes into its class

**Files:**
- Create: `crates/cirrus-app/src/app/segment.rs` (`mod segment;` in `app.rs`)
- Modify: `crates/cirrus-app/src/planes_job.rs` (`pub fn summary`)
- Modify: `crates/cirrus-app/src/app.rs` (field `segment_dialog`)

**Interfaces:**
- Consumes: Task 1; `planes_job::{plane_selection, KIND}`,
  `shown_planes_run`, `Scene::{select_only, select}`, `restart_selection`,
  `classes::suggest_class`, `ClassTable::{entries, add_class}`.
- Produces:
  ```rust
  // cirrus_app::planes_job
  pub fn summary(run: &AnalysisRun) -> Option<PlanesSummary>; // None for other kinds
  // app/segment.rs
  #[derive(Default)]
  pub(super) struct SegmentDialog {
      pub open: bool,
      pub run: Option<u64>,
      pub labels: Vec<Label>, // one per plane of the run
      pub seconds: f64,       // label_planes time, for the report
  }
  impl CirrusApp {
      pub(super) fn segment_reason(&self) -> Result<(), &'static str>; // Err("Detect planes first")
      pub(super) fn open_segment_dialog(&mut self); // run choice, label_planes
      /// Class index of `label`'s class, created on first use.
      pub(super) fn label_class(&mut self, label: Label) -> u32;
      /// Pending selection of the dialog's `label` planes on the run's cloud
      /// (select_only first), last_class, status line. Err("Cloud not open").
      pub(super) fn select_label(&mut self, label: Label) -> Result<usize, String>;
  }
  ```
  `select_label` calls `Scene::select(key, Add(Plane(g)), i == 0)` per
  plane and `restart_selection` once with the last spec; the class is made
  only after the selection succeeds.

- [ ] **Step 1: Write the failing tests** (`app/segment.rs`, harness as
  `app/planes.rs::corner`, planes from its `detect` helper; the corner
  lattice's floor has nothing above it, so it reads Roof — D12)
  - `opens_on_the_latest_run`: labels are two Wall and one Roof;
    `segment_reason` is `Err("Detect planes first")` before detection.
  - `select_wall_makes_two_plane_ops`: `select_label(Wall)` → `Ok(2)`; the
    pending spec holds two `Add(Plane)` ops; a class named `Wall` with code
    64 exists; `last_class == Some(64)`; status `Selected 2 Wall planes.`;
    the selection completes with more than 0 points (loop as
    `plane_row_click_selects_the_plane`, stepping, never `run`).
  - `select_reuses_the_class` (Review Focus): an existing class `wall`
    (code 70) → selecting Wall twice adds no class and sets
    `last_class == Some(70)`.
  - `closed_cloud_selects_nothing` (Review Focus): clouds cleared →
    `Err("Cloud not open")`, `scene.selection` None, no class added.
- [ ] **Step 2: Run** `cargo test -p cirrus-app segment` — expected FAIL.
- [ ] **Step 3: Implement** per Interfaces and Global Constraints.
- [ ] **Step 4: Run** the gate — expected PASS.
- [ ] **Step 5: Commit** `feat: select a plane label into its class` (PROGRESS row 2, row 1 Commit cell).

### Task 3: Segment planes dialog and menu item

**Files:**
- Modify: `crates/cirrus-app/src/commands.rs` (variant, label, icon, Analyse
  menu after `DetectPlanes`, tests: `variant_index` 50, `all`, count 51,
  `every_command_in_one_menu`, Analyse menu assertions)
- Modify: `crates/cirrus-app/src/app.rs` (reason, dispatch, dialog call in
  the frame next to `planes_dialog_ui`, `finish_scene_replace` closes the
  dialog)
- Modify: `crates/cirrus-app/src/app/segment.rs` (`segment_dialog_ui`)

**Interfaces:**
- Consumes: Task 2; `dialogs::{dialog_title, footer, Footer}`,
  `planes_job::outlines` (frame box from the plane's current outline),
  `Scene::fit`, `format_count`.
- Produces: `pub(super) fn segment_dialog_ui(&mut self, ctx: &egui::Context)`.
  The dialog closes itself when its run no longer exists. Changing a
  plane's combo box edits `labels[i]`; counts follow on the next frame.

- [ ] **Step 1: Write the failing tests** (`app/segment.rs`)
  - `menu_opens_the_dialog`: `run_command(SegmentPlanes)` after detection →
    window `Segment planes · 3 planes`, row text `2 planes · <n> points`
    for Wall, Floor's `Select` disabled with hover `No Floor planes`.
  - `combo_moves_a_plane`: set the Roof plane's label to Floor → Floor row
    reads `1 planes · …` and Roof's `Select` is disabled.
  - `plane_row_frames_it`: clicking `Plane 1 · …` changes the camera so the
    plane's outline midpoint projects inside the viewport.
  - `scene_replace_closes_it`: `finish_scene_replace` (as
    `replacing_the_scene_drops_a_drag`) → `segment_dialog.open` false.
  - `snapshot_segment_planes_dialog` (`#[ignore]`, threshold 300).
  - Commands tests updated for the new item.
- [ ] **Step 2: Run** `cargo test -p cirrus-app segment commands` — expected FAIL.
- [ ] **Step 3: Implement**; record the snapshot headless.
- [ ] **Step 4: Run** the gate — expected PASS.
- [ ] **Step 5: Commit** `feat: segment planes dialog in the Analyse menu` (PROGRESS row 3, row 2 Commit cell).

### Task 4: Report, Export report… and docs

**Files:**
- Modify: `crates/cirrus-app/src/app/segment.rs` (`segment_report`)
- Modify: `crates/cirrus-app/src/app.rs` (`DialogKind::SegmentReport`,
  picker result writes the report; errors to `transient_error`)
- Create: `docs/site/src/tools/segment.md`; Modify: `docs/site/src/SUMMARY.md`,
  `docs/site/src/tools/index.md`, `docs/design/design-system.md` (Analyse
  menu, icon row, dialog row), `docs/design/divergences.md` (D-150),
  `docs/design/tool-icons.md`

**Interfaces:**
- Produces: `pub(super) fn segment_report(&self) -> Option<OperationReport>`
  (None when the dialog has no run), per Global Constraints copy.

- [ ] **Step 1: Write the failing tests**
  - `report_tables`: after detection and opening, `segment_report` written
    to a temp folder gives `labels.csv` (4 rows), `planes.csv` (3 rows,
    header as Global Constraints) and `timings.csv`; metadata holds
    `Planes run` and `Rules`; a combo change shows in `planes.csv`.
- [ ] **Step 2: Run** `cargo test -p cirrus-app segment` — expected FAIL.
- [ ] **Step 3: Implement**; write the manual page (what the rules are, the
  indoor-only top ceiling reading as Roof and how to relabel, that labels
  are not saved) and the design-system rows.
- [ ] **Step 4: Run** the gate — expected PASS.
- [ ] **Step 5: Commit** `feat: export the segment planes report, document it` (PROGRESS row 4, row 3 Commit cell), then a docs commit filling row 4's Commit cell.

## Rulings

- Ruling: plan 04 leaves out spec task 6 (round acceptance on the 2B+ project and the round `PROGRESS.md` close); it is done last, after plans 01 to 03 merge — the acceptance run needs ground, HAG, vegetation and contours, which live on the r09-ground branch — one more short plan or task after the merge.
- Ruling: "something above the footprint" reads the run's own non-wall planes (a hull vertex more than 0.5 m above, footprints overlapping by more than 0.1 m both ways), not coarse octree occupancy — no octree read keeps segmentation a pure, instant function and needs no job — clutter above a slab that is not a detected plane (trees, ducts, furniture on a mezzanine) does not stop a Roof label; the user relabels, or occupancy is added later as an extra input.
- Ruling: walls never count as "above" and overlaps need 0.1 m in both axes — a wall's rectangle is edge-on, and counting it would turn every walled floor into a non-roof but also every flat roof touching a taller wall into a non-roof — a roof with a tall parapet plane detected as tilted under 80° counts as above.
- Ruling: labels and user changes live in the dialog and are recomputed on each open; the run record and scene file are unchanged — no scene format change and no stale labels after a rerun — relabels are lost when the dialog closes; persisting them is a `labels` field on the run summary later.
- Ruling: the generator building lives in `tests/segment.rs` — plan 01 extends `tests/common/synth.rs` on another branch — a second building helper if plan 02 wants one.
- Ruling: the 100 ms for 1,000 planes check is a debug-build test bound of 1 s plus the `segment` timing in the report, not a criterion bench — the work is one O(n²) rectangle pass, far from the target — a release regression between 100 ms and 1 s goes unseen until the acceptance run.
- Ruling: `Command::SegmentPlanes` is variant 50 and the divergence is D-150 — next free on main; plans 01 to 03 may also claim 50 and D-142 onwards, so D-150 leaves room — the owner renumbers the command on merge.
- Ruling: Select creates the class but does not assign; it sets `edit_tool.last_class` so Assign last class targets it — spec D13's "Assign suggestion points at them" and no new commit path — none.
