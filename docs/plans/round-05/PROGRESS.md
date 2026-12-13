# Round 05 Progress

Spec: [registration-design.md](../../specs/round-05/registration-design.md).
Plans are written one at a time: 01 transform scale, 02 registration engine
in `cirrus-core`, 03 operation report and charts, 04 the Register tool UI,
05 charts window, residual map and the design-system pass, 06 the register
split and transform history ([registration-split.md](../../specs/round-05/registration-split.md)).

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
| 1 | Reference cloud and plan 03 leftovers | done | 46aa849 |
| 2 | The registration session | done | 44b5008 |
| 3 | Refine as a background job | done | 085b9d9 |
| 4 | The Register tool and its Clouds step | done | f6c2edc, ec30554 |
| 5 | Pairs and Region steps | done | 2240a88 |
| 6 | Refine, Review and Apply | done | 9da3a30 |

Final review fix: c15916d (Ctrl Z after Apply undoes the Apply instead of popping region shapes; a refinement goes out of date when class visibility, either clip box or the active edit layers change; no awaited-match label while a row is selected; late picks outside Pairs are ignored; Del is refused while a refine runs). Snapshot refresh: a379f0a (UI snapshots now show the Register rail icon).

### Plan 04 rulings and parked items (owner to review)

- Ruling: each task commit set its row to `done`, and the SHAs are filled in this final docs commit, because a commit cannot hold its own SHA (as in plans 01 to 03). Cost if wrong: one extra docs commit.
- Ruling: Register snapshots are unit tests in `register_panel.rs` (as `dialogs.rs` does), run with `cargo test -p cirrus-app register_panel -- --ignored`; the final check also ran `--test ui_snapshots`. No cost.
- Ruling: implementers ran on Sonnet for Tasks 1 to 3 and on Opus for Tasks 4 to 6, because Tasks 5 and 6 integrate into the `app.rs` frame loop as much as Task 4. Cost if wrong: token spend only.
- Ruling: after Apply or Discard the fresh session is built from the scene as it is (the applied target still selected) and then its own target is selected, which gives "the next unaligned cloud" of the Decisions. Cost if wrong: a different cloud is offered first.
- Ruling: commit trailers name the model the implementer ran on from Task 2 on; 46aa849 keeps an Opus trailer although Sonnet wrote it. Cost if wrong: one imprecise attribution line.
- Ruling: `Session` keeps a private cache of the pair's cloud names (not in the plan), because a cloud removed straight from the scene has no name left for `Registration ended: {name} was closed.` Cost if wrong: one extra field.
- Ruling: review fix rounds ran a fresh implementer with the brief, the report file and the findings instead of resuming the original one, because every subagent ran in the foreground. Cost if wrong: some context re-read per round.
- Ruling: Task 4's fix keeps the reference fixed when it changes outside the panel: when the moving cloud becomes the reference (the scene-panel "Use as reference" or the fallback after a close), the session swaps the pair, cancels a running refine and returns to Clouds. The swap shows no message. Cost if wrong: pairs are cleared without a word.
- Ruling: while the tool is Register and no session exists, `poll_register` starts one as soon as two clouds are open (after a scene replace, a pair cloud closing with two or more left, or `--tool register` at launch). Cost if wrong: a session the user did not ask for.
- Ruling: Task 5 judgment calls accepted: clicking the selected pair row deselects it (else every later pick replaces that pair); Region Skip unticks both region options; pair marks draw in every step while the tool is active.
- Ruling: the refinement's eligibility snapshot (visible classes, both clip boxes, both clouds' active edit layers) is kept next to its `Setup` in the session only, not in core `Setup` or the saved record. Cost if wrong: the record does not say which classes or clip the refine sampled.
- Ruling: the stale note keeps the plan's exact copy ("the pairs, region or options changed since it ran") although it now also shows after a class, clip or edit-layer change. Cost if wrong: a slightly misleading reason; a copy change in plan 05.
- Parked: Review hides engine warnings ending in "Keeping the pair result." so the verdict shows once, and re-derives the refusal reason (score, else pair precision) from the qualities. Correct for today's engine wording; a wording change shows the verdict twice. Better: the engine exposes the refusal reason.
- Parked: reading progress fills 0 to 30 % twice (once per cloud), as the plan's formula does.
- Parked: the job row appears one frame after Run (`poll_register` runs before the panels).
- Parked: an active edit layer that finishes rebuilding during a refine makes the result out of date at once (its `complete` flag is in the eligibility snapshot). Re-running fixes it.
- Parked: the Show control and the pair marks (disc, dashed ring, label) are not in any snapshot (the headless viewport is empty, and `--screenshot` hangs on this machine). Check them in the plan 05 screen pass.
- Parked: with a pending selection outside the Region step and an empty history, Undo reads enabled and Ctrl Z does nothing. Ctrl Z in Clouds, Pairs, Refine and Review reaches earlier scene edits; there is no per-pair undo.
- Parked: "Assign selection here" in the class tree looks enabled in Register (`can_assign` ignores `command_state`); it does nothing and never touches the region. Select All and Invert still edit the region while registering (the spec names only Del, Enter and the selection bar).
- Parked: the Preview toggle is disabled while on if the solve fails (fewer than three pairs), and preview resumes when a third pair returns.
- Parked: the `Picked ±… mm` status line stays into later steps; the Region checkbox wraps as "(1 / shape)" at 280 px; the Region lasso acts on the selected cloud, which the user can change in the scene panel.
- Parked: a session can start before the saved reference cloud has loaded, with the first open cloud as the fallback target; the Clouds step then shows the "not aligned yet" warning.
- Parked: the cancel tests assert under 500 ms (plan-mandated) and may flake on a loaded CI machine.
- Parked: legend swatch of a one-point Line series in the SVG report is still a line while the plot draws a dot.
- Parked: `RowAction::Reference` selects the row and commits a pending preview first, as Fit and Rebuild do.
- Parked: small cleanups: `Session::progress` has an unused `scene` parameter (kept for the plan signature); the eligible-mask closures in the job are near duplicates; `register_panel.rs` looks up clouds by hand where `register_tool::cloud` exists; `set_clouds` accepts moving == target (the UI cannot reach it); the literal "That cloud is no longer open." appears three times.
- Parked: test gaps: no solved-state Pairs snapshot (the 280 px fit of the implied tilt and scale lines, the RMSE footer and `Check this pair` is unchecked); no tests for Refine inputs disabled while running, the Apply error path, replacing the scene mid-refine, Region-step Ctrl Z in Register, the refusal-warning filter or the pair-precision sentence.
- Divergences for plan 05 (log against board 07 with the plan's list): Review puts each row label on its own line with the two value columns below it (two values beside a label do not fit 280 px); the `Show` radio is hidden without a current refinement; the guard and stale sentences are drawn in `WARNING`.

## Plan 05 — Registration charts, residual map, design pass and release prep

File: [05-register-charts.md](05-register-charts.md)

| # | Task | Status | Commit |
|---|---|---|---|
| 1 | Plan 04 leftovers | done | ea176d1 |
| 2 | Charts window and the live convergence plot | done | dab196d |
| 3 | Export a report before Apply | done | ac3d668 |
| 4 | Scalar colour mode in the renderer | done | 887e5a3 |
| 5 | Residual colour map in Review | done | cf7d89e, 509e543 |
| 6 | Bounded real-app capture | done | 941f4b3 |
| 7 | Design-system pass and release prep | done | d78702b, 62533c6 |

Final review fix: a935f5d (tests for the refused draft report and the refusal not repeated as a warning; viewer guide and design-system wording matched to the code; scalar overlay docs; D-106 to D-113 commit cells).

### Plan 05 rulings and parked items (owner to review)

Rulings (controller, during execution):

- Ruling: `GpuPoint` stays 36 bytes. While a scalar overlay is installed on a cloud, the read workers set `NodeData.scalar` and `pack_node_range` writes it into `rgb_intensity[3]` (the intensity slot), as the class overlay replaces `class_index`; NaN means no value; Scalar mode reads that slot; removing the overlay reloads the nodes. This overrides the plan's "Scalar storage" decision (40-byte record, `@location(4)`). Why: the app is built for speed, a 10 % point-budget loss for a Review-only overlay is not acceptable, and spec 13 wants scalar memory only while the map is on. Cost if wrong: Intensity mode on the moving cloud would show residuals during Review only.
- Ruling: Task 4 tests adapted to the intensity slot: the pack test checks `rgb_intensity[3]` (raw intensity when no overlay), `gpu_record_has_exact_budgeted_size` stays 36, and the GPU "overlay removed" step asserts the pixels are no longer `SCALAR_NONE`. The CPU NodeData budget still counts the scalar vector. Cost if wrong: a weaker removal check.
- Ruling: each task commit set its row to `done`; SHAs are filled here. A commit cannot hold its own SHA. Cost if wrong: none.
- Ruling: register snapshots were allowed to go stale in Tasks 1 to 3 and were refreshed in Task 5. This avoided reviewing the same PNGs three times. Cost if wrong: a stale snapshot found late (none was).
- Ruling: `plot_chart` sets its start view with `include_x`/`include_y` at the chart axes and a zero margin, not `default_x_bounds`/`default_y_bounds`. In egui_plot 0.34.1 the default bounds reset every frame, so drag and zoom never persist. The start view and the double-click reset still equal `Chart::axes()` (tested). Cost if wrong: none in behaviour.
- Ruling: the charts window also closes when the pairs stop solving, because `charts()` needs a `Setup`. Cost if wrong: the user reopens it after fixing the pairs.
- Ruling: a refinement with scale estimated shows five chart tabs (Scale is the fifth), per the plan's chart-tab decision. Cost if wrong: none.
- Ruling: commit trailers follow each agent's own attribution (Sonnet or Opus); no amends. Cost if wrong: none.
- Ruling: read workers take one `Overlays { class, scalar }` value instead of two maps, to stay under clippy's argument limit. Cost if wrong: a small refactor of overlay plumbing.
- Ruling: the GPU scalar check is a named section of `class_palette_colours_and_hides_points`, not a separate `scalar_overlay_colours_points` function. It shares that test's fixture. Run it with `cargo test -p cirrus-render class_palette_colours_and_hides_points -- --ignored`. Cost if wrong: one test name fewer in the output.
- Ruling: the residual legend is drawn right after the Show control block, at `viewport_frame.area`, because that block is skipped headless and the required test could not see the legend. `area` equals the viewport rect in the real app. Cost if wrong: the legend moves if they ever differ.
- Ruling: the legend has a `NO_MATCH` swatch before `grey: no match`, giving the required `theme::NO_MATCH` a consumer. Cost if wrong: one swatch to remove.
- Ruling: a Pairs/Refined flip on the same cloud installs the new overlay with one reload, not a clear and an install. Cost if wrong: none (same result, half the reloads).
- Ruling: Task 5 fix (review finding): each cloud's scalar overlay carries a stamp. `set_scalar_overlay` bumps it and purges the cloud's decoded nodes and queued uploads, and `poll` drops nodes read under an old stamp so the streamer reads them again. Before this fix, a node decoded under an old overlay could keep the wrong scalar indefinitely. Cost if wrong: a little extra re-reading on each toggle or flip.
- Ruling: Task 6 run 2 collected debug logs instead of the `WGPU_BACKEND=vulkan` retry. The brief's retries are for a surface-timeout signature, which never appeared, and Vulkan cannot present on this machine. Cost if wrong: one untried variant; the owner checks the real app.
- Ruling: the capture give-up line adds the path in parentheses after the exact plan copy. Cost if wrong: none.
- Ruling: Task 7 did not compare board 07 visually; "Compare the Register snapshots with board 07" is on the owner list. The board is a claude.ai artifact and an agent's image comparison is unreliable. Cost if wrong: the owner does the comparison.

Parked (owner to review; none blocks the release):

- Saved records with `offered == Pairs` from before plan 05 have no `refusal`, so a report shows the refusal as a `!` warning. No migration; round 05 is unreleased. The plan 02 file still quotes the old pair-precision wording (plans stay unchanged).
- Task 1 tests: `starts_with("Refine ")` on an already-filtered warning is tautological (the `refusal == last warning` assertion does the work), and the pair-precision test does not check the allowed value.
- Charts: the double-click test relies on kittest's 0.25 s step; the `set_clouds` log clear has no test.
- The stored-record report path clones the record before writing (negligible).
- `ColorMode::Scalar` passes a non-finite `limit` through unsanitised (`d_final` is finite by construction; the shader maps `limit <= 0` to grey). No tests for detach clearing the scalar overlay, `limit <= 0` or an infinite value; the GPU Rgb step checks white only (no RGB fixture).
- `set_scalar_overlay(None)` on an already-detached cloud leaves a small slot entry; `publish_view` runs once per purged node; `refined()` rebuilds the `Setup` several times per frame; no real-engine test of the Review install and clear; the upload-queue purge is covered only by the ignored GPU suite.
- Every Show flip or Colour by residual toggle blanks the moving cloud while it re-streams (owner acceptance item above).
- Pre-existing: the "send `Evicted`, then `publish_view`" ordering can delay a re-request until the next view change (a microsecond window); the Task 5 poll gate uses that path more often.
- Capture: the "60 s" is written twice (message and `Duration`); no test for a give-up when no request went out; the give-up needs the frame loop, so a hang before the first frame still needs an external `timeout`, and AGENTS.md does not say the 60 s counts from `--screenshot-after`.
- Export report… builds the draft when the folder is picked, and the picker does not block the window. Apply or Discard while it is open gives "Report not saved: …", and a Show flip exports the other result. This is deliberate.
- A hand-edited scene record with id 0 collides with `DRAFT`, so its Inspector export would write the session draft. The app never writes id 0.
- Docs: D-111 and D-113 "Design says" cells are not quotes from the board or spec; reword them after the board 07 comparison. D-028 and D-036 keep Plan `later` with decision `fix app`, and D-036 is closed although its Preferences button stays with D-008. The viewer guide says aligned clouds show a tick in every list, but the reference shows "(reference)" instead. desktop-viewer.md has one long line. README's Releasing example still tags `v0.1.0`.
- Out of plan scope: the charts window stays open after leaving the Register tool, since the session is kept; and `ResidualField::residuals` uses rayon inside the read workers, competing with edit jobs for the global pool (this matters only if an edit runs during Review).

- Task 6 capture environment: the dev machine's Windows session was a disconnected remote-desktop session (`query session`: Disc, LogonUI running) on the Microsoft Basic Display Adapter; wgpu's only adapter was DX12 "Microsoft Basic Render Driver" (WARP, CPU). Vulkan has no `VK_KHR_surface`/`VK_KHR_win32_surface` and GL is 1.1, so the `WGPU_BACKEND=vulkan` variant cannot present here and was not run.
- Task 6 run 1 (the brief's command, release build, `timeout 120`): exit 2 after 76 s with the give-up line. No `Dropped frame`, no `Screen can't be captured`, and the frame loop ran until the give-up, so neither a surface timeout, a startup failure nor a surface format. Likely cause: no frame reaches the screen in a disconnected session.
- Task 6 run 2 (same command, `RUST_LOG=warn,egui_wgpu=debug,eframe=debug`, used instead of the Vulkan variant): exit 2 after 76 s; the logs add only the WARP adapter pick and `Event::Resumed`, no surface error.
- Task 6 run 3 (`WGPU_DX12_USE_FRAME_LATENCY_WAITABLE_OBJECT=none`): exit 2 after 75 s, same stderr. No environment workaround found; captures likely need a connected desktop session.

### Owner acceptance before tagging v0.2.0

- On the 2B+ project (spec 11.1): orbit p95 while refining (at most 33.3 ms, none above 250 ms), cancel within 500 ms, first progress within 1 s, peak job memory under 1 GB beyond the idle budget, and the `load moving` and `load target` timings in the registration report (plan 02 parked: `load` walks the whole hierarchy under the box). If orbit p95 misses, lower the job's thread count first.
- Residual map: first coloured nodes within 1 s of the toggle, frame time unchanged once loaded; check that flipping Show or ticking Colour by residual re-streams the moving cloud quickly enough.
- Compare a registration with CloudCompare on the same picks.
- In the real app: the Register tool, pair marks (disc, dashed ring, label), the Show control, the residual map and legend, the charts window.
- Compare the Register snapshots with board 07.
- Decide the plan 05 divergence rows; then update board 07 to match.
- Tag and push `v0.2.0`.

## Plan 06 — Register split and transform history

File: [06-register-split.md](06-register-split.md)

| # | Task | Status | Commit |
|---|---|---|---|
| 1 | Transform steps and the matrix text format | done | 877bc6a |
| 2 | History in the scene, undo and the scene file | done | f9430f9 |
| 3 | History section, matrix dialog and CSV export | done | 17a1afd, 6f3a006 |
| 4 | Two tools and the floating pairs dialog | done | a909e7e, 2b4cbd3 |
| 5 | Fine align from the current transform | done | 32743eb |
| 6 | Design system, divergences and the viewer guide | done | 5e3f966 |

### Plan 06 rulings and parked items (owner to review)

Rulings (controller, during execution):

- Ruling: history-versus-cloud checks compare `cloud_matrix` entrywise within 1e-9 instead of exact `Transform` equality, because quaternion renormalisation breaks exact equality; pivot-only edits add no step. Cost if wrong: a weaker test.
- Ruling: `apply_inverse` and `apply_matrix` share one private helper (matrix, `transform_for`, `set_transform_as`). Cost if wrong: none.
- Ruling: the staleness test gives the second cloud two transforms before `finished`, so reverting to step 0 is real; the plan's test reverted a cloud with no steps. Cost if wrong: none.
- Ruling: `picks()` (enabled, complete pairs) is introduced in Task 4 and used by `pairs()` and `record()`; Task 5 reuses it. Cost if wrong: none.
- Ruling: the Task 4 commit may ship the Fine align tool before it can run (Task 5 wires start and entry); the branch merges whole. Cost if wrong: one intermediate commit has a dead tool.
- Ruling: Task 4's snapshot step runs the ignored tests filtered to the snapshot names, because the plan's filter would also run parked failing tests. Cost if wrong: none.
- Ruling: Task 4 replaces the design-system section 5 `reg` row and the section 13 `Register | R` row, so `R` is not listed twice. Cost if wrong: none.
- Ruling: the rotation check in the matrix round-trip test uses entrywise `abs_diff_eq` at 1e-12 instead of `angle_between`, whose acos floor is about 1e-8. Cost if wrong: none.
- Ruling: the round-trip tolerance is `|a-b| <= 1e-12 * max(1, |a|)`, since pure relative fails small entries and pure absolute fails survey translations. Cost if wrong: none.
- Ruling: the survey-offset test compares points against the parsed matrix applied directly, at 1e-6, since 12-decimal rounding at coordinates near 2e6 already reaches about 1e-6 against the original. Cost if wrong: a looser tolerance if orthonormalisation exceeds it.
- Ruling: the `Scene` and `SceneFileV1` literal sites the plan lists were wrong; the real ones are `app.rs`, the `scene.rs` tests, `scene_file.rs` and `view_cube.rs`. Cost if wrong: none.
- Ruling: the matrix dialog uses the charts window style, as the spec says (section 3.2), not the plan's `filter_dialog` style. Cost if wrong: none.
- Ruling: Task 3 also runs its new snapshots with `--ignored`, so they are verified when created. Cost if wrong: none.
- Ruling: clicking a row number in the pairs dialog selects the row (spec 2.1), which neither task listed. Cost if wrong: a little extra code.
- Ruling: Task 5's test command is `cargo test -p cirrus-core -- guard refine_without`, since cargo takes one filter before `--`. Cost if wrong: none.
- Ruling: Task 5 keeps the plan's scope for report wording (Start paragraph, guard text, series name); leftover pair wording in no-anchor Fine records is parked. Cost if wrong: slightly misleading report wording for no-anchor Fine records.
- Ruling: the Task 4 fix round (`Order::Foreground` on the Show control) was re-reviewed by the controller on the one-line diff, not by a reviewer seat. Cost if wrong: an overlap regression unseen until the final review.
- Ruling: accept the implementer's change to `refine_without_pairs_starts_at_max_start` (max start 10.0, recovery 5 mm and 0.02 degrees), because the plan's test could not fail on the old code and no-anchor recovery is 2.4 mm. Cost if wrong: a looser recovery bound than the plan wanted.
- Ruling: accept the charts window guard that closes the window on an empty chart list instead of indexing `charts[0]`, which would panic for no-anchor Fine. Cost if wrong: none.
- Ruling: the final review's new Minors are parked (Show control over the pairs dialog header at 1600 px, matrix dialog taking any paste in the frame, Apply inverse on an untouched cloud's Start row doing nothing silently, `assert_history_matches` passing vacuously). The reviewer rated them non-blocking and the layout is an owner call. Cost if wrong: small UX papercuts ship.
- Ruling: all deferred Task 1 to 5 Minors, the parked P1 and the leftovers of the Task 5 wording ruling are parked per the final reviewer's triage; none is load-bearing. Cost if wrong: follow-up cleanup.

Parked (owner to review; none blocks the release):

- Closed clouds keep their history steps in memory for the session (not saved; `scene.rs` `remove_cloud` could filter them).
- No-anchor Fine records keep pair wording in the Method paragraphs (Fine alignment, Scores), the `Applied: pair result` and `Error, pair result` chart series, `pair_rmse` 0 in `summary.csv`, and "Refine was skipped; the pair result was applied."
- Show control covers the pairs dialog's header row at the default 1600 px window, wider with survey coordinates; the dialog could start below the control or cap its width. Not verified in the real app.
- The matrix dialog reads every paste in the frame, so pasting 16 numbers into another text field with the dialog open overwrites the grid.
- Apply inverse on the Start row of a cloud still at identity does nothing and says nothing; an "Inverse of n" label can name a step number that later belongs to another step.
- `assert_history_matches` returns early with no steps, and the opened scene's matrix is not checked against its last step.
- Task 1: extra NaN and empty-RMS asserts missing; `change` panics on an out-of-range index (callers pass validated ones); `steps_csv` was public before use.
- Task 2: history can outlive the 128-step undo stack (by spec).
- Task 3: the cloud lookup is repeated three times; history rows are rebuilt while the section is collapsed; the silent `Ok(false)` and missing-cloud Matrix paths; Invert, Copy, Esc and Cancel are untested; hardcoded offsets.
- Task 4: `undo_pops_selection` under Align by pairs; a reference swap in the inactive session reselects; no `poll_register` Align test; the pairs dialog has no scroll or height cap; Apply and Discard recreate the session by hand; the row checkbox has no accessible label.
- Task 5: the pair-gap tolerance in the panel tests is 0.005 (was 0.002); Charts… opens then closes for a no-anchor Fine without a refinement (disable the button); no anchors test with picks different from pairs; one doc line is about 118 characters; the no-anchor recovery tolerance is loose.
