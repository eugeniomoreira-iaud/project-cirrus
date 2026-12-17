# Round 08 Progress

```
Round 08  🟩🟩🟩🟩🟩🟩🟩🟩🟩🟩  40/40

Plan 01   🟩🟩🟩🟩🟩🟩🟩🟩🟩🟩  8/8
Plan 02   🟩🟩🟩🟩🟩🟩🟩🟩🟩🟩  9/9
Plan 04   🟩🟩🟩🟩🟩🟩🟩🟩🟩🟩  6/6
Plan 05   🟩🟩🟩🟩🟩🟩🟩🟩🟩🟩  8/8
Plan 06   🟩🟩🟩🟩🟩🟩🟩🟩🟩🟩  9/9
```

Spec: [analyse.md](../../../specs/done/round-08/analyse.md).
Plans are written one at a time, in the order of the spec's section 18:
01 scalar fields and results, 02 C2C on the CPU, then 03 C2C on the GPU
(only if CPU C2C is under 50 M pts/s), 04 M3C2, 05 plane fit and snapping,
06 planes, thinning and acceptance.

Update the row's status and short SHA in the same commit as the task.

Rulings (what — why — cost if wrong) are recorded under each plan.

Status: round 08 complete (plans 01, 02, 04, 05, 06); plan 03 (GPU C2C) deferred.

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

## Plan 02 — C2C on the CPU

File: [02-c2c.md](02-c2c.md)

| # | Task | Status | Commit |
|---|---|---|---|
| 1 | Shared hash grid | done | df10234 |
| 2 | Point-level C2C and normal orientation | done | 7141294 |
| 3 | C2C over tiles with margin, loaded-node preview, test generator | done | b7d2fb2 |
| 4 | `c2c` bench and the CPU throughput record | done | ca03bba |
| 5 | The C2C job: run, statistics, records, charts, report | done | 0a88231 |
| 6 | Analyse menu, distance dialog and the job in the app | done | 5e25a64 |
| 7 | Visible part preview in memory | done | 76982c1, 4b50d2f |
| 8 | Recompute and field files on save | done | 78fb47f |
| 9 | Design system, manual and snapshot | done | 6a56f7a |

### Plan 02 owner check (owed)

This machine has no GPU, so the real-app check is owed: open two registered scans, run Whole cloud and Visible part, check the heatmap, the legend (`unsigned …` without normals), Charts, the report folder, Recompute after a nudge, Save then reopen; `cargo run -p cirrus-app -- --open <a> --open <b> --screenshot .shots/c2c.png`; compare one run with CloudCompare's C2C at the same cutoff.

### Plan 02 measurements

