# Merge Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Two or more clouds merge into one new cache that keeps every attribute and scalar field and records which cloud each point came from; the merged cloud's stored fields show in Display > Scalar; Split by source takes it apart again.

**Architecture:** A new `PointSource` in `cirrus-core` reads an octree as it is shown (transform, edit layers, mask, field files applied) and fills in a union of attributes. The converter is split so it can run on any list of sources, not only files. The app builds the inputs from the scene exactly as export does (`ExportSource`), runs the conversion on a job thread like `ExportJob`, then opens the new cache and hides the originals as one undo step. Merged fields and **Source** are float extra attributes of the cache, and Display lists a cache's extra attributes as fields. A merged cache records no source file.

**Tech Stack:** Rust, egui 0.33, egui_kittest, the Potree 2.0 octree writer in `cirrus-core::convert`.

**Spec:** `docs/specs/round-12/split-clone-and-clip-switch.md`, sections "Merge" and "Splitting by class and by scalar field" (Split by source), its Merge acceptance lines, and decisions 9, 10, 11 and 12. Plans 1 to 3 are done.

**Decided here (the spec leaves these open):**
- `Source` labels live in the **Source** attribute's `description` as a JSON array of the input names, index = value (`["station 1","station 2"]`). The legend note and **Split by source** read it. If an input already has an attribute called `Source`, the new one is called `Source 2`, then `Source 3`.
- A point without a colour is `[32768; 3]`, without intensity `0`, without a normal `[0.0; 3]`, without a class `0`, and without a field value `NaN`.
- A cloud with every point deleted still takes a **Source** value (its name stays in the list) and contributes no points. If no cloud has a point, Merge refuses: "Nothing to merge".
- A scalar field's unit is not kept; a stored field has no unit.
- Stored fields get the scene id `STORED_FIELD_BIT | (fnv1a64(name) & !STORED_FIELD_BIT)` with `STORED_FIELD_BIT = 1 << 63`, so a saved `Shown` finds them again. `HAG_FIELD` is `u64::MAX` and is never a stored id.
- **Split by range** stays limited to fields with a `.field` file; a stored field shows "Only a field saved to a file can split a cloud".
- A merged cache refuses writes with "{path} is a merged cloud with no source file. Export it first." (parts keep their own wording).

## Global Constraints

- Merge takes every point the clouds still have: deleted points are out; hidden classes and clip boxes are ignored (decision 12). Each cloud's transform is applied.
- Attributes are the union of the inputs', not the intersection. Fields with one name become one field. Fields that are not current, or are preview only, are left out as export leaves them out, and the dialog lists them.
- Inputs are taken as they are when Merge starts. If `<name>.octree` or `<name>.octree.partial` exists in the folder, Merge refuses and says which; nothing existing is overwritten.
- The merged cache's `metadata.sources` is empty. No code may index `sources[0]` of a cache.
- Merge waits for incomplete edit layers of its inputs, as export does ("Merge waiting for edits"), and runs with `open_manager.conversion_memory_budget` and `conversion_threads`.
- One undo step: Ctrl Z removes the merged cloud and shows the originals; the cache stays on disk. Redo brings both back.
- Run cargo through the wrapper and check `new windows during run: 0`:
  `powershell -NoProfile -ExecutionPolicy Bypass -File .shots\handoff\hrun.ps1 C:\Users\eugenio\dev\project-cirrus\.shots\handoff\r12.log cargo '<args>'`
- Commit with the user's go-ahead only. `crates/cirrus-core/examples/` is never committed. The `git commit` lines name the subject only.
- Each task updates `PROGRESS.md` in its own commit.

## Review Focus

- A cloud with every point deleted: no points, still named in **Source** (test in Task 2; the dialog says so in Task 6).
- Merging a part, and merging a clone with its source: only the part's points; the clone duplicates, as asked (Task 2).
- A transform with scale and rotation: normals rotate and stay unit length; positions match export's (Task 1).
- Cancel, or an error, mid-merge: no `<name>.octree` and no `<name>.octree.partial` is left (Task 5).
- Clouds so far apart the i32 position range overflows, or a name that is not a valid folder name: a clear message, no job left in the list (Tasks 5 and 6).

