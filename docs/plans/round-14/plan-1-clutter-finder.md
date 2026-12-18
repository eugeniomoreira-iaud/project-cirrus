# Clutter Finder Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task by task. Steps use checkbox (`- [ ]`) syntax.

**Goal:** **Analyse > Find clutter…** takes a Planes run, finds the points that are not on its structural planes, groups them into objects, lists them for review and assigns the ticked ones to the class **Clutter** with an **Object** number field.

**Architecture:** A core function `clutter::find_clutter` streams the octree once: every eligible point is tested against the (ticked) planes, moved into the plane's frame; a point inside a plane's tolerance and outline-plus-margin is structure, every other point is a candidate and its voxel key is kept. Candidate voxels are joined by a union-find over 26 neighbours (cell = cluster distance); each component with enough points is an object, returned as `Members` plus a box. The app wraps it in a job like Detect planes (`planes_job.rs` and `app/planes.rs` are the template): a `clutter_job.rs` (params, work, run record, report, field file) and `app/clutter.rs` (dialog, object rows, outlines, Assign). Assign commits one layer with explicit members and the class **Clutter** as target, modelled on `Scene::add_split_deletions`, so it is one undo step.

**Tech Stack:** Rust, rayon, egui 0.33, egui_kittest.

**Spec:** `docs/specs/round-14/clutter-finder.md`.

**Decided here (the spec leaves these open):**
- A plane's **outline** is its oriented box in the plane's own axes (`DetectedPlane.plane.axes`, `half[0..2]`), grown by the margin. The hull is not used. `shortcut:` an L-shaped plane gets its bounding rectangle, so a little of the notch counts as structure; upgrade to the hull test if a real scan shows it.
- Clustering uses a voxel grid with cell = *Cluster distance* and 26-neighbour union-find (the `cluster_tile` pattern in `edits/filter.rs`, copied, because its `find` is private). Two points up to about 2 × √3 × the distance apart can join. `shortcut:` an exact distance test is not made.
- The **Object** field is written as a `.field` file like the Features run's fields and recorded in the run; Ctrl Z does not remove it (analysis fields are not part of the undo stack). The spec's acceptance line says so.
- There was no "not current" check for a Planes run. The new check compares `PlanesParams.local_to_world` with `crate::export::local_to_world(&cloud.view.transform, cloud.metadata.offset)`; it is added in the clutter code only.
- The job key is `CLUTTER_JOB = u64::MAX - 12`, below `MERGE_JOB`; the two "open job" filters (`panels.rs`, `states.rs`) that compare `< MERGE_JOB` change to `< CLUTTER_JOB`, and the "lowest reserved key" comment moves.
- Detect planes (not Segment planes) is the source of planes; the Segment-planes labels come from `segment::label_planes` and are shown, not stored.

## Global Constraints

- Work in the main checkout on branch `r14-clutter-finder` (first remove the temporary worktree: `git worktree remove ../project-cirrus-r14`; the branch keeps the spec commits). Fast-forward `main` and push when the gate passes; no pull request.
- Run cargo through the wrapper and check `new windows during run: 0`:
  `powershell -NoProfile -ExecutionPolicy Bypass -File .shots\handoff\hrun.ps1 C:\Users\eugenio\dev\project-cirrus\.shots\handoff\r14.log cargo '<args>'`
- The gate: `cargo fmt --all --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace`. Commit with trailer `Co-Authored-By: Claude Sonnet 5.5 <noreply@anthropic.com>`. `crates/cirrus-core/examples/` is never committed.
- Each task updates `docs/plans/round-14/PROGRESS.md` in its own commit.
- Eligible points are those of visible classes, not in a deletion class, kept by the clip boxes (`edits::eligible`), as Detect planes and the features job read them.
- Memory is bounded by the candidates, not the cloud: no whole-cloud point array.
- Cancel changes nothing (no layer, no field file left behind).

## Review Focus

- A box against a wall is its own object; the wall's points near it stay structure (Task 1).
- A plane's infinite extent does not absorb a point outside its outline (Task 1).
- Cancel mid-run, a moved cloud, a run with no planes ticked (Tasks 2 and 3).
- One undo step for Assign; Clutter class reused when it exists (Task 4).

