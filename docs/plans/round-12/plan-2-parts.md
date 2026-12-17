# Parts: Split and Clone Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development to implement this plan task by task. Steps use checkbox (`- [ ]`) syntax.

**Goal:** Split and Clone are immediate, write no file, undo in one step and survive save and reopen.

**Architecture:** A part is a second `Octree` handle on the same cache with a **mask inside the reader**: its nodes hold only its own points, renumbered from 0. Drawing, picking, every analysis, export, counts and bounds all read through `Octree`, so none of them needs to know about parts. Only two things keep the cache's own numbering: the mask and `.field` files.

**Tech Stack:** Rust, egui 0.33, wgpu.

**Spec:** `docs/specs/round-12/split-clone-and-clip-switch.md`, sections "Parts" to "Removing and exporting". Split by class, Split by range and Select points are plan 3; Merge is plan 4.

**Departure from the spec:** "Constraints" suggests a reserved hidden class. The reader mask replaces it (the spec leaves the representation to the plan): half the readers never look at classes, and counts and bounds come from metadata.

## Global Constraints

- A point outside a part's mask does not exist for that cloud: not drawn, picked, snapped, selected, filtered, analysed, registered, measured, counted or exported.
- A mask is a `Members` keyed by node name in **cache** record indices, never changed after the part is made. A clone of a whole cloud has no mask.
- Edit layers of a part are in the part's own numbering. `.field` files are always in the cache's numbering and are never copied for a part.
- Split: under 2 s for 1 M points, no file created. Names `<source> split <n>` and `<source> copy`.
- Scene version 5; versions 1 to 4 open as before. Mask file `<cloud id>.part` in `<scene name>.cirrus-edits/`.
- Refusal text while a part uses a cache: "Export or remove its parts first."
- Part row tooltip: "Part of *source*, saved only in the scene".
- Run cargo through the wrapper and check `new windows during run: 0`:
  `powershell -NoProfile -ExecutionPolicy Bypass -File .shots\handoff\hrun.ps1 C:\Users\eugenio\dev\project-cirrus\.shots\handoff\r12.log cargo '<args>'`
- Commit only with the user's go-ahead. `crates/cirrus-core/examples/` is never committed. The `git commit` lines below name the subject only.
- Tasks 1 to 5 change no behaviour a user can see. Nothing is committed to `main` between Task 7 and Task 9 (a part that cannot be saved or protected).

## Review Focus

- A node where a part has no points at all, the root included: opens, draws, colours by elevation, no panic.
- Split of a split: the second mask is mapped back to cache numbering.
- Split while an edit or filter job is still running: refused ("Wait for running edits"), or copied layers would be incomplete.
- Source removed from the scene, then saved and reopened: the part still opens with its fields.
- **Save as** to a new name while a part is unresolved: its `.part` file goes with the scene.

---

### Task 1: Mask in the reader

**Files:** `crates/cirrus-core/src/reader/octree.rs`, `crates/cirrus-core/src/edits/members.rs`, test `crates/cirrus-core/tests/mask.rs`

**Produces:**
- `Octree::apply_mask(&mut self, mask: Arc<Members>) -> crate::Result<()>`: errors if a masked node is missing or its `points` differs from the cache's count.
- `Octree::mask(&self) -> Option<&Arc<Members>>`
- `Octree::compact(&self, node: &str, values: Vec<f32>) -> Vec<f32>`: keeps the masked entries when `values.len()` is the cache count; otherwise returns them unchanged.
- `Members::lift(&self, outer: Option<&Members>) -> Members`: indices in the numbering of `outer`'s parent (part numbering to cache numbering). `None` is identity.
- `Members::restrict(&self, mask: &Members) -> Members`: cache numbering to the mask's numbering, dropping points outside it.

Rules: `node()` reports the kept count; byte ranges are validated and read with the raw count (`node_byte_range` takes the raw slot). `read_node` and `read_positions` return kept records only. `metadata()` of a masked octree has `points`, the position attribute's `min`/`max` and the classification histogram recomputed; `bounding_box` stays.

- [ ] Write failing tests: `masked_reader_returns_only_members` (positions, `num_points`, `metadata().points`, tight bounds), `empty_node_reads_empty`, `lift_and_restrict_round_trip` (`x.restrict(&m).lift(Some(&m)) == x` for `x` inside `m`), `apply_mask_rejects_a_changed_cache`
- [ ] Run `'test -p cirrus-core --test mask'`: FAIL
- [ ] Implement
- [ ] Run again: PASS
- [ ] Commit `feat: point mask in the octree reader`

