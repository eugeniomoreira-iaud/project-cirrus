# Round 09 Progress — plan 04 rows

Kept apart from `PROGRESS.md` (written on the r09-ground branch) until the
session owner merges them.

## Plan 04 — Geometric segmentation

File: [04-segment-planes.md](04-segment-planes.md)

| # | Task | Status | Commit |
|---|---|---|---|
| 1 | Labelling rules and the two-storey generator | done | 6158d64 |
| 2 | Select a label's planes into its class | done | 24e2233 |
| 3 | Segment planes dialog and menu item | done | de45923 |
| 4 | Report, Export report… and docs | done | 128090b |

### Plan 04 rulings

See the plan's Rulings section; rulings made while executing are added here.

Ruling (done in task 3, both removed): `#[allow(dead_code)]` on `mod segment` and the `segment_dialog` field until task 3 wires them — task 2 adds API with no caller yet and the gate denies warnings — remove both in task 3; a forgotten allow hides dead code.

Ruling (done in task 4, removed): `#[allow(dead_code)]` on `SegmentDialog::seconds` — only the task 4 report reads it and the gate denies warnings — remove in task 4; a forgotten allow hides a dead field.

Ruling: the dialog footer has only `Close` in task 3 — `Export report…` needs the report that task 4 adds — task 4 adds the secondary button; if forgotten the report has no entry point.

Ruling: `select_label` returns `Err("No free class code")` before selecting when the class is missing and no code is free — `label_class` used to panic — cost if wrong: none, the check mirrors `suggest_class`.

Ruling: the manual page has no dialog screenshot — the snapshot test is `#[ignore]`d and its PNG is not copied into `docs/site/src/images` here — add `segment_planes_dialog.png` after a snapshot run — cost if wrong: one missing figure.

Ruling: `planes_job::parts` and `table` are `pub(crate)` for the segment report — reuse over a copy — none.
