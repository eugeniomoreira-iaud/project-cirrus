# Round 08 Progress

Spec: [analyse.md](../../specs/round-08/analyse.md).
Plans are written one at a time, in the order of the spec's section 18:
01 scalar fields and results, 02 C2C on the CPU, then 03 C2C on the GPU
(only if CPU C2C is under 50 M pts/s), 04 M3C2, 05 plane fit and snapping,
06 planes, thinning and acceptance.

Update the row's status and short SHA in the same commit as the task.

Rulings (what — why — cost if wrong) are recorded under each plan.

## Plan 01 — Scalar fields and results

File: [01-scalar-fields-and-results.md](01-scalar-fields-and-results.md)

| # | Task | Status | Commit |
|---|---|---|---|
| 1 | Field file format | done | 782e4df |
| 2 | Scalar clamp `[low, high]` in the renderer | done | abfce3c |
| 3 | Analysis records, scene file and "Not current" | done | 8d9fef0 |
| 4 | Field overlay from the store and the legend | done | e017bb8 |
| 5 | Display popover: Scalar entry, chooser, clamp, histogram | done | 96c35f3 |
| 6 | Analysis rows in Results, Remove with undo | done | 09c4766, b06e200 |
| 7 | LAS extra bytes export | done | 620764f |
| 8 | Design system, manual and snapshots | done | 3b6c53c |

### Plan 01 rulings

- Ruling: the field file's node table is written first, with offsets computed from the octree's node counts, and every value is pre-filled with NaN; tiles then write runs by (node, start) — spec 4 says "table last", but C2C tiles cut across nodes, so values cannot stream node by node, and a preallocated table keeps the spec's header, table, values order — one extra sequential NaN write per field (about 4 bytes per point).
- Ruling: points beyond the clamp draw grey in every Scalar view, registration's residual map included (its legend's grey line now reads `grey: no value or beyond the range`) — spec 5 says beyond-clamp points draw grey and decision 1 forbids a second path — registration users lose the saturated red/blue on residuals beyond d_final; a saturate flag would bring it back.
- Ruling: the Display popover gains a `Scalar` button (row 2: Elevation, Uniform, Scalar) — spec 5 calls it "the existing Scalar entry", but the grid on main has only RGB, Intensity, Class, Elevation, Uniform — none.
- Ruling: the shown field and its clamp live in `Analysis.shown` (per persistent cloud id) and are saved; the cloud's saved colour stays `ColorDto::Rgb` and `restore_cloud` switches it back to Scalar — `ColorMode` is a render type that cannot carry a field id — a scene whose field record is gone opens in the saved fallback mode.
- Ruling: Remove keeps the `.field` file while an `EditCommand::RemoveRun` sits in the undo or redo stack; Save deletes edits-folder `.field` files no record and no command references — spec 4 asks for a trash folder "as edit layers do", but layers have no trash folder (they are pruned at save) and a pruned file could not be redone — a removed field's disk space returns only after the command leaves the history and the scene is saved.
- Ruling: a field file that is missing, or a node absent or of a different length, draws all-NaN (grey) and posts `Scalar field file missing: <name>` — an overlay returning None would feed raw intensity through the ramp — none.
- Ruling: a field is "Not current" only against clouds that are open; a closed reference does not mark it stale — nothing to compare — a field stays unflagged while its reference is closed.
- Ruling: `set_clamp` ignores `low >= high` and non-finite values — the shader greys everything then — a typed inverted pair silently keeps the old clamp.
- Ruling: the histogram's axis is the record's default clamp widened by half its span on each side, and is rebuilt from the loaded nodes' values at most every 250 ms — a clamp-relative axis would rescan on every handle drag — values far outside the default clamp do not show on the histogram.
- Ruling: Recompute is listed when a run is stale but disabled with `Recompute is not available for <kind> yet`; plan 02 adds the C2C arm to `recompute` — plan 01 has no operation to rerun (spec 18 item 1) — none.
- Ruling: Show chart and Export report… for analysis rows come with plan 02, whose operation owns the report — plan 01 runs carry no charts — none.
- Ruling: preview ("Visible part") fields held only in memory are left to plan 02, which first produces them; plan 01 records carry `Coverage::VisiblePart` and export skips them as `preview only` — YAGNI until a producer exists — plan 02 adds an in-memory branch to `field_overlay`.
- Ruling: where an analysis job writes its field file (edits folder of a saved scene, a temp folder otherwise) is plan 02's call; records store an absolute path made scene-relative on save, as cloud paths are — the store reads any path — fields of a never-saved scene live in the OS temp folder until plan 02 moves them on save.
- Ruling: merged LAS export unions fields by name; clouds without a field of that name write NaN, and a cloud with two fields of one name exports the newest — one LAS file has one attribute list — two runs with the same name on one cloud export only one.
- Ruling: the Commit cell of task N is filled in task N+1's commit, task 8's in a final docs commit — a commit cannot hold its own SHA — none.

### Plan 02 handoff

- `sync_fields` opens the file once per field id and caches a failure as all-NaN; call `add_run` and `show_field` only after `FieldWriter::finish`.
- Recompute must issue a new field id (new run via `add_run`), never rewrite the same path: `fields_shown` keys on the id and keeps the old table and cached values.
- `add_run` renumbers field ids, so the writer cannot know `<id>.field` up front; pick a collision-free provisional name or rename after `add_run`.
- Field files are never copied into the edits folder on first save or Save As; plan 02's move-on-save must copy into the target edits folder and rewrite `path`, or A's next save can prune B's files.
- On Windows a `FieldFile::values` read can race the `.tmp` to `.field` rename (retry or tolerate); orphaned `*.field.tmp` files after a crash are never pruned.

### Owed to the owner

- Real-app check for plan 01 (no GPU on the task 8 machine): see the task 8 "Owner, real app" step in the plan and the Owner real-app checklist in `docs/design/divergences.md`.