- C2C CPU, criterion median: 1 M → 3.2 M pts/s, 10 M → 2.8 M pts/s; QEMU Virtual CPU version 2.5+, 64 cores / 64 threads, 512 GB; cutoff 0.10 m, 1 cm spacing; this machine has no GPU and is not the RTX 4050 laptop.
- Below 50 M pts/s by about 18x; plan 03 rules the GPU gate (decision 7) from this number or re-measures on the laptop.
- Worst gap between progress ticks (one tile) in the 10 M run: 452 ms (below 500 ms), so cancel latency is under half a second on this machine.
- Parallel tiles (rayon over tiles, as many at once as half the free RAM holds at 300 bytes per tile point, at most one per core; bench uses every rayon thread), criterion median: 1 M → 3.3 M pts/s, 10 M → 3.8 M pts/s, same machine. The 10 M run (8 tiles) gains about 35 %; 1 M is one tile. Worst progress gap at 10 M is now 1.65 s because tiles finish together; cancel is checked per point inside the query and per node in reads, so cancel latency stays well under the gap.
- Where the time goes (10 M, serial tiles): reads 1.05 s, grid 0.38 s, query 1.4–2.7 s with rayon over 64 threads. The query is compute-bound: cutoff-sized cells (0.10 m) hold about 100 points each at 1 cm spacing, so each point scans about 900 candidates. Smaller cells searched ring by ring are the next CPU lever, not more threads.
- Ring-by-ring query (cells three reference spacings wide, spacing from the tile's box over its point count, within `[cutoff / 16, cutoff]`; rings searched outward, cells whose box lies beyond the best found are skipped, and the search stops at the first ring with no cell left), criterion median, same machine, old code re-measured in the same session: 1 M → 3.2 M → 5.3 M pts/s, 10 M → 3.7 M → 10.2 M pts/s. One-spacing cells measured slower (1 M: 1.3 M pts/s) from the extra hash lookups; cutoff-sized cells with the same pruning measured about the same as three spacings. At 10 M the reads and grid builds now take about as long as the query.

### Plan 02 rulings

- Ruling: plan 03 (GPU C2C) goes ahead — measured CPU C2C is 2.8 M pts/s, far under the 50 M pts/s gate of decision 7, and even a 10x faster laptop CPU would stay under it — cost if wrong: a compute pipeline built where a parallel-tile CPU pass might have sufficed; note the CPU pass runs tiles serially (reads and grid build single-threaded), so parallel tiles are the cheaper first lever to measure on the laptop before writing plan 03.
- Ruling: plan 03 (GPU C2C) is DEFERRED, superseding "goes ahead" above — parallel tiles reach 3.8 M pts/s, still about 13x under the 50 M pts/s gate of decision 7, but this machine has no GPU, so a wgpu compute plan cannot be verified here; owner item — cost if wrong: C2C stays CPU-only and minutes-long on billion-point clouds until the owner runs plan 03 (or the smaller-cell query) on the laptop.
- Ruling: C2C's nearest-neighbour query searches rings of cells three reference spacings wide and stops once the next ring lies beyond the best found, capped at the cutoff; results match the cutoff-cell query bit for bit (brute-force tests on a random volume and a random surface) — 10 M reaches 10.2 M pts/s, still about 5x under the 50 M pts/s gate of decision 7, so plan 03 stays deferred — cost if wrong: the spacing estimate assumes one surface per tile, so cluttered tiles get cells too small and query slower (the `[cutoff / 16, cutoff]` clamp bounds it).
- Ruling: C2C runs up to `threads` tiles at once (app: half the free RAM at 300 bytes per tile point, at most one per core), writes stay in tile order, progress ticks per finished tile — the owner asked for parallel tiles before plan 03 — peak memory is up to `threads` tiles plus grids, beyond spec 14's "two tiles plus grid" budget; the 300-byte estimate is unmeasured.
- Ruling: final review fix — moved field paths are rewritten in the undo history too (35769c2), and Visible part previews no longer mark the scene dirty — a redo after save could otherwise prune a saved field file — none.

- Ruling: the shared grid is `cirrus_core::grid` (crate-private) holding `Grid`, `key`, `build_grid`, `around` and `nearest`; the filters keep `k_nearest` and `grid_by` — spec 3 places `build_grid`, `around`, `nearest` in `register/align.rs`, but `Grid` and `key` already live in `edits/filter.rs` and registration imports them from there — none; one module, no behaviour change.
- Ruling: the test generator (`offset_pair`, `wall`, `octree_normals`) goes in `crates/cirrus-core/tests/common/synth.rs`, and the `c2c` bench includes `tests/common` by `#[path]` — spec 16 names `convert/test_support.rs`, which is `#[cfg(test)] pub(crate)` and unreachable from integration tests and benches; `synth.rs` already holds the synthetic building and an octree builder — plan 05's walls and floors land there too; moving them is a file move.
- Ruling: the CPU path rounds positions to `f32` relative to the tile's world-box centre, then runs the `f64` grid on those values — spec 6 and decision 8 ask for tile-relative `f32` on both paths so the GPU can match — distances differ from pure `f64` world arithmetic by up to about 1 µm on 100 m tiles; tiled and one-pass results are compared within 1e-6.
- Ruling: the reference read for a tile is the AABB of the compared tile's world box grown by the cutoff, mapped corner by corner through the reference's inverse transform, read with `region` at margin 0 — exact (a superset of every point within the cutoff) without a new reader — reads up to about twice the needed points when the clouds are rotated near 45° to each other.
- Ruling: Whole cloud and Selection query every compared point (Selection: the pending selection's members) against every reference point, ignoring class visibility and clip boxes — spec 6 is silent; distance is geometry, and the field covers the whole cloud — hidden noise classes can be nearest neighbours; a visible-classes option is one `eligible` closure.
- Ruling: Selection means the compared cloud's pending selection and needs its job complete; otherwise Compute distances is disabled with `Select points on <compared> first` or `Wait for the selection to finish` — selections are per cloud and members fill in as the job runs — none.
- Ruling: the dialog has no Method row until plan 04 — spec 6 lists Nearest point | M3C2, but M3C2 is plan 04 — plan 04 adds the row.
- Ruling: the tolerance (default 5.0 mm) is typed in the dialog, stored in the run's params, and its share is counted exactly during the job — spec 6 says "a tolerance band the user types" without saying where; a Charts-panel field would need values or fine bins kept per run — changing the tolerance means a rerun.
- Ruling: statistics stream: mean of signed `d`, RMS of `d`, median and p95 of `|d|` from 4,096 bins of `|d|` over `[0, cutoff]` with linear interpolation inside a bin — a 2B-point run cannot be sorted in memory — median and p95 are off by at most cutoff/4096 (24 µm at 0.10 m); exact percentiles need a second pass.
- Ruling: the Charts panel shows the statistics in the chart's legend (series name `RMS … · median … · p95 … · mean …`, marker label `±5.0 mm: 93.2 % within`) and the tolerance as two vertical markers — `Chart` has no caption and its `band` is horizontal only — none; a caption field is a later change.
- Ruling: `AnalysisRun` gains `summary: serde_json::Value` (`#[serde(default)]`), and charts and the report are rebuilt from it as registration rebuilds its report from its record — Export report… after reopening a scene needs the numbers — about 1 KB per run in the scene file.
- Ruling: `FieldRecord` gains `note: Option<String>`, drawn as a legend line (`unsigned (no normals in Scan 1)`; plan 04's `from core points at 5 cm`) — spec 6 and 7 put these lines on the legend and plan 01's record has no slot — none.
- Ruling: unsigned fields keep the symmetric `±cutoff` clamp — spec 5 and decision 4's stated cost — the ramp uses only its upper half.
- Ruling: jobs always write `<temp>/cirrus-fields/c2c-<unix ms>.field` (first free name); every Save and Save As copies each field file not already in the target edits folder to `<edits>/<id>.field` and rewrites the record's path in the saved file and the open scene — a job writing into the edits folder could finish between a save's snapshot and its prune and lose its file; one copy path also settles handoff items 3 (provisional names) and 4 (Save As) — the first save after a large run copies gigabytes; temp files are never cleaned.
- Ruling: a preview (Visible part) run is never saved (`snapshot` drops `VisiblePart` fields and runs left with only them), its values sit in `field_previews` until the scene resets, and any new C2C run on the same compared cloud drops it without undo — spec 4: previews are memory-only and replaced by a whole-cloud run — a preview vanishes on reopen, and Ctrl Z after its replacement does not bring it back.
- Ruling: Visible part uses the engine's loaded nodes of both clouds when the job starts; nodes loaded later draw grey — spec 6 defines the preview as loaded nodes — zooming in after a preview shows grey until the next run.
- Ruling: Recompute reruns with the run's params, adds a new run (new field id) and, on success, removes the old run with `remove_run` (one undo step brings it back); a Selection run recomputes on the compared cloud's current pending selection — handoff item 2 forbids rewriting a field file; Results would otherwise keep a stale twin — a recomputed Selection run can cover different points than the original.
- Ruling: run titles add ` · Visible part` or ` · Selection` for those coverages — Results rows otherwise read the same for a preview and a whole-cloud run — none.
- Ruling: one distance job at a time (`C2C_JOB = u64::MAX - 4`); tiles run one after another, queries in parallel inside a tile — spec 14 budgets two tiles plus a grid — throughput depends on rayon inside one tile.
- Ruling: the `c2c` bench measures the core pass only (random samples on a wavy surface, 1 cm mean spacing, compared raised 2 cm, cutoff 0.10 m, no field file) on this machine, which has no GPU and is not the RTX 4050 laptop — decision 7 needs a CPU number before plan 03; the field write adds about 4 bytes per point of sequential I/O — plan 03 may need to re-measure on the laptop before ruling the 50 M pts/s gate.
- Ruling: the Commit cell of task N is filled in task N+1's commit, task 9's in a final docs commit — as plan 01 — none.

## Plan 04 — M3C2

File: [04-m3c2.md](04-m3c2.md)

| # | Task | Status | Commit |
|---|---|---|---|
| 1 | Point-level M3C2 | done | da47ccb |
| 2 | M3C2 over tiles with core fill, loaded-node preview | done | 67be6e1 |
| 3 | `m3c2` bench and the throughput record | done | f3fafbc |
| 4 | M3C2 in the distance job: run, records, charts, report, core CSV | done | 80f10f5, 52a8c49 |
| 5 | M3C2 in the Analyse menu and the distance dialog | done | 6127388 |
| 6 | Design system, manual and snapshot | done | 98e2725 |

### Plan 04 owner check (owed)

This machine has no GPU, so the real-app and snapshot checks are owed: run `UPDATE_SNAPSHOTS=1 cargo test -p cirrus-app -- --ignored snapshot_c2c_dialog snapshot_m3c2_dialog`, inspect them (Method row, M3C2 rows, no Tolerance under M3C2), copy `c2c_dialog.png` and `m3c2_dialog.png` from `crates/cirrus-app/tests/snapshots/` to `docs/site/src/images/` (the manual page already links `m3c2_dialog.png`); re-record any menu snapshot that shows Analyse. Then open two registered scans, run M3C2 Whole cloud and Visible part, check the heatmap, the legend (`LoD95 …`, `from core points at 5 cm`), Charts, the report folder with `core_points.csv`, Recompute after a nudge, Save then reopen; `cargo run -p cirrus-app -- --open <a> --open <b> --screenshot .shots/m3c2.png`; compare one run against CloudCompare's M3C2 and py4dgeo (also the py4dgeo fixture test in the first Plan 04 ruling).

### Plan 04 measurements

- M3C2 CPU, criterion median: 1 M points (69,037 cores) → 248 k core points/s; 10 M points (1,377,869 cores) → 438 k core points/s; default `M3c2Params`, 1 cm spacing; QEMU Virtual CPU version 2.5+, 64 cores / 64 threads, 512 GB; this machine has no GPU and is not the RTX 4050 laptop.
- Meets the 200 k core points/s target of spec 14 at both sizes. One 10 M run: read 3.2 s, query 22.0 s (summed over tiles; normals, cylinders and fill), so the query dominates.
- Worst gap between progress ticks (one chunk of parallel tiles) at 10 M: 3.3 s; cancel is checked per core inside the query and per node in reads, so cancel latency stays well under the gap.

### Plan 04 rulings

See the plan's Rulings section.

- Ruling: M3C2 `C2cStats.signed` is always true — every M3C2 value is signed by its core normal, whatever the reference stores — a consumer that reads `signed` as "reference has normals" would mislabel; one line.
- Ruling: no test that a compared point beyond 2x core spacing of every core gets NaN — an isolated far point lands at a shallow octree depth and so is itself a core — the NaN branch of the fill is covered only by code review. (Per-core cancel was added after task 3: a private `cores_or_cancel` behind `m3c2_cores`.)
- Ruling: M3C2 `C2cStats.grid` stays zero; normal, cylinder and fill grids are timed under `query` — `m3c2_cores` builds its grids inside — the timings table shows no grid time for M3C2; split `m3c2_cores` if it matters.
- Ruling: `run_writes_field_and_cores` checks the median within one bin (0.1/4096 m) and the mean within 1e-6, not the median within 1e-6 — the median comes from 4,096 bins over `[0, max depth]` (plan 02 ruling), so 1e-6 is below its resolution — none.
- Ruling: `C2cSummary` gains `level_spacing` (metres, `#[serde(default)]`) beside `core_level` — the report's `Core level` line (`level 4, 4.1 cm spacing`) is rebuilt from the run record without the octree — one more number per run in the scene file.
- Ruling: `field_path(dir, kind, ms)` takes the kind (`c2c-`/`m3c2-` prefix); the core CSV writes `significant` as `true`/`false` and no-value cores as `NaN` — the plan names neither — a consumer wanting `1`/`0` needs a one-line change.
- Ruling: the `m3c2_dialog` and re-recorded `c2c_dialog` PNGs were not recorded here and the manual's `m3c2_dialog.png` was missing — no GPU and `#[ignore]`d snapshots — recorded headless and copied in plan 06 task 9.
- Ruling: the divergence is D-137, the next free number — plan 05 runs in parallel and may take it — renumber at merge.

### Owed to the owner

- Plan 03 (GPU C2C) is deferred: write and verify it on a machine with a GPU, or first try smaller query cells (see plan 02 measurements); the 50 M pts/s gate stands.

- Real-app check for plan 01 (no GPU on the task 8 machine): see the task 8 "Owner, real app" step in the plan and the Owner real-app checklist in `docs/design/divergences.md`.

## Plan 05 — Plane fit and snapping

File: [05-plane-fit-and-snapping.md](05-plane-fit-and-snapping.md)

| # | Task | Status | Commit |
|---|---|---|---|
| 1 | Plane primitives and the straightedge | done | 1fbd49b |
| 2 | Flatness over a selection, streamed | done | 855dbcf |
| 3 | Local plane snapping | done | beb0568, 097d967 |
| 4 | The flatness job: run, records, charts, report | done | a8c353f |
| 5 | Flatness in the app: job and Inspector section | done | a5adb4f |
| 6 | Snapping in the Measure tool | done | 30c6198, 8ab7d07 |
| 7 | Analyse menu, Results row and Charts hooks | done | 69fa1b9 |
| 8 | Design system, manual, snapshots and owner check | done | b97d57a |

### Plan 05 rulings

- Ruling: Flatness and verticality fits one cloud, the one holding the pending selection — spec 8 says "any number of clouds", but `Scene.selection` is one layer on one cloud — none today; a multi-cloud fit is a loop over `PlaneSums` once selections span clouds.
- Ruling: the fit reads the selection twice, node by node over `Members::nodes()` (pass 1 sums, pass 2 residuals, statistics, raster and field values), never holding the points — spec 8 asks for streamed sums with constant memory and selections can cover a whole cloud — twice the reads of an in-memory fit; reads are the cost on 10 M points.
- Ruling: RMS is sqrt of the smallest covariance eigenvalue after pass 1; p95 comes from 4,096 `|r|` bins over `[0, 8 × RMS]` with the top bin absorbing larger values — pass 2 cannot sort 10 M values in constant memory — p95 is off by at most RMS/512, or wrong when more than 5 % of points lie beyond 8 × RMS.
- Ruling: the straightedge raster is a sparse map of mean residual per cell; step = max(finest selected node spacing, length/200, the step that keeps about 1 M cells); axes are horizontal and up-slope for walls, principal axes for floors; the line rests on the upper-hull edge spanning the window centre; windows slide one cell and need two valued cells, so holes are skipped — spec 17 leaves the grid step to the builder and a physical straightedge rests stably on the hull edge under its middle — gaps narrower than one step are averaged away.
- Ruling: the job always writes the "Distance to plane" field, its file table holding only the selected nodes (absent nodes read as no value); Colour by deviation just shows it — writing on demand would need the selection again; a whole-cloud table writes 4 bytes per point of the cloud — the field costs 4 bytes per point of every touched node per run.
- Ruling: the straightedge length lives in the Inspector's Plane fit section (default 2.0 m, kept for the next run); a change reruns the fit on the current pending selection and replaces the run, disabled with the reason when that selection is gone — spec 8 says "editable" without a place, and there is no dialog — changing it after clearing the selection needs a reselect.
- Ruling: Recompute is not offered for Flatness runs (the existing `Recompute is not available for Flatness yet`) — the run's selection is not stored — a moved cloud's fit says "Not current" and needs a manual rerun.
- Ruling: the field is named `Distance to plane` without a number — spec 4's `#5` names a detected plane (plan 06) — none.
- Ruling: azimuths are whole degrees clockwise from +Y towards +X, as compass bearings when georeferenced (grid north of the scene's CRS, not true north) — decision 15 — grid convergence is ignored.
- Ruling: residual sign uses `eye = scene.camera.origin()` at command time, stored in the run's params, and the report states the side — decision 14 — the sign flips when run from the other side.
- Ruling: the Inspector shows the Plane fit section while the selected Results row is a Flatness run, and a finished run selects its row — the Inspector has no other anchor for an analysis result — the section hides when another row is selected.
- Ruling: snapping subsamples a neighbourhood above 20,000 points by a fixed stride before RANSAC — spec asks under 50 ms per pick and RANSAC is 256 passes over every point — a thin feature may lose inliers; raise the cap or sample randomly if it misses.
- Ruling: Plane mode finds up to 3 planes like Intersection and projects onto the one nearest the pick — the plane under the cursor, not the biggest, is what a pick means — plane-centre distance is not the nearest bounded patch on a large plane.
- Ruling: `c2c::world_box` and `c2c::shift` became `pub(crate)` so `snap::gather` reuses them — only C2C visibility touched — none, merge-trivial.
- Ruling: the straightedge step is clamped to length/2 even when that exceeds the 1 M cell cap, since a larger step leaves no window — a huge plane with a short straightedge may exceed 1 M cells (memory and time rise).
- Ruling: raster step uses `sqrt(12·sqrt(spread[0]·spread[1]) / 1e6)` — the plan's `sqrt(12·s0 · 12·s1 / 1e6)` is not a length, and `spread` holds variances — about 1 M cells as intended; a wrong area makes the step too fine or coarse.
- Ruling: `floor_level_and_fall` asserts `gap < 2e-3`, not `< 1e-6` — LAS test data quantises to 1 mm, so a noise-free ramp reads about one step — the test no longer proves a perfect plane reads zero.
- Ruling: the straightedge window centre is `s + (window - 1) / 2` (task 1 review) — cells `s..s+window-1` — none.
- Ruling: snapping gathers points from every visible open cloud's loaded nodes (every node when there is no engine, as in tests) and runs synchronously on the pick event — spec 10 says "points of loaded nodes" and decision 24 allows planes from two clouds — a slow disk could stall one frame beyond the 50 ms target.
- Ruling: RANSAC uses `spacing = sqrt(π r² / n)`, 256 samples from a fixed seed, at least `max(30, n/20)` inliers, and two PCA refits (the second on points within 3 × the first refit's RMS) — spec 10 gives only "2 × local spacing" and "PCA refit"; the second refit drops the neighbouring planes' edge strips that bias a corner — a fixed seed means a hard pick fails the same way every time.
- Ruling: in Plane intersection, one plane found falls back to the nearest point (not the plane), a third plane under 20° to the others is dropped (edge only), and any result farther than the radius from the pick falls back — spec 10 lists only too few points and near-parallel — a user wanting the plane picks Snap to Plane.
- Ruling: the snap flash draws through a new `guides` parameter of `viewport::show` (a square of half-size radius per plane, a cross at the result) for one second — `slab` draws in PENDING and spec 10 asks for GUIDE — one more viewport argument.
- Ruling: `EndpointDto.snap` is `#[serde(default, skip_serializing_if = "Option::is_none")]` — existing scene files and snapshots stay byte-identical — none.
- Ruling: Snap to and Radius live on the tool and are not saved in the scene; Radius shows only when Snap to is not Nearest point — spec 10 is silent — the choice resets on restart.
- Ruling: `FLAT_JOB = u64::MAX - 6`, command order index 46 and the next free `D-` number are taken now and renumbered at merge if plan 04 took them; the Analyse menu test asserts order, not the exact list — plan 04 edits the same menu in parallel — a merge renumber.
- Ruling: charts and the report dispatch through `.or_else(|| flatness_job::…)` at the three existing call sites rather than a new dispatcher — C2C and M3C2 code stays untouched — a third kind adds a third `or_else`.
- Ruling: no flatness or snapping bench; each run's report carries phase timings, and the spec 14 rows are measured at round close (plan 06) on the laptop — spec 14 names benches only for c2c, m3c2 and ransac_planes — none.
- Ruling: the profile chart plots position (height for walls, distance along the principal axis for floors) on x and mean residual on y, one point per raster line; the histogram spans the default clamp `±3 × RMS` (at least ±1 mm) with edge bins absorbing the rest — `Chart` draws y over x and the clamp keeps the chart and the ramp aligned — walls read sideways from a plumb-line sketch.
- Ruling: offset and fall are `span × tan(tilt)` with span = the selection's world z extent (walls) or its extent along the principal in-plane axis (floors) — spec 8's "over the selection's height/length" — a floor's fall is measured along its long axis, not along the fall direction.
- Ruling: the Commit cell of task N is filled in task N+1's commit, task 8's in a final docs commit — as plans 01 and 02 — none.
- Ruling: `FLAT_JOB` is now the lowest reserved job key, so the Scene panel's opening rows and the first-open state filter `< FLAT_JOB` instead of `< C2C_JOB` — otherwise the plane fit shows as an opening with Cancel opening — a merge must keep the filter on the lowest reserved key.
- Ruling: a straightedge change commits on drag stop or focus loss and reruns only when the value differs from the run's and the pending selection is complete and on the run's cloud; a scene open cancels a running plane fit like C2C — Task 5 leaves the commit moment open — a rerun on another cloud's selection needs the menu (Task 7).
- Ruling: the snap radius is capped at 1 m (default 0.25 m) — snap runs on the UI thread and must finish under 50 ms — gathers and the subsampled RANSAC grow with radius — a user needing wider snaps must raise the cap and move the snap to a job.

### Plan 05 owed to the owner

- Real-app check (this machine has no GPU): select a wall of a real scan, run Flatness and verticality from both sides, check the Inspector lines, Colour by deviation, Charts, Export report…; select a floor and check the fall direction; in Measure, snap to a room corner and a wall edge, move the cloud, Save and reopen; `cargo run -p cirrus-app -- --open <scan> --screenshot .shots/flatness.png`; compare one wall's tilt and RMS with CloudCompare's plane fit; time a 10 M point selection's report against the 2 s target (spec 14). Also in `docs/design/divergences.md`, Owner real-app checklist.
- Snapshots `plane_fit_inspector` and `measure_snap_options` were recorded headless (no wgpu); all 33 ignored snapshots pass.

## Plan 06 — Planes, thinning and acceptance

File: [06-planes-thinning-acceptance.md](06-planes-thinning-acceptance.md)

| # | Task | Status | Commit |
|---|---|---|---|
| 1 | Point-level plane detection | done | dc400b5 |
| 2 | Planes over an octree, plane selection clipped to a box | done | 1c37f10 |
| 3 | `ransac_planes` and `plane_fit` benches | done | 240de8f, 3507e24 |
| 4 | The planes job: run, record, rows, report, selection and outlines | done | b05bc08 |
| 5 | Detect planes in the app: menu, dialog, rows, outlines, click to select | done | 726bdee |
| 6 | Overlap thinning in core, `thin_overlaps` bench | done | 7c8fa72 |
| 7 | Thin overlaps in the app: Edit menu, dialog, job, selection, Results row and report | done | 3d97067 |
| 8 | Round-close measurements | done | 431d4d3 |
| 9 | Design system, manual, snapshots and round close | done | 053fa7e |

### Plan 06 rulings

See the plan's Rulings section.

- Ruling: `detect` makes `T` draw attempts per round and a skipped or rejected draw uses one up — the plan leaves open whether skips count — a round on a sparse remainder scores fewer than `T` candidates, lowering the 99 % seeding chance there.
- Ruling: `keep_limits_the_scope` keeps world z < 0.1 rather than local z < 0.1 — the converter's offset is the min of a cube centred on the tight box, so local z < 0.1 holds no points — none.
- Ruling: the snap bench picks the fixed point (0.02, 0.01, 0.015) of the corner, not the nearest sampled point; the flatness bench prints the run's phase seconds once — the plan names a pick 2 cm from the corner only — a pick on a sample shifts the time by noise.
- Ruling: flatness on 10 M first missed spec 14's 2 s (2.80 s, straightedge phase 1.96 s); fixed by collecting the valued cells once per line and slicing them per window with a reused hull buffer (results identical) — now 1.82 s, met — the scan stays O(cells × window); a monotone-queue hull if it regresses.
- Ruling: the planes report's `total` timing is read + normals + detect, and the `azimuth` column is the row's text (empty under 1° of tilt) with `nx`, `ny`, `nz` the camera-oriented normal — `PlaneStats` has no total and the plan fixes `PlanesSummary`'s fields; the table names no unit for azimuth — `total` omits the few ms outside the three phases.
- Ruling: a plane selection's box grows by two grid cells (4·s) in the plane — the detected component loses edge points whose PCA normals blend with a meeting wall, and the box's in-plane axes may be turned, so the box missed floor corner points (6,379 of 6,400 unpadded, 6,398 at one cell) — a coplanar patch within 4·s of the detected one is selected too.
- Ruling: a Navigate click that hits a plane outline selects the plane and skips the point pick — the pick would select a cloud and clear the plane's row — a click near an outline never picks the point under it.
- Ruling: the Detect planes primary also reads `A plane detection is running` while a run is going — the plan lists the hover only for the menu, but one detection at a time also binds the open dialog — none.
- Ruling: a Planes run's context menu offers `Export report…` without `Show chart` — the planes report has no chart, and the menu showed both only for charted runs — none.
- Ruling: `matches_brute_force` checks `tiles > 1` at 2,000 tile points only when thinning A — B (9,045 points) and C (5,151) convert to a single root node, which `tiles` cannot cut — a tile-edge bug showing only on a rotated thinned cloud goes unseen.
- Ruling: the thin status line counts with `format_points` (`18.2 M`), not `format_count` — the plan's copy shows the compact form and names `format_count` beside it; the copy wins — small counts read exact (`999`), mid ones in `k`.
- Ruling: a Thin run's context menu offers `Export report…` without `Show chart`, as a Planes run — its report has tables and no chart — none.
- Ruling: the operation report's Citations section skips filters without citations, so an Overlap thinning layer adds no empty heading — overlap thinning has no citation (plan) — none.
- Ruling: the round-close numbers come from this QEMU VM (64 vCPU, no GPU), not the RTX 4050 laptop; the Plan 06 numbers above are superseded by the one-session re-run — spec 14 wants the laptop — the laptop may differ either way.
- Ruling: a thin dialog's Against list does not wrap cloud names (`TextWrapMode::Extend`) — the snapshot showed `cloud 1` broken over two lines in the narrow checkbox column — none.
- Ruling: the `detect_planes_dialog` and `thin_overlaps_dialog` snapshots are recorded headless (no wgpu) and copied with `m3c2_dialog.png` to `docs/site/src/images/`; the manual never had the latter — they show the flat `VIEWPORT` fill, no planes or outlines — the viewport overlays stay in the owner's real-app check.

### Plan 06 measurements

- Machine: QEMU Virtual CPU version 2.5+, 64 cores / 64 threads, 512 GB; no GPU; not the RTX 4050 laptop. Criterion medians, release.
- Plane detection (room, 6 planes found at both sizes, defaults): 1 M points (sample 1.01 M) -> 1.53 s, 654 k pts/s; 10 M (sample 10.06 M) -> 15.2 s, 658 k pts/s. 10 M under 30 s: met. One 10 M run: read 0.22 s, normals (PCA, no octree normals) 10.5 s, detect 4.2 s.
- Flatness on 10 M points (wall, Members of every point): 1.82 s, 5.5 M pts/s (was 2.80 s). Under 2 s: met. Phases of one run: sums 0.10 s, residuals 0.63 s, straightedge 1.05 s (was 1.96 s).
- Snap pick (gather radius 0.25 + Intersection snap, 750 k points, every node loaded): 22.5 ms. Under 50 ms: met. Corner found 0.8 mm from the origin.
- Overlap thinning (`offset_pair`, voxel 0.05, `TILE_POINTS`, 64 rayon threads; pts/s counts 2n, the points of both clouds): 1 M per cloud -> 176 ms, 11.4 M pts/s (one tile, so one thread); 10 M -> 518 ms, 38.6 M pts/s. 10 M at 20 M pts/s or more: met. One 10 M run: 8 tiles, 31.9 M points read with margins and box overreads, read 2.12 s and count 0.84 s summed over tiles, 27.9 % selected.
- Round close: `docs/round-08-acceptance/README.md` (all rows re-run in one session on the CPU). Target missed: LAS export with fields, 6.89 M pts/s against 20 M pts/s. All other CPU targets met. Later met: 21.5 M pts/s with parallel encoding (`3688b03`, desktop run in the same file).

## Owed to the owner (round 08)

- Plan 03 (GPU C2C) on a GPU machine, or smaller query cells first (plan 02 measurements); the 50 M pts/s gate stands.
- Real-app checks of plans 01, 02, 04, 05 and 06: the Owner real-app checklist in `docs/design/divergences.md` and each plan's owner step.
- The py4dgeo fixture for M3C2.
- Laptop acceptance (RTX 4050) of the spec 14 table and the 2B+ project: `docs/round-08-acceptance/README.md`. Measured here on a QEMU VM (64 vCPU, no GPU): LAS export with fields 6.89 M pts/s against the 20 M pts/s target; all other CPU targets met.
- CloudCompare comparisons of C2C, M3C2, plane fit and plane detection.
- Orbit p95 during each job (decision 22).
