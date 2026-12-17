# Split by Class and by Range Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development to implement this plan task by task. Steps use checkbox (`- [ ]`) syntax.

**Goal:** A class's points can be selected from the Classes panel, and a cloud can be split into one part per class or into the part inside a scalar field range, as one undo step.

**Architecture:** This plan reuses Plan 2's parts. `split.rs` gets one shared function that moves several groups of points into parts. It adds one deletion layer per part to the source as a single undo `Group`. Each part then joins its own layer through `UndoStack::join`, which already finds an `AddLayer` inside a group, so the whole action stays one step. A background job in `cirrus-core` reads every node once and sorts the eligible points into groups. That job fills in the class counts and finds the range's points. The moved points are stored as members of committed layers, with no ops. This is safe because committed layers are never re-run: only incomplete layers are submitted (`start_cloud_edits`), and Plan 2 already copies layers this way. **Select points** is the only thing that needs a re-runnable op (`LayerKind::Class`), because `refresh_selection` restarts the pending selection whenever visibility or the clip boxes change.

**Tech Stack:** Rust, egui 0.33, egui_kittest.

**Spec:** `docs/specs/round-12/split-clone-and-clip-switch.md`, section "Splitting by class and by scalar field", its two acceptance lines, and decisions 6, 7 and 12. Merge and Split by source are Plan 4.

**Decided here (the spec leaves these open):**
- Each part gets its own deletion class, "Split off — *part name*", the same as **Split**. The alternative is one shared class for the whole action.
- **Split by range** works on a field stored in a `.field` file. It is disabled for the height-above-ground field and for preview fields. Their tooltip says "Compute the field for the whole cloud first". Height above ground already has its own filter.
- The class list shows only the classes that have eligible points. Hidden classes are not listed, and a note below the list says "Hidden classes and clipped points stay in the source."
- Both splits are refused while a selection is pending: "Clear the selection first". Otherwise the user's selection would hold points that have just moved.
- If a name is taken, the part becomes `<source> <class> 2`, `… 3`, and so on.

## Global Constraints

- Only eligible points move: their effective class is visible, they are not in a deletion class, and the cloud's clip box and the scene's clip box keep them. Everything else stays in the source (decision 12).
- The source keeps its name and always keeps at least one listed class (decision 7). Use **Clone** first to keep the source whole (decision 6).
- One action is one undo step, however many parts it makes. The step is undone completely even if one of its parts failed to open.
- Part names: `<source> <class name>` and `<source> <field> range`.
- Field values are in cache numbering. They are always passed through `octree.compact` before they are paired with a node's points. NaN, a missing node, or a count that does not match means the point has no value, and it stays in the source.
- Counts and range members are computed off the UI thread. The UI only polls.
- Split is refused while edit jobs run ("Wait for running edits", `clone_reason`).
- Run cargo through the wrapper and check `new windows during run: 0`:
  `powershell -NoProfile -ExecutionPolicy Bypass -File .shots\handoff\hrun.ps1 C:\Users\eugenio\dev\project-cirrus\.shots\handoff\r12.log cargo '<args>'`
- Commit only with the user's go-ahead. `crates/cirrus-core/examples/` is never committed. The `git commit` lines below name the subject only.
- "Adds up" means kept points (not in a deletion class). The Scene row and Inspector show the cache total and do not drop after a deletion, as before Plan 2; tests count kept points.
- Each task updates `PROGRESS.md` in its own commit.

## Review Focus

- A split of a part: the group members are in the part's numbering and are lifted with `octree.mask()` before `open_part`.
- One part fails to open (its mask does not fit): the others arrive, the "Split failed: …" message shows, and one Ctrl Z brings back every point and removes the parts that arrived.
- The cloud changes while the job runs (a class eye, a clip box, a finished edit): its result is not used. The class dialog restarts its count; the range split says "The cloud changed; split again."
- A deletion class that is shown: its points are not listed and do not move.
- A committed layer with no ops: the export report and the Deleted rows still read sensibly.

---

### Task 1: Select points of a class

**Files:** `crates/cirrus-core/src/edits/layer.rs`, `edits/select.rs`, `register/sample.rs`; `crates/cirrus-app/src/scene.rs` (`commit_selection` shape name), `export.rs` (`kind_text`), `app/select_dialog.rs`, `app/class_tree.rs`; tests `crates/cirrus-core/tests/edit_select.rs`, `class_tree.rs`

