# Round 05 Progress

Spec: [registration-design.md](../../specs/round-05/registration-design.md).
Plans are written one at a time: 01 transform scale, 02 registration engine
in `cirrus-core`, 03 operation report and charts, 04 the Register tool UI,
05 charts window, residual map and the design-system pass.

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
- Parked: the report's plane tolerance line has no unit hint on scaled clouds; plan 03. Resolved in plan 03 (d6c808a): it prints "(cloud-local source units)".
- Parked: core `ExportCloud.local_to_world` doc does not state that it assumes a uniform scale; plan 02.

## Plan 02 — Registration engine

File: [02-registration-engine.md](02-registration-engine.md)

| # | Task | Status | Commit |
|---|---|---|---|
| 1 | Linear algebra, similarities and the pair solve | done | 1b9aef5 |
| 2 | Synthetic scenes, cloud loading, region and common-spacing sampling | done | b9c9e67 |
| 3 | Normals and the fine alignment loop | done | f52a555, 8541d2b |
| 4 | Scores and the never-worse guard | done | b4e0654, d162d78 |
| 5 | Bootstrap σ, degeneracy and bounded scale | done | 0027dd7, a5d3462 |
| 6 | Determinism and performance | done | 78ad6a3, fd907b7 |

Final review fix: 26c9a0c (refuse a non-positive registration scale; validate all parameters).

### Plan 02 release timings (`register_performance`, 64-thread dev machine, default parameters)

Scene: 1.5 M point TLS target (octree root spacing 0.4 m, 166 k points read, 107 k finest samples) and a 330 k point drone cloud with trees (0.5 m, 163 k read, 138 k finest samples), pair result 1 degree and a few centimetres off. The acceptance laptop is not measured.

| Measure | Target | Measured |
|---|---|---|
| Pair solve, 100 pairs | under 50 ms | 0.05 ms |
| First event after the call | under 1 s | 2 ms |
| `load *` + `level * sampling` + `level * normals` | under 3 s | 0.28 s |
| Sum of `level {k}` (converged after 2, 2 and 1 iterations) | under 5 s | 0.07 s |
| Sum of `level {k}` at the iteration limit (30 per level) | under 5 s | 0.67 s |
| Cancel on the first finest-level iteration | under 500 ms | 8 ms |
| Cancel from a timer at 20, 60 and 150 ms | under 500 ms | 56 ms worst |

The 5 s target holds with the own hash grid, so `kiddo` stays unneeded. Peak memory is not measured.

### Plan 02 rulings and parked items (owner to review)