---

### Task 1: A point source that reads an octree as shown

**Files:** new `crates/cirrus-core/src/source/octree.rs`; `source/mod.rs` (`AttributeSet::union`, exports); test `crates/cirrus-core/tests/merge_source.rs`

**Produces:**
- `pub struct MergeInput { pub name: String, pub cloud: ExportCloud, pub fields: Vec<(String, PathBuf)> }`: `fields` are the current whole-cloud fields, name and file, oldest first; the newest of a name wins.
- `pub fn octree_info(input: &MergeInput) -> SourceInfo`: `path` is the octree folder, `num_points` counts the kept points of the mask's octree before deletions, `extras` are the octree's extra attributes then the field names not already in it.
- `AttributeSet::union(infos: &[SourceInfo]) -> AttributeSet`: every attribute any input has, extras in first-appearance order; classification as `intersect` already does.
- `pub struct OctreeSource` with `OctreeSource::new(input: MergeInput, set: &AttributeSet, source: Option<(String, f32)>) -> Result<OctreeSource>` and `impl PointSource`. `source` is the name of the **Source** extra, which is in `set.extras`, and its constant value for every point of this input (Task 2 picks the name). Batches hold exactly the attributes of `set`, in the defaults of the decisions above, in world coordinates computed from the quantised positions and `local_to_world` as `export_las` does. Points whose effective class is `>= 256` are left out. Classification is the effective class as `u8`. Normals are rotated by the rotation part of the matrix and renormalised.

- [ ] Failing tests: `world_positions_match_the_transform`, `deleted_points_are_left_out`, `effective_class_after_a_layer`, `normals_rotate_and_stay_unit`, `a_missing_attribute_is_filled_by_the_union` (colour grey, intensity 0, zero normal, NaN field), `a_field_value_follows_its_point_in_a_masked_octree`, `the_newest_field_of_a_name_wins`, `union_keeps_every_extra_in_order`
- [ ] Run `'test -p cirrus-core --test merge_source'`: FAIL, then implement: PASS
- [ ] Commit `feat: read an octree as a point source`

### Task 2: Convert any sources, and `merge_clouds`

**Files:** `crates/cirrus-core/src/convert/mod.rs`, `source/mod.rs`, new `crates/cirrus-core/src/merge.rs`, `lib.rs`; tests `crates/cirrus-core/tests/merge.rs`

**Produces:**
- The body of `convert_in_pool` becomes `convert_sources(opts: &ConvertOptions, open: &(dyn Fn() -> Result<Vec<Box<dyn PointSource>>> + Sync), attrs: AttributeSet, fingerprints: Vec<SourceFingerprint>, descriptions: &BTreeMap<String, String>, progress, cancel) -> Result<ConvertReport>`. `convert` calls it with the file opener, `AttributeSet::intersect`, the file fingerprints and no descriptions. `open` is called again for a deeper chunk level, as the file inputs are now. `descriptions` are copied onto the written attributes after the statistics. Behaviour of `convert` does not change.
- `pub struct MergeOptions { pub name: String, pub output: PathBuf, pub source_field: bool, pub memory_budget: Option<u64>, pub threads: Option<usize> }`.
- `pub fn merge_clouds(inputs: Vec<MergeInput>, opts: &MergeOptions, progress: ProgressFn, cancel: &CancelToken) -> Result<ConvertReport>`: builds `SourceInfo`s, the union set (plus the **Source** extra when ticked, named as decided), opens an `OctreeSource` per input, writes `metadata.sources = []` and the **Source** description, and sets `NormalsMode::Off`. It refuses an existing `output` or `<output>.partial`, and an empty merge ("Nothing to merge"). On `Cancelled` or any error it removes `<output>.partial`.

