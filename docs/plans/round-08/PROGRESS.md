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

### Plan 02 rulings

- Ruling: plan 03 (GPU C2C) goes ahead — measured CPU C2C is 2.8 M pts/s, far under the 50 M pts/s gate of decision 7, and even a 10x faster laptop CPU would stay under it — cost if wrong: a compute pipeline built where a parallel-tile CPU pass might have sufficed; note the CPU pass runs tiles serially (reads and grid build single-threaded), so parallel tiles are the cheaper first lever to measure on the laptop before writing plan 03.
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

### Owed to the owner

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
