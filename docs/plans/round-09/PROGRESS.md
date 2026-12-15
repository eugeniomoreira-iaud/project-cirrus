# Round 09 Progress

Spec: [classify.md](../../specs/round-09/classify.md).
Plans are written one at a time, in the order of the spec's section 13.
Plans 01 and 03 run on branch `r09-ground`; 02 and 04 need round 08
finished and are written after it merges.

Update the row's status and short SHA in the same commit as the task.

Rulings (what — why — cost if wrong) are recorded under each plan.

| Plan | Title | Status |
|---|---|---|
| 01 | [Ground](01-ground.md) | done |
| 02 | Height above ground and vegetation | not written |
| 03 | [Contours](03-contours.md) | done |
| 04 | Geometric segmentation and round acceptance | not written |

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