---

### Task 1: The core finder

**Files:** new `crates/cirrus-core/src/clutter.rs`, `lib.rs`; tests `crates/cirrus-core/tests/clutter.rs`; bench `crates/cirrus-core/benches/clutter.rs`

**Produces:**
- `pub struct ClutterParams { pub tolerance: f64, pub margin: f64, pub cluster_distance: f64, pub min_points: u64 }` (defaults 0.03, 0.10, 0.05, 100).
- `pub struct StructurePlane { pub plane: Plane, pub half: [f64; 2] }` built from a `DetectedPlane` (world frame).
- `pub struct ClutterObject { pub members: Members, pub points: u64, pub min: Vec3, pub max: Vec3 }` (world box).
- `pub fn find_clutter(octree: &Octree, local_to_world: &[[f64; 4]; 4], planes: &[StructurePlane], keep: Eligible, params: &ClutterParams, cancel: &CancelToken, progress: &dyn Fn(u64, u64)) -> Result<ClutterResult>` with `ClutterResult { objects: Vec<ClutterObject> (largest first), structure: u64, candidates: u64, noise: u64 }`. `Eligible` is the closure type the filters already use.

- [ ] Failing tests (`tests/clutter.rs`, synthetic room from `tests/common/synth.rs` `room` plus boxes): `a_room_alone_has_no_objects`, `three_boxes_and_a_chair_make_four_objects`, `a_box_against_a_wall_is_its_own_object`, `a_point_outside_the_outline_is_not_absorbed`, `an_unticked_plane_makes_its_points_candidates`, `small_clusters_are_noise`, `hidden_classes_and_deleted_points_are_not_searched`, `cancel_returns_cancelled_and_no_objects`, `memory_is_bounded_by_candidates` (assert the candidate buffer length against a counter exposed in `ClutterResult`)
- [ ] Run `'test -p cirrus-core --test clutter'`: FAIL, then implement: PASS; run `cargo bench -p cirrus-core --bench clutter` once and record points/s at 1 M and 10 M in `PROGRESS.md` (target 20 M points/s at 10 M; a miss is recorded, not fixed here)
- [ ] Commit `feat: find the points that are not on a room's planes`

### Task 2: The job, the run and the field

**Files:** new `crates/cirrus-app/src/clutter_job.rs`, `lib.rs`; `crates/cirrus-app/src/app/results_panel.rs` (the `tabled` kinds list), `app/c2c_dialog.rs` (`save_analysis_report` chain); tests in the new file

**Produces:**
- `pub const KIND: &str = "Clutter"`; `ClutterRequest { cloud, planes: Vec<usize>, params, run (planes run id), local_to_world }`; `ClutterSummary { objects: Vec<ObjectRow { points, min, max, height }>, structure, candidates, noise, seconds }` stored as the run's summary JSON; `run(work, cancel, progress) -> Result<(ClutterResult)>`; `records(...)` builds the `AnalysisRun` (title `Clutter · <cloud>`, metric `N objects`) and the `Object` `FieldRecord` and writes the `.field` file with `FieldWriter` (NaN everywhere, the object's 1-based number on its points), like `features_job::records`.
- `pub fn planes_current(run, cloud) -> bool` as decided above; `pub fn report(run) -> Option<OperationReport>` listing the parameters, planes used, objects (points, box, height) and timing, using `planes_job::table`.
- `CLUTTER_JOB = u64::MAX - 12` and the two `< MERGE_JOB` filters become `< CLUTTER_JOB`.

- [ ] Failing tests: `the_job_finds_the_objects_of_a_room`, `the_object_field_numbers_the_points`, `a_moved_cloud_is_not_current`, `cancel_leaves_no_field_file`, `the_report_lists_planes_and_objects`, `no_ticked_plane_is_refused`, `the_open_job_filters_still_skip_reserved_keys`
- [ ] Run `'test -p cirrus-app clutter_job'`: FAIL, then implement: PASS
- [ ] Commit `feat: run the clutter finder on a job thread`

### Task 3: The command and the dialog