### Task 2: Every reader sees the mask

**Files:** test `crates/cirrus-core/tests/mask_jobs.rs`; app test in `crates/cirrus-app/tests/` for loaded-node paths

**Consumes:** `apply_mask`.

One fixture: two point groups with far-apart positions; the mask keeps one. Each case fails if a dropped point is read.

- [ ] Core cases: `export` (point count), `c2c` compared and reference, `m3c2`, `thin_overlaps`, `detect_planes`, `ground`, `vegetation`, `features`, section `extract_cloud`, `flatness`, snap `gather`, register `load`
- [ ] App cases: `c2c_loaded`, field histogram, GPU pick of a dropped position finds nothing
- [ ] `grep -rn 'octree.bin\|Octree::open' crates --include=*.rs`: every non-test hit either goes through the masked handle or is listed here with why not
- [ ] Run `'test -p cirrus-core --test mask_jobs'`: PASS with no production change expected; fix any reader that fails
- [ ] Commit `test: every point reader honours the mask`

### Task 3: Fields shared between clouds

**Files:** `crates/cirrus-core/src/field.rs`, writers in `c2c_job.rs`, `features_job.rs`, `flatness_job.rs`, `app/fields.rs`; readers `app/fields.rs`, `app/export_dialog.rs`, `cirrus-core/src/export.rs`; `analysis.rs`, `scene.rs`

**Produces:**
- `FieldWriter::create(path, header, octree: &Octree) -> Result<FieldWriter>`: node table has cache counts; `write(node, start, values)` takes the octree's own numbering and scatters into cache positions; other points stay NaN.
- Every `FieldFile::values` caller passes the result through `octree.compact`.
- `FieldRecord.shared: Vec<u64>` (`#[serde(default)]`): further persistent cloud ids that show the field. `Scene::cloud_fields` includes them; a saved scene keeps a field while any of its clouds is saved.

- [ ] Failing tests: `field_written_on_a_part_reads_back_on_part_and_source`, `shared_field_is_one_file_after_save`, `remove_run_clears_the_field_from_both_clouds`
- [ ] Implement, run `'test --workspace'`: PASS
- [ ] Commit `feat: scalar fields shared by clouds of one cache`

### Task 4: Open a part

**Files:** `crates/cirrus-app/src/scene.rs`, `app.rs`, new `app/parts.rs`

**Produces:**
- `CloudState.part: Option<Part>` with `struct Part { source_name: String }` (the mask lives in the octree).
- `struct NewPart { source: CloudKey, name: String, mask: Option<Arc<Members>>, layers: Vec<LayerSpec and Members> }`
- `CirrusApp::open_part(NewPart)`: submits `OpenRequest::Existing(output_path)` through `OpenManager`, so the part holds its own read lease and `CloudKey`. At Ready, **before** `engine.attach`: `apply_mask`, then `cloud.metadata = octree.metadata().clone()`.
- The new cloud sits after its source in the same folder, is selected, and starts with the source's view, transform, cloud clip box and shown field (appended to `FieldRecord.shared`). Measurements, transform history and registration records start empty.
- Each copied layer gets a new `id`; a deletion target (`>= 256`) gets its own new deletion class; `Members` are restricted to the mask.

- [ ] Failing tests: `a_part_copies_view_and_edits`, `restoring_on_the_part_leaves_the_source`, `part_counts_and_bounds_are_the_masks`
- [ ] Implement, run `'test -p cirrus-app parts'`: PASS
- [ ] Commit `feat: open a part of a cloud`

### Task 5: Undo adding a cloud

**Files:** `undo.rs`, `scene.rs`, `app.rs`