- Ruling: Task 2 defines `Event` with only `Read { done, total }` and Task 3 adds `Iteration(IterationRow, Similarity)`, because `IterationRow` does not exist before Task 3. No cost if wrong.
- Ruling: `register_performance` asserts only in release builds. It is an ignored benchmark and debug timings mean nothing (spec builder-check 3). If wrong, the benchmark stays silent in debug runs.
- Ruling: the outlier flag keeps the spec rule (3x the median and 2x p). The test uses a near-centroid outlier, because least-squares smearing means a 4-pair set never flags (spec 7.2.2). You may want leave-one-out instead.
- Ruling: the collinearity refusal also checks the moving points, with the same message, because coincident moving picks gave a NaN scale. No cost.
- Ruling: the PROGRESS SHAs are filled in a final docs commit, as plan 01 did, because a commit cannot hold its own SHA. No cost.
- Ruling: the linalg helpers carry a temporary `#[allow(dead_code)]`; later tasks drop it as they use them.
- Ruling: the spec's flag rule stays and the weakness is parked for you, because the plan mandates it and changing it (leave-one-out or a robust residual) would change spec 7.2.2. The task review measured a 0.5 m outlier flagged 0% of the time at 4 pairs, 38% at 5, 71% at 6 and 97% at 8. Cost if wrong: "Check this pair" rarely fires with 4 to 5 pairs.
- Parked (owner): the flag rule is weak at 4 to 5 pairs (see the ruling above).
- Parked (minor): with `keep_vertical` and `estimate_scale`, inconsistent pairs could give a scale of zero or less with no guard (fixed by the final review fix 26c9a0c). A NaN sigma is not refused. The variable `z` in `pairs.rs` holds a matrix. The test helper `quat()` is duplicated. `pairs.rs` has redundant `use` lines. Test gaps: moving-point collinearity and 7x7 orthonormality.
- Ruling: the synthetic building has no gable end triangles, although the task brief said walls to z 6. This keeps the generator simple, and the roof planes still give the drone a gable roof. Cost: slightly less geometry variety in tests.
- Ruling: the eligible-point test limit is adjusted by the cloud offset, because the local frame is relative to `metadata.offset` and the literal brief value rejected all points. No cost.
- Parked (minor): `load`'s offset subtraction and matrix frame are untested with a translated matrix (`sample.rs`). `zip(keep)` truncates silently if `eligible` returns the wrong length (`sample.rs`). Region test gaps: the lasso branch, the `keep_inside = true` clip and the Subtract filter. No `Read` event when there are zero nodes. `in_region` duplicates the `select.rs` fold.
- Ruling: `serde_json` gains the `float_roundtrip` feature. It is an existing dependency, not a new crate, and the exact `Refinement` JSON round trip needs it (record persistence in plan 03 benefits too). Cost: marginally slower float parsing app-wide.
- Ruling: the TLS accuracy test uses 300k points per view and the octree test 100k (root spacing 0.5, sample 50k), instead of the brief's 40k and 30k, because the brief sizes are too sparse for 1 mm at h 0.1. Assertions are kept. Cost: about 10 s of debug test time.
- Ruling: the moving cloud is loaded with the overlap box mapped through the inverse pair result (`box_through(invert_similarity(start.matrix()), overlap)`), and the target load uses the overlap itself; both are expanded by `max_start`. The plan's "one box" is the overlap in pair-result world coordinates, and spec 8.4 wants nodes covering the region for both clouds. The task review reproduced the bug: with a +200 m shift the moving cloud read 0 points, so `refine` ended in `TooLittleOverlap`, 0.276 m off. No cost.
- Ruling: Task 3 keeps commit 8541d2b over d6da3b0. The earlier fix attempt (d6da3b0) held only the regression test, and 8541d2b is that test plus the `align.rs` fix, squashed onto f52a555. d6da3b0 stays in the reflog. No cost.
- Ruling: Task 4 accepts a replaced never-worse test scene: three separated plates, the overlap as a `Region` clip, and a target of up to about 83k points for ratio 50. The brief's literal scene (a 20 m hall, at most 3 000 points) ended in `TooLittleOverlap` in all 95 generated cases and ran out of points at seed 95, so it could not test the spec's claim of at least 95% improvement. Assertions are unchanged. Cost if wrong: the target exceeds "at most 3 000 points", and drone or thinned-TLS variants and plane edges are not exercised.
- Parked (owner): the score uses the nearest 3-D planar sample, which can sit on the wrong plane near plane edges. A touching-planes corner scene improved only 189 to 191 of 200 runs, below 95%. Real data has many edges.
- Ruling: the drone scale tests use 2 levels and `max_start` 0.3, with assertions unchanged. At `max_start` 0.2 the score saturates on 4 000 drone points about 0.5 m apart, and at 1.0 the estimate is biased low by 2e-4 to 6e-4. Cost if wrong: the tests do not cover default parameters on sparse drone data.
- Parked (owner): the scale estimate is biased low by 2e-4 to 6e-4 at `max_start` 1.0 on sparse drone clouds (seed 3 missed by 2.2 sigma). It is unbiased at 0.3.
- Ruling: `.with_min_len(64)` is accepted on the `par_iter` in `normals()` and `quality()`. A debug-build rayon worker overflowed its stack in the full suite (pre-existing; one old test needed 650 to 780 KB), and these are two one-line changes. Cost: slightly coarser parallel splits.
- Ruling: the degeneracy eigen-decomposition runs on the free unknowns, with rx and ry excluded under `keep_vertical`, instead of a literal 6x6 block, because fixed parameters cannot be weak. No cost.
- Parked (minor): `align.rs` grew from 1065 to 1399 lines (`Level::run`, `Level::uncertainty`).
- Ruling: the printed scale bound is rounded to 0.01% (the review caught `3.5000000000000004` for 0.035), because the spec wants a readable user warning. The copy for integer bounds is unchanged. No cost.
- Ruling: the timed-cancel test adds timer-thread cancels at 20, 60 and 150 ms after the call, each required under 0.5 s in release. The plan's single trigger fires right before a `check()` and cannot fail, and the spec says cancel from any phase. The engine is changed only if one of them fails. Cost if wrong: it passes trivially on this 64-thread machine, and slower laptops may still see phase-long latency (no cancel checks inside `sample_level`, normals, the field build and `Pass::sums`).
- Ruling: the final review fix wave covers the non-positive pair scale panic (Important 1) plus three minor fixes in one commit: the `uncertainty` timing row renamed to `bootstrap` (spec name), the `Refinement.sigma` translation doc corrected, and full parameter validation. The validation matters at the plan 03 deserialisation boundary, where a NaN radius hangs normals. No cost.
- Ruling: the refusal copy for a non-positive pair scale is "The pairs give a negative scale. Check the pairs." The spec has no copy, and this matches the existing refusal style. You may reword it.
- Parked (owner): when the scale is significant but its score is worse, the warning still says "Scale not significant". The copy is plan-mandated (`align.rs` around lines 1107-1116).
- Parked (minor): an empty log (overlap lost at level 0, iteration 0) offers `Refined` although the result equals the pair result. Harmless.
- Parked (plan 04): `load` walks the whole hierarchy under the box before picking a level, so it reads the full hierarchy on 2B projects. Measure it in plan 04 acceptance.
- Ruling: `bootstrap_draws` must be at least 2, and the test `unknown_sigma_keeps_the_pair_scale` is dropped, because its single draw is now refused and a refusal test replaces it. One draw can never give sigma, so refusing it is clearer than a silent "not significant". Cost: the fail-closed sigma guard is no longer exercised end to end (it is still reachable through lost overlap).
- Parked (minor): `refine()` runs `overlap_box` and both octree loads before `refine_points` refuses a non-positive start scale, so the refusal comes after the I/O. Plan 03 may check earlier.
- Parked (minor): the `bootstrap_draws` and `bootstrap_cells` refusal text reads "1 to 4294967295" (the upper bound is `u32::MAX`).
- About 40 minor review notes were triaged LEAVE by the final review; they live in the branch's review history.