**Files:** `crates/cirrus-app/src/commands.rs` (`Command::FindClutter`, label, icon, Analyse menu after Segment planes, the ordering index, both palette lists, `analyse_menu_follows_filters`), `app.rs` (`command_state`, `run_command`, fields `clutter_dialog` and `clutter_run`, job key, cancel arm, scene-replace cleanup, poll call), new `crates/cirrus-app/src/app/clutter.rs`; tests in it and the commands registry tests

**Produces:**
- `Command::FindClutter`, refused with "Run Detect planes first" without a Planes run, with "Planes are not current: run Detect planes again" when the cloud moved, with "Wait for running edits", and while a run is going.
- The dialog (opens on the command; Esc closes): the four parameter fields with the defaults of the spec, **Structure planes** list (largest first, label from `segment::label_planes`, a checkbox each, all ticked), **Find** (disabled with no plane ticked), a progress bar and **Cancel** while running. Objects are Task 4.
- `poll_clutter` adds the run to Results (`results_selected`), like `poll_planes_job`.

- [ ] Failing tests: `the_command_needs_a_planes_run`, `a_moved_cloud_refuses_the_command`, `the_dialog_lists_planes_with_labels_ticked`, `find_is_disabled_without_a_ticked_plane`, `find_runs_and_adds_a_results_row`, `cancel_stops_the_run`, `a_replaced_scene_cancels_the_run`; update the two command registry tests and `analyse_menu_follows_filters`
- [ ] Run `'test -p cirrus-app clutter'` and `'test -p cirrus-app commands'`: FAIL, then implement: PASS
- [ ] Commit `feat: find clutter dialog and command`

### Task 4: Review the objects and assign them

**Files:** `crates/cirrus-app/src/app/clutter.rs`, `app/results_panel.rs` (a `Clutter` row only if needed), `scene.rs` (`add_class_assignment`), `app.rs` (guides)

**Produces:**
- **Objects** list in the dialog after a run: one row per object (number, points, height), a **Clutter** checkbox (ticked), click to frame it. Objects are outlined in the viewport by their boxes (12 edges, ticked solid, unticked dashed), through the same guide type as `plane_guides`.
- **Assign**: `Scene::add_class_assignment(key, class, Members)`, modelled on `add_split_deletions` but with a normal class as `target`; the class **Clutter** is reused when a class of that name exists (case ignored) and created otherwise (`existing_class`/`label_class` pattern in `app/segment.rs`). One `AddLayer` undo step. The status line reads `Assigned 14 objects (212 k points) to Clutter.`.

- [ ] Failing tests: `objects_are_listed_largest_first`, `unticking_an_object_keeps_it_out`, `assign_creates_the_class_and_is_one_undo_step`, `assign_reuses_an_existing_clutter_class`, `redo_restores_the_assignment`, `unticking_the_class_in_export_leaves_those_points_out` (run `ExportJob`, read the LAS back), `a_saved_scene_keeps_the_class_and_the_assignment`, `object_outlines_are_twelve_edges`
- [ ] Run `'test -p cirrus-app clutter'` and `'test -p cirrus-app --test scene_roundtrip'`: FAIL, then implement: PASS
- [ ] Commit `feat: assign clutter objects to a class`

### Task 5: Docs, gate and real app

**Files:** new `docs/site/src/tools/clutter.md` and its `SUMMARY.md` line, `docs/site/src/tools/segment.md` and `planes.md` (a pointer), `docs/site/src/interface.md` (Analyse command list), `docs/design/design-system.md` (Analyse row and a dialog section), `docs/plans/round-14/PROGRESS.md`, `docs/plans/README.md`

- [ ] Write the docs: the dialog, how a point is judged structure or clutter, review before assign, the class, the field, export, limits (flat-to-wall furniture, columns and radiators are clutter until unticked, curved surfaces, no names)
- [ ] Full gate and `'test -p cirrus-app -- --ignored --test-threads=1'`: `0 failed`; re-record the clutter dialog snapshot
- [ ] Real app (ask before taking the screen; keep the window left of any always-on-top window): open a real room scan, Detect planes, Find clutter, review objects, Assign, hide the class, export without it; take full-window screenshots
- [ ] Commit `docs: find clutter`
