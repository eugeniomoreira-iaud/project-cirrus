# Round 05 Progress

Spec: [registration-design.md](../../specs/round-05/registration-design.md).
Plans are written one at a time: 01 transform scale, 02 registration engine
in `cirrus-core`, 03 operation report and charts, 04 the Register tool UI.

Update the row's status and short SHA in the same commit as the task.

## Plan 01 — Transform scale

File: [01-transform-scale.md](01-transform-scale.md)

| # | Task | Status | Commit |
|---|---|---|---|
| 1 | Scale in the renderer | done | 60231cd |
| 2 | Scale in the scene and scene file version 4 | done | 2e96550 |
| 3 | Scaled clouds in LAS export and the processing report | done | be281e2 |
| 4 | Inspector Scale field | done | 76ef907 |

### Plan 01 rulings and parked items (owner to review)

- Ruling: the plane Thickness edit path (`retune_plane`) also divides the tolerance by scale; the plan's file list missed it.
- Ruling: the processing report keeps printing the plane tolerance in cloud units, as the plan decided.
- Ruling: the Inspector ppm label uses `theme::mono(..).color(INK_3)`, because the plan's call did not compile.
- Ruling: final review fix (ec15a93): typing a scale below 1 no longer leaves an error toast.
- Parked: `docs/design/divergences.md` D-063 lists only Move, Rotate and Pivot; update in the plan 04 docs pass.
- Parked: the report's plane tolerance line has no unit hint on scaled clouds; plan 03.
- Parked: core `ExportCloud.local_to_world` doc does not state that it assumes a uniform scale; plan 02.

## Plan 02 — Registration engine

File: [02-registration-engine.md](02-registration-engine.md)

| # | Task | Status | Commit |
|---|---|---|---|
| 1 | Linear algebra, similarities and the pair solve | done | |
| 2 | Synthetic scenes, cloud loading, region and common-spacing sampling | done | |
| 3 | Normals and the fine alignment loop | done | |
| 4 | Scores and the never-worse guard | todo | |
| 5 | Bootstrap σ, degeneracy and bounded scale | todo | |
| 6 | Determinism and performance | todo | |