## Plan 03 — Operation report and registration records

File: [03-operation-report.md](03-operation-report.md)

| # | Task | Status | Commit |
|---|---|---|---|
| 1 | The operation report | done | a4ff3f2, 43391b7 |
| 2 | Registration records in the scene | done | cafee46 |
| 3 | The registration report | done | e8c978c |
| 4 | Processing report line, Inspector section and report export | done | d6c808a |

Final review fix: a36b0ad (the transform tolerance test now fails without the 1e-12 tolerance; Markdown numbers keep millimetres).

### Plan 03 rulings and parked items (owner to review)

- Ruling: each task commit set its row to `done`, and the SHAs are filled in this final docs commit, because a commit cannot hold its own SHA (as in plans 01 and 02). Cost if wrong: one extra docs commit.
- Ruling: the Task 1 SVG snapshot was checked by reading its text (title, legend, ticks, dashes, markers, coordinates) instead of opening it in a browser, because subagents have no browser. Two reviews recomputed the coordinates by hand. Cost if wrong: a visual layout flaw slips to the plan 04 screen check.
- Ruling: where an engine field name in the plan differed from `cirrus-core`, the implementer was told to use the real field with the same meaning. None differed. No cost.
- Ruling: the Scale chart's x is the row index over the whole log, so it starts at the first scaled row. The plan says "x of log charts = row index from 1 over the whole log", and this lines up with the Convergence chart. Cost if wrong: x numbers under the "Iteration (finest level, scale estimated)" label start mid-run; a one-line change.
- Ruling: `iterations.csv` prints `iteration` 1-based, like `level`, because the brief makes `level` 1-based and mixed bases would confuse. Cost if wrong: off by one against engine logs.
- Ruling: pick precision is printed as √(σm² + σt²) without the engine's private 1e-4 m floor, as the brief's formula says. Cost if wrong: for picks finer than about 0.07 mm the report shows a precision below the one the guard used. The cleaner fix is to make `pairs::precision` public and call it.
- Ruling: the summary `scale` row is the engine similarity scale, relative to the moving cloud's scale at solve (its definition says so), while the Inspector headline shows the absolute cloud scale. This is the brief, literally. Cost if wrong: the two numbers differ when the moving cloud was already scaled before the solve.
- Ruling: Markdown numbers keep at least 3 decimals (`decimals = max(6 − ⌊log10 |v|⌋, 3)`), which changes the plan's "7 significant digits" Decision. The final review found georeferenced world coordinates (1e5 to 1e7 m) printed to the metre in `report.md`. All six brief test values still hold, and the CSV is unchanged. Cost if wrong: Markdown numbers of 1e4 or more show more than 7 significant digits.
- Parked (plan 04): Apply must store `record.result = TransformDto::from(&applied)` of exactly the transform set on the cloud. Translation, pivot and scale compare exactly, so anything else marks the record "Not current" at once.
- Parked (plan 04): "{target} was removed after this alignment" also shows for a target that is missing on disk or still opening. The plan derives "removed" from "not open". Fix: skip IDs in `unresolved_clouds`. Resolved in plan 04 Task 1.
- Parked (plan 04): `save_registration_report` does nothing, silently, when the record's ID was replaced while the folder picker was open. This becomes reachable once plan 04 can replace records; show an error then. Resolved in plan 04 Task 1.
- Parked (plan 04): a Line, Dashed or Step series with one point draws nothing in the SVG. Decide once for the SVG and `egui_plot`. Resolved for the SVG in plan 04 Task 1 (draws a dot); `egui_plot` follows in plan 05.
- Parked (minor, triaged LEAVE by the final review):
  - Task 1:
    - Non-finite chart points are not filtered. Engine outputs are finite.
    - Chart and table titles and column headers are not Markdown-escaped. They are fixed words.
    - A write that fails midway leaves a part-filled folder, which later writes then refuse.
    - The legend width is estimated at 6.5 px per character, and y tick labels of 7 or more characters can touch the rotated y label.
    - The slug keeps leading and trailing `-`.
  - Task 2:
    - The test module repeats imports.
    - `add_registration` uses `saturating_add`, where `add_measurement` uses `+ 1`.
    - The `scene_file.rs` doc "absent before version 4" is slightly off.
    - `validate` does not refuse two records for one moving cloud.
    - The skipped fixture builds an unused lattice.
  - Task 3:
    - Untested exact-copy branches: `Shapes on`, `Clip box of`, `Whole clouds (no region).` and `not applied yet`.
    - The summary rows are untested beyond their names.
    - The Scale paragraph rounds the bound to 0.01 %, as the engine warning does.
    - `registration.rs` is about 1 300 lines, and the six-argument row closure in `summary_table` reads poorly.
  - Task 4:
    - The record lookup `find` is duplicated in `export_dialog.rs` and `panels.rs`.
    - The picker wiring is untested, like `SaveReport`'s.