- [ ] Failing tests: `the_existing_convert_tests_still_pass`, `three_clouds_add_up` (one has a deletion, two have a field the third lacks: point total is the sum of the kept points, the field is NaN on the third cloud's points, **Source** is 0, 1 and 2 on the right points), `a_cloud_with_every_point_deleted_still_numbers_its_source`, `an_existing_source_attribute_makes_source_2`, `merged_cache_has_no_sources_and_describes_source`, `merging_a_part_takes_only_its_points`, `cancel_leaves_no_partial`, `nothing_to_merge_is_refused`, `an_existing_output_is_refused_untouched`, `nan_values_do_not_set_the_attribute_range`
- [ ] Run `'test -p cirrus-core --test merge'` and `'test -p cirrus-core'`: FAIL, then implement: PASS
- [ ] Commit `feat: merge clouds into a new cache`

### Task 3: Stored fields in Display

**Files:** `crates/cirrus-app/src/analysis.rs`, `app/fields.rs`, `app/panels.rs` (field list, legend note), `scene.rs` if the id needs a home; tests in `app/fields.rs`

**Produces:**
- `pub const STORED_FIELD_BIT: u64`, `pub fn stored_field_id(name: &str) -> u64`, `pub fn is_stored(id: u64) -> bool` in `analysis.rs`.
- `Scene`/app helper `stored_fields(cloud: &CloudState) -> Vec<(u64, String, [f32; 2])>`: the extra attributes of `cloud.metadata` with their id, name and `[min, max]`.
- `ScalarControls.fields` lists a cloud's stored fields after its analysis fields. A stored field is shown through a `ScalarOverlay` that reads `data.extras` by name into the same `NodeValues` map `sync_fields` already prunes, so histogram and clamp work unchanged. Default clamp is the attribute's range.
- With **Source** shown, the legend note reads the description array: `0 station 1 · 1 station 2`.
- Saved scenes: `Shown.field` of a stored id survives save and reopen; an id whose attribute is gone from the cache shows no field, like a missing record.

- [ ] Failing tests: `display_lists_a_caches_extra_attributes`, `a_stored_field_colours_by_its_values`, `nan_values_are_grey_in_a_stored_field`, `a_shown_stored_field_survives_save_and_reopen`, `a_part_lists_the_fields_of_its_cache`, `the_source_note_names_the_values`, `an_las_with_extra_bytes_lists_them` (a LAS converted with an extra byte shows it)
- [ ] Run `'test -p cirrus-app fields'`: FAIL, then implement: PASS
- [ ] Commit `feat: list a cache's extra attributes as fields`

### Task 4: A merged cache is never rewritten

**Files:** `crates/cirrus-app/src/open_jobs.rs`, `app/parts.rs` (`protected_caches`), `app.rs`, `export.rs` (`file_lines`, `source_section`)

**Produces:**
- `enum ProtectReason { Parts, Merged }`; `OpenManager::set_protected(Vec<(PathBuf, ProtectReason)>)`; `protected_error` words each case. `protected_caches` also returns every open, shelved or opening cloud whose `metadata.sources` is empty, with `Merged`.
- Every conversion path that would write such a cache is refused: **Rebuild cache** (already disabled), opening its folder with **Recompute normals** or **Estimate normals**, and an automatic rebuild of a changed source. `export.rs` reports "Octree: `path`, no source file" for an empty list. Search `sources\[0\]` and `.sources.first` in `crates/` and fix what assumes a first source.

- [ ] Failing tests: `a_merged_cache_refuses_recompute_normals`, `a_merged_cache_refuses_estimate_normals`, `a_merged_cache_opens_as_it_is`, `rebuild_stays_disabled_with_its_reason`, `the_report_names_a_cache_without_sources`, `parts_keep_their_own_refusal_text`
- [ ] Run `'test -p cirrus-app open_jobs'` and `'test -p cirrus-app export'`: FAIL, then implement: PASS
- [ ] Commit `fix: never write over a cache that has no source`

### Task 5: The merge job

**Files:** new `crates/cirrus-app/src/merge_job.rs`, `lib.rs`; tests in the new file

**Produces:**
- `pub struct MergeRequest { pub sources: Vec<ExportSource>, pub name: String, pub folder: PathBuf, pub source_field: bool, pub memory_budget: u64, pub threads: usize }` and `pub fn merge_inputs(request: &MergeRequest, layers: &[EditLayer]) -> Vec<MergeInput>` (the layers each source has, Active only, as `export.rs` filters them).
- `pub enum MergeEvent { Waiting, Progress { done: u64, total: u64 }, Finished { output: PathBuf, points: u64 }, Failed(String), Cancelled }`.
- `pub struct MergeJob` with `start(request, stack: EditStack, wake) -> Result<MergeJob, String>`, `cancel()`, `poll() -> Vec<MergeEvent>`, and a `Drop` that cancels and joins, all as `ExportJob` has them. It waits for incomplete layers of its sources, then calls `merge_clouds`. Progress is the converter's, mapped to `done/total`.
- `pub fn merge_conflict(folder: &Path, name: &str) -> Option<PathBuf>`: the existing `<name>.octree` or `<name>.octree.partial`.
- `pub fn estimate(sources: &[ExportSource]) -> (u64, u64)`: points and bytes, from the octrees' record sizes.

- [ ] Failing tests: `a_job_writes_the_merged_cache` (three sources, with a deletion), `merge_waits_for_incomplete_edits`, `cancel_leaves_the_folder_as_it_was`, `an_existing_octree_is_refused_before_starting`, `a_dead_thread_fails_the_job_once`, `positions_too_far_apart_fail_with_a_message`, `the_estimate_counts_kept_points_only`
- [ ] Run `'test -p cirrus-app merge_job'`: FAIL, then implement: PASS
- [ ] Commit `feat: run a merge on a job thread`

### Task 6: Dialog and commands

**Files:** `crates/cirrus-app/src/commands.rs` (`Command::MergeClouds`, id 56; Edit menu after `CloneCloud`), `app.rs` (`command_state`, `run_command`, `merge` and `merge_dialog` fields), new `app/merge_dialog.rs`, `app/panels.rs` (`RowAction::Merge`, folder row action), `app/menu_model.rs` if the menu needs it; tests in `app/merge_dialog.rs` and the two command registry tests

**Produces:**
- `Command::MergeClouds` enabled with two or more selected clouds that have an octree ("Select two or more clouds"), and refused while edits fill ("Wait for running edits") and while another merge runs ("A merge is running"). The Scene row menu shows **Merge N clouds…** for a multi-selection; a folder row shows **Merge clouds in folder…** (its clouds, in tree order, with at least two).
- The dialog as in the spec: **Name** (first cloud's name), **Save to** (first cloud's folder, **Choose…**), the **Source** checkbox with the numbered list in Scene order, **Fields** line (count in all, count not in every cloud; the left-out ones in a tooltip), **Colour** line naming clouds without colour, an estimate line ("About 42 M points, about 1.3 GB"), and the refusal text from `merge_conflict` under the name. **Merge** is disabled with an empty or conflicting name. Esc and **Cancel** close it. Starting it adds a row to `jobs` under `MERGE_JOB` with Cancel.

- [ ] Failing tests: `merge_needs_two_clouds`, `the_dialog_fills_name_and_folder_from_the_first_cloud`, `fields_line_counts_fields_missing_from_some_clouds`, `colour_line_names_clouds_without_colour`, `an_existing_octree_disables_merge_and_says_so`, `a_folder_merges_its_clouds_in_tree_order`, `a_running_merge_blocks_another`, `the_job_row_cancels_the_merge`, `a_cloud_with_every_point_deleted_is_noted_in_the_dialog`, `an_invalid_file_name_disables_merge`; update the two command registry tests
- [ ] Run `'test -p cirrus-app merge'` and `'test -p cirrus-app commands'`: FAIL, then implement: PASS
- [ ] Commit `feat: merge dialog and commands`

### Task 7: Open the result, hide the originals

**Files:** `crates/cirrus-app/src/undo.rs`, `scene.rs`, `app.rs` (`poll_merge`), `app/merge_dialog.rs`

**Produces:**
- `EditCommand::HideClouds { keys: Vec<CloudKey> }`: undo shows them, redo hides them. `touches` lists its keys.
- On `MergeEvent::Finished`, `poll_merge` opens `output` with `OpenRequest::Existing`; when it is ready the merged cloud is added next to the first original in the tree, selected, with **Source** shown if ticked, and the originals are hidden. `AddCloud` and `HideClouds` are one `EditCommand::Group`. The status line says "Merged. Originals are hidden · Ctrl Z". If an original was closed meanwhile it is skipped; if all were, the merged cloud is added alone.
- A failed or cancelled merge changes nothing in the scene and shows "Merge failed: …" or "Merge cancelled.".

- [ ] Failing tests: `a_finished_merge_adds_the_cloud_and_hides_the_originals`, `ctrl_z_removes_the_merged_cloud_and_shows_the_originals` (undo, redo, undo; the cache stays on disk), `a_closed_original_is_skipped`, `a_failed_merge_changes_nothing`, `the_merged_cloud_shows_source_when_ticked`, `a_merged_cloud_keeps_its_fields_through_save_and_reopen` (acceptance), `merged_cloud_is_a_protected_cache`
- [ ] Run `'test -p cirrus-app merge'` and `'test -p cirrus-app --test scene_roundtrip'`: FAIL, then implement: PASS
- [ ] Commit `feat: open a merged cloud and hide its originals`

### Task 8: Split by source

**Files:** `crates/cirrus-app/src/app/split_by.rs`, `app/panels.rs` (`RowAction::SplitBySource`), `commands.rs` if a command is wanted

**Produces:**
- The Scene row menu shows **Split by source** when the cloud's cache has an extra attribute whose description is a JSON array of strings (the **Source** attribute, whatever it is called). It uses `cirrus_core::edits::group` with a `key` that reads the cloud's **Source** extra per node (`round`, NaN gives `None`), then `split_groups` with one group per value, named after the input. The checks of Split by class apply (pending selection, running edits, hidden classes and clipped points stay). The last group may take every point: Split by source leaves the source with what it did not move, which can be nothing; that is allowed here, unlike Split by class, because the merged cloud is meant to be taken apart.

- [ ] Failing tests: `split_by_source_gives_one_part_per_input` (counts add up; names are the input names; one Ctrl Z restores everything), `split_by_source_of_a_part_reads_cache_numbered_values`, `the_entry_is_absent_without_a_source_field`, `a_name_that_is_taken_gets_a_number`, `source_parts_survive_save_and_reopen`
- [ ] Run `'test -p cirrus-app split_by'`: FAIL, then implement: PASS
- [ ] Commit `feat: split a merged cloud by source`

### Task 9: Docs, gate and real app

**Files:** new `docs/site/src/tools/merge.md` and its `SUMMARY.md` line, `docs/site/src/files.md` (a merged cache has no source and is never rebuilt; saved parts are lost when a cache is rebuilt), `docs/site/src/tools/select.md` (Split by source), `docs/plans/round-12/PROGRESS.md`

- [ ] Write the docs: the dialog, what is merged, fields and **Source**, where fields live, hidden originals and Ctrl Z, no overwriting, the limits (no unit on stored fields, Split by range only for fields with a file)
- [ ] Full gate (`.shots\handoff\gfinal.ps1`) and `'test -p cirrus-app -- --ignored --test-threads=1'`: `0 failed`
- [ ] Real app (ask before taking the screen; keep the window left of any always-on-top window, which blocks clicks you cannot see): merge the drone copy with the Ground part and a clone; check **Source** in Display, the legend note, **Split by source**, save, close, reopen. Take a full-window screenshot.
- [ ] Commit `docs: merge`