**Produces:**
- `LayerKind::Class(ClassIndex)`: matches a point whose **effective** class is that index. `hit` takes the point's class (it is already in `select_node`).
- `check_region` refuses `Class` as it refuses `Filter`, and `in_region` returns false for it.
- The Classes panel row menu gets **Select points**. It runs `scene.select_only(key)`, then `scene.select(key, SelectOp::Add(LayerKind::Class(index)), true)`, then `restart_selection`, on the selected cloud. It is disabled when the class is hidden ("Show the class first") or when there is not exactly one selected cloud ("Select one cloud first").

- [ ] Failing tests: `class_op_selects_only_that_effective_class`, `region_refuses_a_class_op`, `select_points_starts_a_pending_selection_of_the_class`, `select_points_is_disabled_on_a_hidden_class`
- [ ] Run `'test -p cirrus-core --test edit_select'` and `'test -p cirrus-app class_tree'`: FAIL
- [ ] Implement, run again: PASS
- [ ] Commit `feat: select the points of a class`

### Task 2: Several parts as one step

**Files:** `crates/cirrus-app/src/app/split.rs`, `scene.rs`, `edits.rs`

**Produces:**
- `CirrusApp::free_name(&self, candidates: impl Iterator<Item = String>) -> String`: the first name that no open, shelved or pending cloud, or earlier name of the same batch, uses. This is the `taken` loop moved out of `split_selection`, which now calls it.
- `Scene::add_split_deletions(&mut self, key: CloudKey, deletions: Vec<(String, Members)>) -> Vec<u64>`: for each entry it adds a hidden, non-exported deletion class named `Split off — <name>` and an `Active`, complete layer with no ops and those members, and it queues the node reloads. It then pushes **one** `EditCommand::Group` of the `AddLayer`s and calls `mark_dirty`.
- `CirrusApp::split_groups(&mut self, source: CloudKey, groups: Vec<(String, Members)>)`: `groups` are in the source's own numbering. In order, it:
  1. Refuses with `clone_reason`, or with "Clear the selection first" while `scene.selection` is set.
  2. Takes `active_layers` **before** the deletion.
  3. Lifts each group with `.lift(octree.mask().map(Arc::as_ref))`.
  4. Calls `add_split_deletions`.
  5. Calls `open_part` for each group with `join: Some(its layer)`.
- `EditStack::fingerprint` becomes `pub(crate)`, for Task 3's snapshot.

- At most 32 opens can be queued (`REQUEST_QUEUE_CAPACITY`). Parts that do not fit wait in the app and are submitted as room frees, as `submit_scene_clouds` retries. A full queue never counts as a failed part.
- Undo while parts are still opening, then redo, must leave every point in the source or in a part. Single **Split** has this gap today (a part discarded at Ready, deletion restored by redo); fix it in the shared code.

- [ ] Failing tests: `more_parts_than_the_open_queue_all_arrive`, `undo_then_redo_while_opening_loses_no_point`, `two_classes_of_one_name_get_two_names`, `two_parts_are_one_undo_step` (undo, redo, undo: clouds and kept counts each time), `one_failed_part_keeps_the_others_and_one_ctrl_z_restores_all`, `groups_of_a_part_map_to_cache_numbering`, `split_groups_refuses_a_pending_selection`, `split_groups_waits_for_running_edits`; the existing `split` tests still pass
- [ ] Run `'test -p cirrus-app split'`: FAIL, then implement: PASS
- [ ] Commit `feat: split several parts as one undo step`

### Task 3: Group the eligible points off the UI thread

**Files:** `crates/cirrus-core/src/edits/select.rs`, `edits/mod.rs`; `crates/cirrus-app/src/scene.rs`, new `crates/cirrus-app/src/app/split_by.rs`; tests `crates/cirrus-core/tests/edit_select.rs`

**Produces:**
- `cirrus_core::edits::group(octree: &Octree, spec: &LayerSpec, effective: &(dyn Fn(&str, &NodeData) -> Vec<ClassIndex> + Sync), key: &(dyn Fn(&str, &NodeData, &[ClassIndex]) -> Result<Vec<Option<u32>>> + Sync), cancel: &CancelToken, publish: &(dyn Fn(&BTreeMap<u32, u64>) + Sync)) -> Result<BTreeMap<u32, Members>>`. Only the eligibility fields of `spec` are read (`visible`, `clip`, `scene_clip`). `key` gives each point's group, and `None` leaves the point out. `publish` gets each node's per-group counts as the node finishes.
- `Scene::eligibility(&self, key: CloudKey) -> Option<LayerSpec>`: the visible classes and clip boxes exactly as `refresh_selection` builds them, which now uses it. `ops` is empty.
- In `split_by.rs`: `struct GroupRun { job: FileJob<BTreeMap<u32, Members>>, cancel: CancelToken, counts: Arc<Mutex<BTreeMap<u32, u64>>>, input: SplitInput }`, and `#[derive(PartialEq)] struct SplitInput { cloud: u64, spec: LayerSpec, layers: Vec<(u64, LayerState, bool)> }`, taken from `eligibility` and `fingerprint(cloud, u64::MAX)`. Effective classes come from a clone of `scene.edits`, via `merged(cloud, node, &base_classes(data), scene.selection)`. Closing the dialog sets `cancel`.

