# Export Stored Fields Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task by task. Steps use checkbox (`- [ ]`) syntax.

**Goal:** The Export LAS/LAZ dialog lists every scalar field of the chosen clouds, run fields and fields stored in the cache, and the user ticks the ones to write as extra bytes.

**Architecture:** `ExportCloud.fields` stops being a list of file paths and becomes a list of `FieldSource` (`File(PathBuf)` or `Extra(String)`). `write_cloud` reads a stored field from `NodeData.extras` by name, which is already reduced to the part's mask and needs no `compact`. In the app, `ExportSource.fields` carries the `FieldSource` and `cloud_fields` also returns the cache's stored fields (`stored_fields`, plan 4 Task 3). `ExportDialog.fields: bool` becomes the set of ticked names, drawn as a checkbox list. The rest of the export (transform, classes, deletions, progress) is untouched.

**Tech Stack:** Rust, egui 0.33, egui_kittest, the `las` crate.

**Spec:** `docs/specs/round-13/export-stored-fields.md`.

**Decided here (the spec leaves these open):**
- Only Float x1 extra attributes are stored fields, as in Display. Other extra byte types are not listed.
- A cloud's field that has no values for a node writes NaN, as a missing `.field` node does.
- Ticks are kept by name in `ExportDialog.fields: BTreeSet<String>`; the dialog opens with every listed name ticked the first time and keeps the set after, adding names it has not seen before as ticked. "Seen" names are tracked in a second set so an unticked field stays unticked.
- Truncation: the written name is the first 32 bytes on a char boundary (`padded_32`). If two fields of one export collide after the cut, the later gets ` 2`, ` 3`, with the base shortened to fit 32 bytes.
- A run field and a stored field of one name are one field; the run field wins (spec decision 3).

## Global Constraints

- Run cargo through the wrapper and check `new windows during run: 0`:
  `powershell -NoProfile -ExecutionPolicy Bypass -File .shots\handoff\hrun.ps1 C:\Users\eugenio\dev\project-cirrus\.shots\handoff\r13.log cargo '<args>'`
- Work on branch `r13-export-fields`. Fast-forward `main` and push when the gate passes; no pull request.
- The gate: `cargo fmt --all --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace`.
- Commit with trailer `Co-Authored-By: Claude Sonnet 5.5 <noreply@anthropic.com>`. `crates/cirrus-core/examples/` is never committed.
- Each task updates `docs/plans/round-13/PROGRESS.md` in its own commit.
- A value follows its point: masked octrees, transforms, deleted points.

## Review Focus

- A part of a merged cloud: values of its own points, in order (Task 1).
- A stored field and a run field of one name: one field, the run's values (Task 2).
- A name over 32 bytes, and two names equal after the cut (Task 2).
- Nothing ticked: no extra bytes VLR and no extra bytes in the point format (Task 3).

---

### Task 1: Core reads a stored field

**Files:** `crates/cirrus-core/src/export.rs`, `crates/cirrus-core/tests/export_las.rs`, `crates/cirrus-core/benches/export_las.rs`, `crates/cirrus-core/tests/mask_jobs.rs` (callers of `ExportCloud`)

**Produces:**
- `pub enum FieldSource { File(PathBuf), Extra(String) }` and `ExportCloud.fields: Vec<Option<FieldSource>>`.
- `write_cloud` reads `Extra(name)` from `data.extras` (no `compact`); a missing name or a length mismatch writes NaN.

- [x] Failing tests: `a_stored_field_is_written_as_an_extra_byte`, `a_stored_field_follows_its_point_in_a_part`, `a_stored_field_of_a_cloud_with_a_transform_and_deleted_points`, `a_cloud_without_the_field_writes_nan`, `a_file_field_still_works` (the existing tests, moved to `FieldSource::File`)
- [x] Run `'test -p cirrus-core --test export_las'`: FAIL, then implement: PASS
- [x] Commit `feat: export a field stored in the cache`

### Task 2: The app lists stored fields and names them

**Files:** `crates/cirrus-app/src/app/export_dialog.rs` (`cloud_fields`, `start_export`), `crates/cirrus-app/src/export.rs` (`ExportSource.fields`, the `ExportCloud` mapping, the report)

**Produces:**
- `ExportSource.fields: Vec<(String, String, FieldSource)>` (name, description, source), run fields first then stored fields; a stored field whose name a run field has is left out.
- `fn export_names(fields: &[String]) -> Vec<String>`: the written names, cut to 32 bytes and numbered on collision.
- `cloud_fields` returns stored fields with description "stored in the cache".
- The report's Scalar fields section names the source of each field.

- [x] Failing tests: `stored_fields_join_the_run_fields`, `a_run_field_wins_over_a_stored_field_of_the_same_name`, `long_names_are_cut_and_made_unique`, `the_report_names_where_a_field_came_from`, `a_merged_cloud_exports_its_source_and_fields` (end to end: merge two clouds with `merge_clouds`, export through `ExportJob`, read the LAS back with the `las` crate)
- [x] Run `'test -p cirrus-app export'`: FAIL, then implement: PASS
- [x] Commit `feat: export lists a cache's stored fields`

### Task 3: The Scalar fields list in the dialog

**Files:** `crates/cirrus-app/src/app/export_dialog.rs`, `crates/cirrus-app/tests/ui_snapshots.rs` and its snapshot of the export dialog

**Produces:**
- `ExportDialog.fields: BTreeSet<String>` (ticked) and `seen: BTreeSet<String>`; `fields_checkbox` is replaced by `fields_list` with a row per field, **All** and **None**, "in 2 of 3 clouds" notes, greyed skipped fields with their reason, and the written name in the tooltip when it was cut or numbered.
- `start_export` writes only the ticked names.

- [ ] Failing tests: `the_list_shows_every_field_of_the_chosen_clouds`, `all_and_none_set_every_tick`, `an_unticked_field_is_not_exported`, `a_new_field_is_ticked_and_an_unticked_one_stays_off`, `no_fields_means_no_extra_bytes` (reads the LAS header), `a_field_in_some_clouds_says_so`, `a_skipped_field_is_greyed_with_its_reason`; re-record the export dialog snapshot (`UPDATE_SNAPSHOTS=1`)
- [ ] Run `'test -p cirrus-app export_dialog'`: FAIL, then implement: PASS
- [ ] Commit `feat: choose the scalar fields to export`

### Task 4: Docs, gate and real app

**Files:** `docs/site/src/tools/merge.md`, `docs/site/src/files.md`, the export page of the manual (find it under `docs/site/src`), `docs/plans/round-13/PROGRESS.md`, `docs/plans/README.md`

- [ ] Write the docs: the list, All and None, run and stored fields, name cut and numbering, and remove the "export drops stored fields" notes from merge.md and files.md
- [ ] Full gate and `'test -p cirrus-app -- --ignored --test-threads=1'`: `0 failed`
- [ ] Real app (ask before taking the screen; keep the window left of any always-on-top window): merge two clouds, open Export, tick some fields, export, open the LAS in the app and check the fields in Display; take a full-window screenshot
- [ ] Commit `docs: export stored fields`
