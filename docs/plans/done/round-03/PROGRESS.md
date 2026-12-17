# Round 03 Progress

```
Round 03  🟩🟩🟩🟩🟩🟩🟩🟩🟩🟩  27/27

Plan 01   🟩🟩🟩🟩🟩🟩🟩🟩🟩🟩  4/4
Plan 02   🟩🟩🟩🟩🟩🟩🟩🟩🟩🟩  4/4
Plan 03   🟩🟩🟩🟩🟩🟩🟩🟩🟩🟩  6/6
Plan 03b  🟩🟩🟩🟩🟩🟩🟩🟩🟩🟩  2/2
Plan 04   🟩🟩🟩🟩🟩🟩🟩🟩🟩🟩  6/6
Plan 05   🟩🟩🟩🟩🟩🟩🟩🟩🟩🟩  5/5
```

Spec: [editing-classes-design.md](../../../specs/done/round-03/editing-classes-design.md).
Plans are written one at a time: 01 classes, 02 edit layers with lasso and
plane, 03 select-first editing and class tree
([editing-ux-design.md](../../../specs/done/round-03/editing-ux-design.md)),
04 filters, 05 LAS export.

Update the row's status and short SHA in the same commit as the task.

## Plan 01 — Classification foundation

File: [01-classes.md](01-classes.md)

| # | Task | Status | Commit |
|---|---|---|---|
| 1 | Classification through converter and reader | done | 2854c00 |
| 2 | Class index and palette in the renderer | done | cd3f8b2 |
| 3 | Class table and scene format 2 | done | 473463c |
| 4 | Classes panel and Classification mode | done | b7e59fd |

## Plan 02 — Edit layers, lasso and 3-point plane

File: [02-edit-layers.md](02-edit-layers.md)

| # | Task | Status | Commit |
|---|---|---|---|
| 1 | Layer model, file format, merge rule | done | `6ad7433` |
| 2 | Wide class indices and deletion classes | done | 97c016b |
| 3 | Selection job and class overlay | done | 680350c |
| 4 | Edit state, jobs, undo, scene format 3 | done | 511218f |
| 5 | Lasso and Plane tools | superseded by plan 03 | dd2b2e8 |

## Plan 03 — Select-first editing and the class tree

File: [03-select-first-editing.md](03-select-first-editing.md)

| # | Task | Status | Commit |
|---|---|---|---|
| 1 | Selection ops and node-limited selection | done | `4482c63` |
| 2 | Colour-override flag for the highlight | done | `1780d6b` |
| 3 | Pending selection, commit, restore, files | done | `da69f46` |
| 4 | Classes on the fly | done | `b3f69c5` |
| 5 | Class tree | done | `445da8b` |
| 6 | Select-first tools, navigation, shortcuts | done | `8f9470c` |

## Plan 03b — Adaptive render memory

File: [03b-adaptive-memory.md](03b-adaptive-memory.md)

| # | Task | Status | Commit |
|---|---|---|---|
| 1 | Memory probe | done | `f637ead` |
| 2 | Limits and Auto tier from memory | done | `1ee10bb` |

## Plan 04 — Noise filters

File: [04-filters.md](04-filters.md)

| # | Task | Status | Commit |
|---|---|---|---|
| 1 | Filter shape in layers and the fold | done | `309e95a` |
| 2 | Tiles and regions | done | `0f78d55` |
| 3 | Radius and statistical outlier removal | done | `121b4ab` |
| 4 | Small-cluster removal | done | `21fa71a` |
| 5 | Filter jobs in the app | done | `11c0e4c` |
| 6 | Filters menu, dialog and declared science | done, smoke pending | `e9b6809` |

## Plan 05 — LAS export

File: [05-las-export.md](05-las-export.md)

| # | Task | Status | Commit |
|---|---|---|---|
| 1 | Quantized positions and the LAS writer | done | `a96efc0` |
| 2 | Deleted points and code 12 | done | `081b242` |
| 3 | Processing report | done | `639460f` |
| 4 | Export job | done | `8cebd2b` |
| 5 | Export dialog, File menu and report command | done, smoke pending | `5604721` |