- [ ] Failing core tests: `group_counts_eligible_points_by_key`, `group_leaves_hidden_and_clipped_points`, `group_reads_a_masked_octree_in_its_own_numbering`
- [ ] Run `'test -p cirrus-core --test edit_select'`: FAIL, then implement: PASS
- [ ] Commit `feat: group eligible points in a background job`

### Task 4: Split by class

**Files:** `app/split_by.rs`, `commands.rs` (`Command::SplitByClass`, registry id 55, Classes menu after `NewClass`), `app.rs` (`command_state`, `run_command`), `app/panels.rs` (`RowAction::SplitByClass`)

The dialog opens on the selected cloud (Classes menu) or on the row's cloud (Scene row menu). It starts a `GroupRun` whose `key` is the class, or `None` for a class `>= FIRST_DELETION_INDEX`. While the counts fill in, it lists one checkbox per class with its count. It restarts the run when `SplitInput` no longer matches. **Split** is enabled once the run has finished, at least one class is ticked and at least one is unticked. It calls `split_groups` with the ticked classes, named `<source> <class name>`.

- [ ] Failing tests: `split_by_class_of_two_classes_adds_up` (part counts plus the source's equal the original; one Ctrl Z restores everything), `one_class_stays_unticked`, `hidden_and_clipped_points_stay_in_the_source`, `deletion_classes_are_not_listed`, `a_changed_cloud_restarts_the_count`, `class_parts_survive_save_and_reopen`; update the two command registry tests
- [ ] Run `'test -p cirrus-app split_by'`: FAIL, then implement: PASS
- [ ] Commit `feat: split a cloud by class`

### Task 5: Split by range of a field

**Files:** `app/split_by.rs`, `app/panels.rs` (`RowAction::SplitByRange`)

The Scene row menu shows **Split by range of *field*…** when the cloud shows a field. It is enabled only for a field with a `.field` file. The dialog has **Low** and **High**, which default to `Shown.low` and `Shown.high`, and the line "Points with no value stay in the source." **Split** starts a `GroupRun`. Its `key` opens the `FieldFile` once in the job and, per node, runs `values(node)`, then `octree.compact(node, values)`. It gives `Some(0)` when `low <= v && v <= high` and the class is below `FIRST_DELETION_INDEX`, and `None` otherwise, which includes NaN and a count that does not match. When the job finishes and `SplitInput` still matches, the dialog calls `split_groups` with one group named `<source> <field> range`. If the input no longer matches, it says "The cloud changed; split again." The dialog shows progress and has Cancel while the job runs.

- [ ] Failing tests: `split_by_range_keeps_only_values_inside` (acceptance: no point outside Low to High and no NaN in the part), `points_without_a_value_stay_in_the_source`, `range_of_a_part_reads_cache_numbered_values`, `a_shown_deleted_point_in_range_stays_deleted`, `range_is_disabled_without_a_field_file`, `range_part_keeps_its_field_after_save_and_reopen`
- [ ] Run `'test -p cirrus-app split_by'`: FAIL, then implement: PASS
- [ ] Commit `feat: split a cloud by range of a field`

### Task 6: Docs, gate and real app

**Files:** `docs/site/src/tools/select.md` ("Splitting a cloud": by class, by range, what stays in the source, Clone first), `docs/site/src/tools/classify.md` (Classes panel: **Select points**), `docs/plans/round-12/PROGRESS.md`

- [ ] Write the docs
- [ ] Full gate (`.shots\handoff\gfinal.ps1`) and `'test -p cirrus-app -- --ignored --test-threads=1'`: `0 failed`
- [ ] Real app (ask before taking the screen): open a classified cloud. **Select points** on a class, then Delete, then Ctrl Z. **Split by class** with two classes ticked: the counts fill in and the UI stays responsive. Ctrl Z once, then redo. Show a field, **Split by range**, save, close and reopen: the parts and their field come back. Take a full-window screenshot.
- [ ] Commit `docs: split by class and by range`