**Produces:** `EditCommand::AddCloud { key }`. Undo moves the `CloudState` and its tree place into `Scene.shelved: HashMap<CloudKey, Shelved>` without calling `remove_cloud` (which erases that cloud's history and layers); redo moves it back with the same key, persistent id and layers. The app keeps the octree and the engine attachment; a shelved cloud is not in `scene.clouds`, so it is not drawn or saved. When the redo entry is dropped, `open_manager.close_cloud(key)`.

- [ ] Failing tests: `undo_redo_undo_of_add_cloud` (ids, layers and tree place survive), `a_new_action_closes_the_shelved_cloud`, `a_shelved_cloud_is_not_saved_or_drawn`
- [ ] Implement, run `'test -p cirrus-app undo'`: PASS
- [ ] Commit `feat: undo adding a cloud`

### Task 6: Clone

**Files:** `commands.rs` (`Command::Clone`, Edit menu after `DeleteSelection`), `app.rs`, `app/panels.rs` (row menu)

Enabled with exactly one cloud selected. `NewPart` with the source's own mask (`octree.mask()`), all applied layers, name `<source> copy`, one `AddCloud` step.

- [ ] Failing tests: `clone_copies_edits_and_leaves_the_source`, `clone_of_a_part_keeps_its_mask`, `ctrl_z_removes_the_clone`; update the command registry tests
- [ ] Implement, run `'test -p cirrus-app'`: PASS
- [ ] Commit `feat: clone a cloud without copying points`

### Task 7: Split makes a part

**Files:** `app/split.rs`, `app/panels.rs`, `app/export_dialog.rs` (drop `split_open`)

Order: take the pending selection's members and the source's layers **as they are before** the deletion; `commit_pending(None)`; rename the class "Split off — *name*"; `open_part` with `mask = members.lift(octree.mask())`. The history gets one `EditCommand::Group([AddLayer, AddCloud])`. Delete `split_path` and the export-then-convert path. `split_state` also refuses while edit jobs run: "Wait for running edits".

- [ ] Failing tests: `split_writes_no_file`, `split_then_undo_restores_counts`, `split_of_a_split_keeps_the_right_points`, `split_waits_for_running_edits`
- [ ] Implement, run `'test -p cirrus-app split'`: PASS
- [ ] Commit `feat: split into a part instead of a LAS file`

### Task 8: Scene format 5

**Files:** `scene_file.rs`, `app.rs` (load)

**Produces:** `CloudDto.part: Option<PartDto { file: Option<String>, source_name: String }>`; `SCENE_VERSION = 5`. The mask is written with `write_layer` (a spec with no ops). `save_to` deletes `.part` files no entry names, keeps those of unresolved parts, and copies them on Save as. On load a part is checked **before** it is added: missing or unreadable mask, or a different source identity, leaves it unresolved with a warning, its entry and file untouched. **Relink…** on any cloud of a shared cache relinks all of them.

- [ ] Failing tests: `part_round_trips_with_its_field_and_layers`, `missing_mask_stays_unresolved_and_is_kept`, `changed_cache_does_not_open_a_part`, `save_as_copies_an_unresolved_part`, `version_4_still_opens`
- [ ] Implement, run `'test -p cirrus-app scene'`: PASS
- [ ] Commit `feat: save parts in scene version 5`

### Task 9: A cache with parts is not rewritten

**Files:** `open_jobs.rs`, `app.rs`

**Produces:** `OpenManager::set_protected(paths: Vec<PathBuf>)`, refreshed from open, shelved and unresolved parts; `request_rebuild` and `open_source` (at `acquire_write`) refuse a protected path with "Export or remove its parts first."

- [ ] Failing tests: `rebuild_is_refused_while_a_part_is_open`, `conversion_is_refused_for_an_unresolved_part`, `removing_the_last_part_allows_rebuild`
- [ ] Implement, run `'test -p cirrus-app open_jobs'`: PASS
- [ ] Commit `feat: refuse to rewrite a cache that has parts`

### Task 10: Part row, docs and acceptance

**Files:** `app/panels.rs`, `docs/site/src/files.md`, `docs/site/src/tools/` (split and clone), `docs/plans/round-12/PROGRESS.md`

Part icon on the Scene row with the tooltip; row menu **Export…**. `files.md` says that deleting or rebuilding a cache loses saved parts.

- [ ] Failing test: `a_part_row_says_it_lives_in_the_scene`
- [ ] Implement; run the full gate (`.shots\handoff\gfinal.ps1`) and `'test -p cirrus-app -- --ignored --test-threads=1'`: `0 failed`
- [ ] Real app (ask before taking the screen): split 1 M points, time it, undo, redo, clone, save, reopen, try Rebuild cache; full-window screenshot
- [ ] Commit `docs: parts, split and clone`
