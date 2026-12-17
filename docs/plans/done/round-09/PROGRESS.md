# Round 09 Progress

```
Round 09  🟩🟩🟩🟩🟩🟩🟩🟩🟩🟩  22/22

Plan 01   🟩🟩🟩🟩🟩🟩🟩🟩🟩🟩  6/6
Plan 03   🟩🟩🟩🟩🟩🟩🟩🟩🟩🟩  5/5
Plan 02   🟩🟩🟩🟩🟩🟩🟩🟩🟩🟩  7/7
Plan 04   🟩🟩🟩🟩🟩🟩🟩🟩🟩🟩  4/4
```

Spec: [classify.md](../../../specs/done/round-09/classify.md).
Plans are written one at a time, in the order of the spec's section 13.
Plans 01 and 03 run on branch `r09-ground`; 02 and 04 need round 08
finished and are written after it merges.

Status: **round 09 complete** (plans 01 to 04). Acceptance: [round-09-acceptance](../../../round-09-acceptance/README.md); laptop, 2B+ and owner real-app checks owed. Meshing (the roadmap's round 10) is on hold by owner decision; round 10 became automatic Fine align (`3148acd`).

Update the row's status and short SHA in the same commit as the task.

Rulings (what — why — cost if wrong) are recorded under each plan.

| Plan | Title | Status |
|---|---|---|
| 01 | [Ground](01-ground.md) | done |
| 02 | [Height above ground and vegetation](02-hag-and-vegetation.md) | done |
| 03 | [Contours](03-contours.md) | done |
| 04 | [Geometric segmentation and round acceptance](04-segment-planes.md) | done |

## Plan 01 — Ground

File: [01-ground.md](01-ground.md)

| # | Task | Status | Commit |
|---|---|---|---|
| 1 | Terrain raster and cloth | done | 8d6d94a |
| 2 | Ground filter and the synthetic terrain scene | done (total error 0.56 %, constants unchanged) | 591aaec |
| 3 | Ground model record, scene file, Results row and report | done | 60e5bbd, 772b4f4 |
| 4 | Ground in the filter dialog and the ground model job | done | de4430f, 811fd1c |
| 5 | Bench and the 10 M accuracy fixture | done (10m 27.3 M pts/s vs 30 M target, 1m 9.4 M pts/s, 64 rayon threads; 10 M error 0.90 %, 0.4 s) | 0f17194 |
| 6 | Design system, manual and snapshot | done | 5e66d2d |

### Plan 01 rulings

- Ruling R1: Ground runs on the selected cloud in its own file frame, like every filter, not one cloth over all visible clouds in the world frame (spec 4) — it reuses `FilterSpec`, edit jobs and layers unchanged, and the edit layer is per cloud — a multi-cloud site needs one run per cloud and keeps only the last ground model; a world-frame cloth over several octrees is additive later.
- Ruling R2: the terrain raster is the cloth height, not the mean of ground points (reverses D4, using its own fallback) — the ground model job then needs only the coarse level, not a second full-resolution pass — contours are smoothed by the cloth's rigidness; the mean needs a full pass in the model job.
- Ruling R3: the cloth extent is the octree's bounding box in plan, not the eligible points' box — the box is known before the raster pass, so nothing is collected first — a clip box over a small part of a large cloud allocates unused cells and meets the 16 M cap sooner. `metadata.bounding_box` is the converter's cube (`tight.cubed()`), so the plan extent is the cube's square: tall or elongated clouds allocate more cells and hit the 16 M cap sooner; taking the extent from occupied level-L nodes is the fix if users hit it.
- Ruling R4: no "Preview · coarse" pass; the edit job's progress starts within the raster pass — existing filters have no preview and filter selections skip the loaded-node pass — the user waits for the full pass (about a minute at 2B) to see the result; a loaded-node preview is a later edit-job change.
- Ruling R5: report counts and the residual histogram come from the coarse sample level, labelled as such; the full-resolution ground count is the pending selection's — avoids a second full pass — shares differ slightly from full resolution.
- Ruling R6: the 10m bench reads 27.3 M pts/s, under the 30 M target; accepted for now — at 10 M the fixed cloth time weighs more than at 2B, and the target binds on the 2B+ acceptance project (plan 04) — if the acceptance run misses it, the classify pass moves to a dedicated pool or a compute shader (D1).
- Ruling R8: final review fix 90bdb3b — the cloth loop holds about 16 bytes per cell (three f32 height buffers and the f32 samples), 256 MB at the 16 M cap against the spec's about 200 MB; the selection job and the model job each run a cloth at once — f32 heights relative to the highest sample keep metre precision and dropping a buffer saves little — at the cap two concurrent cloths peak near 512 MB; sharing one cloth between the jobs is the fix if that matters.

## Plan 03 — Contours

File: [03-contours.md](03-contours.md)

| # | Task | Status | Commit |
|---|---|---|---|
| 1 | Marching squares and chaining | done (16 M cells: 0.07 s) | 1973bc0 |
| 2 | POLYLINE in the DXF writer | done | fb0f632 |
| 3 | Export contours dialog | done | 7bec6d8 |
| 4 | Contours in the viewport | done | 6a433a0 |
| 5 | Docs, snapshot and real-app check | done (real app: `--open-scene` on a 400 k-point synthetic terrain saved `.shots/contours.png`; contour lines visible over the cloud in the GUIDE colour, index lines thicker; made by the ignored `make_contour_scene` in `tests/scene_roundtrip.rs`) | 2a9cc8b |

### Plan 03 rulings

- Ruling R7: the viewport skips contours above 200,000 vertices and says so in the dialog — egui paints line segments on the CPU each frame, and a fine interval on a 16 M-cell raster gives millions — a user who wants fine contours on screen sees none; a GPU line pass in the renderer is the upgrade.
- Ruling R9: the Export contours settings (interval, index, range, shown) live on the ground model and are saved with the scene — the spec says contours show "until the dialog's toggle is cleared", and keeping that state on the model lets a reopened scene (and the real-app screenshot) show them — a new ground run inherits the old settings, which the user may not expect.
- Ruling R10: contour tracing runs on the UI thread, capped at 2,000 levels, and the raster is read on the UI thread when the dialog opens or a scene with shown contours opens — tracing 16 M cells takes about 0.1 s and the read is one file of at most 64 MB — a slow disk gives a one-off hitch; a background job is the upgrade.

## Plan 02 — Height above ground and vegetation

File: [02-hag-and-vegetation.md](02-hag-and-vegetation.md)

| # | Task | Status | Commit |
|---|---|---|---|
| 1 | Terrain registry and the HAG filter | done | f42aa10 |
| 2 | PCA eigenvalue features | done | 8fb8710 |
| 3 | Vegetation filter and calibration | done (P 97.0 %, R 97.1 %) | e635e72, 15f1894 |
| 4 | HAG and Vegetation dialogs | done | 8bd53a5 |
| 5 | Height above ground as a scalar field | done | 64f1909, 14e2a3b |
| 6 | Vegetation report and benches | done (HAG 10m 102 M pts/s vs 50 M target; vegetation before: 10m 30.4 s, 3.92 M candidates of 10 M = 129 K candidate pts/s; 1m 3.02 s, 392 K candidates = 130 K/s; after the speed-up: 10m 1.84 s = 2.13 M candidate pts/s (5.4 M pts/s total), 1m 0.149 s = 2.63 M candidate pts/s; 5 M target MISSED ~2.3x, see R17; 64 rayon threads) | ff3cab9, da6904a |
| 7 | Docs and snapshots | done | 7cbcf0f |

### Plan 02 rulings

- Ruling R11: filters find the terrain through a process-wide registry in `cirrus_core::ground`, keyed by the ground model's `created` id that the specs carry — `run_filter` and edit jobs have no terrain parameter, and threading one through every caller is a wide change — a pending (incomplete) layer whose model was replaced fails with "Run Ground first"; committed layers keep their stored members.
- Ruling R12: the ∞ upper bound of the High and All bands is stored as 1000 m and shown as `∞` — serde_json cannot write an infinite f64 — terrain features over 1 km above ground are not vegetation.
- Ruling R13: the Assign suggestion is the Enter class (`edit_tool.last_class`) set to 3, 4 or 5 after a vegetation run — there is no other suggestion mechanism — a user who pressed Enter expecting their previous class gets the vegetation class.
- Ruling R14: the HAG field uses the existing diverging ramp with a default clamp of −10 to 10 m, not a new sequential ramp — a ramp flag touches `ColorMode::Scalar` in about twenty places and the shader — the 0 to 10 m half reads white to red, and points below ground read blue, which flags noise.
- Ruling R15: the stale-model check compares transforms only — plan 01 records no octree identity — a cloud rebuilt from a new scan with the same transform is not flagged.
- Ruling R16: vegetation defaults are scatter over 0.15 and planarity under 0.7 (D10), from the sweep in `vegetation_calibration_sweep` (400 k-point `ground_scene_parts`, seed 7, band All; positives are tree points 0.2 m or more above ground, walls are building points under 4 m). The brief's 3 × 3 grid (scatter 0.02/0.05/0.1, planarity 0.3/0.5/0.7) peaks at 0.1/0.7 (P 95.3 %, R 99.2 %) but selects 1.06 % of wall points, all within 1 m of a building corner, where two walls form an L; the grid was extended to scatter 0.15/0.2 and planarity 0.8. Precision / recall / walls: 0.02: 0.3 95.7/59.5/0.45, 0.5 93.5/92.7/1.56, 0.7 91.5/99.7/2.60, 0.8 91.0/100.0/2.87; 0.05: 0.3 96.1/59.5/0.38, 0.5 94.5/92.7/1.23, 0.7 93.3/99.7/1.84, 0.8 93.0/99.9/1.95; 0.1: 0.3 97.0/59.3/0.18, 0.5 96.0/92.3/0.69, 0.7 95.3/99.2/1.06, 0.8 95.2/99.5/1.12; 0.15: 0.3 97.8/58.6/0.06, 0.5 97.3/90.7/0.29, 0.7 97.0/97.1/0.48, 0.8 96.9/97.3/0.50; 0.2: 0.3 98.5/56.4/0.02, 0.5 98.3/86.1/0.10, 0.7 98.1/91.5/0.16, 0.8 98.1/91.6/0.17 (%). 0.15/0.7 has the highest min(precision, recall), 97.0 %, and keeps walls under 1 % — the synthetic trees are Gaussian crowns of uniform density and dense trunks, cleaner than real foliage — on real scans corners and clutter may lower precision, and sparse crowns may fall under scatter 0.15; the user can lower it in the dialog.
- Ruling R17: the vegetation filter stops at 2.1 M candidate pts/s on the 10 M bench (target 5 M) — the bench machine's 64 threads give about 8× a single thread on pure compute, and one thread now spends about 4 µs per candidate (2.8 µs k-d tree 15-NN and PCA, the rest region reads and two tree builds per tile, the first at the minimum margin to learn the needed one); the speed-up replaced the margin-doubling thrash (14 regrows per tile) with one growth by the largest shortfall that keeps earlier results, the uniform hash grid (cells of 900 trunk points) with a per-tile k-d tree, and the 4-thread tile pool with 4 tiles at a time whose points run on every core — reaching 5 M needs a redesign: a first margin sized from the local point spacing (no second region read and tree build), a k-d tree built once per region and reused across filters, a cheaper k-NN (incremental box distances, f32 positions) and a closed-form eigen solver checked against Jacobi for identical bins — if wrong, a 2 B-point project takes about 6 min of vegetation instead of under 3 on this machine; the reference laptop has not been measured.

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
