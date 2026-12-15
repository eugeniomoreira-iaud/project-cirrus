# Round 09 Progress — plan 04 rows

Kept apart from `PROGRESS.md` (written on the r09-ground branch) until the
session owner merges them.

## Plan 04 — Geometric segmentation

File: [04-segment-planes.md](04-segment-planes.md)

| # | Task | Status | Commit |
|---|---|---|---|
| 1 | Labelling rules and the two-storey generator | done | 6158d64 |
| 2 | Select a label's planes into its class | done | |
| 3 | Segment planes dialog and menu item | todo | |
| 4 | Report, Export report… and docs | todo | |

### Plan 04 rulings

See the plan's Rulings section; rulings made while executing are added here.

Ruling: `#[allow(dead_code)]` on `mod segment` and the `segment_dialog` field until task 3 wires them — task 2 adds API with no caller yet and the gate denies warnings — remove both in task 3; a forgotten allow hides dead code.