## Plan 04 — Register tool

File: [04-register-tool.md](04-register-tool.md)

| # | Task | Status | Commit |
|---|---|---|---|
| 1 | Reference cloud and plan 03 leftovers | done | |
| 2 | The registration session | pending | |
| 3 | Refine as a background job | pending | |
| 4 | The Register tool and its Clouds step | pending | |
| 5 | Pairs and Region steps | pending | |
| 6 | Refine, Review and Apply | pending | |

## Plan 05 — remainder (not written yet)

Write after plan 04 is merged and verified.

- Charts window (spec 7.2.5, 10.3): non-modal, tabs Convergence, Residuals, Pairs, Scale, drawing `registration::charts()` with `egui_plot = "0.34.1"` (requires `egui ^0.33.0`; 0.35 needs egui 0.34) and the bounds from `Chart::axes()`. A one-point series draws as points, as the SVG does since plan 04. Adds Review's "Charts…" button and the Refine step's live convergence plot.
- Review "Export report…" before Apply (record ID 0, "not applied yet", per plan 03).
- Residual colour map (spec 8.10, builder-check 6): keep `refine`'s `ResidualField`, a per-node scalar computed on the read workers (class overlay pattern), a renderer "Scalar" colour mode with a diverging ramp clamped at ±d_final and grey for "no match", the legend at the viewport's bottom left, and Review's "Colour by residual". The ramp must avoid the tints `#D4D4D8` and `#A78BFA` and the pair colours.
- Design-system pass (spec 7.5): rewrite section 15; fill the `reg` icon row (`INTERSECT`), the tool table and section 9 Register rows, the ramp in the data colour table, and `R` and `Tab` in the keyboard map. Log divergence rows for every difference from board 07 and for plan 04's list ("Divergences for plan 05" in its Decisions). Add Scale to D-063 (plan 01 parked).
- Owner acceptance on the 2B+ project (spec 11.1): orbit p95 while refining, cancel within 500 ms, first progress within 1 s, peak job memory, and the `load moving` and `load target` timings in the registration report (plan 02 parked: `load` walks the whole hierarchy under the box). If orbit p95 misses, lower the job's thread count first. Then compare the result with CloudCompare on the same picks.
