# Round 05: registration

Status: implemented by round 05 plans 01 to 06 (updated 2026-12-13); superseded in part by [registration-split.md](registration-split.md). Written as draft for owner review (2026-12-12). Decisions marked "owner" were made with the owner; everything else is the author's call and is listed in section 14. The operations roadmap ([operations-roadmap.md](operations-roadmap.md)) summarises this design; where the two disagree, this file wins.

Superseded in part (2026-12-13) by [registration-split.md](registration-split.md): two tools, the pairs dialog, Fine align from the current transform, and the transform history. Where the two disagree, the addendum wins.

## 1. Intent

A heritage survey usually arrives as 3 to 5 terrestrial laser scans (TLS), some partial SLAM clouds and one drone cloud, often photogrammetric, whose scale can be off. Today the owner aligns them in CloudCompare: pick point pairs, then run ICP. The ICP result is often worse than the picks, because the clouds see different things (the drone sees roofs and terrain, the scanner sees façades and interiors), their densities differ by an order of magnitude, and ICP pulls on every point.

Cirrus registration aligns each cloud to a reference with a guided, pairwise workflow: picks give the coarse fit, an optional region says which part the clouds share, and a fine alignment that uses only the shared, evenly sampled part polishes the fit. The fine result is applied only if it is measurably at least as good as the picks. Every step shows its numbers, and every result can be exported as a small report a surveyor can file with the deliverable.

Success: the owner registers a real project (TLS, SLAM, drone) in Cirrus, gets a drone cloud that sits on the scans with its scale corrected and reported with an uncertainty, and never sees a fine alignment silently undo a good manual fit.

## 2. Goals

1. **Guided pairwise registration (owner).** The user chooses a reference cloud (usually TLS, the metric reference) and aligns every other cloud to it, or to a cloud already aligned (chain).
2. **Point-pair solve (owner).** Three or more pairs give a rigid or similarity transform (Horn/Umeyama), scale optional, with per-pair residuals.
3. **Optional overlap region (owner)** drawn with the existing lasso, plane and clip box tools.
4. **Fine alignment on the shared region only (owner):** common spacing, shrinking correspondence threshold, normal compatibility, robust point-to-plane, coarse-to-fine over octree levels, picked pairs kept as weighted anchors, scale opt-in, bounded and reported with uncertainty.
5. **Never worse than picking (owner).** Before/after scores on the pairs and on the overlap; a worse fine result is reported and not offered.
6. **Review, accept, revert (owner).** Accepting sets the moving cloud's transform as one undo step.
7. **Visible science (owner).** In-app charts (convergence, residual histogram, overlap, scale with uncertainty) and a per-point residual colour map on the moving cloud.
8. **Operation report (owner).** A shared mechanism that writes Markdown, SVG charts and CSV tables. Registration adopts it now; the LAS processing report and the filters adopt it in a later round.
9. **Similarity transforms (owner).** Cloud transforms gain a uniform scale, honoured by rendering, picking, measuring, the Inspector, the scene file, LAS export and the processing report.

## 3. Non-goals (v1)

- Automatic feature-based global registration (FPFH/RANSAC, FGR, TEASER++). Later, as a "suggest pairs" helper (owner).
- Joint multi-scan network or pose-graph adjustment. Overkill for 3 to 5 clouds; later (owner).
- Non-rigid or piecewise alignment. The residual colour map will reveal drone doming and SLAM drift; correcting them is later (owner).
- Georeferencing, control points, EPSG (owner). Round 06 reuses the pair solver for control points.
- Target detection (spheres, checkerboards) (owner).
- Top-down visual pre-alignment (drag and rotate a cloud in plan view). The Transform tool already moves clouds by hand; picks cover the rest.
- Side-by-side split viewport (board 07). See 7.3.
- Migrating the LAS processing report and the filters onto the operation report.

## 4. Anti-goals

- A fine result that is worse than the picks applied, or offered as the result, without saying so.
- A number in the panel or in a report that does not say what it measures, its unit, and the threshold or sample it was computed on.
- A scale change applied by default, or a scale that hit its bound shown as a valid estimate.
- A result that differs between two runs with the same inputs and parameters.
- Registration that blocks orbiting, or that reads the full resolution of a 2B point project.
- Any change to source points. Registration writes a transform and a record, nothing else.

## 5. Constraints

- egui/eframe 0.33.3 and wgpu 27 pins stay.
- One new dependency: `egui_plot`, the release paired with egui 0.33 (owner informed). Report charts are SVG written as text, no dependency.
- No other new dependency. Linear algebra (3x3 to 7x7) uses a small symmetric Jacobi eigen solver and a Cholesky solve in `cirrus-core`, in f64; nearest neighbours reuse the hash grid in `cirrus-core/src/edits/filter.rs` (cell size equal to the search radius makes a within-radius search exact). `nalgebra` and `kiddo` are not added unless a precision or speed test fails and the owner agrees.
- Registration math lives in `cirrus-core` (new module `register`, no egui, no wgpu). The app owns the tool, the jobs, the charts and the reports.
- Design system rules apply ([design-system.md](../../../design/design-system.md)). Every difference from board 07 becomes a divergence row.
- Targets of the operations roadmap section 4.2 apply: orbit p95 at most 33.3 ms while the job runs, cancel within 500 ms, first progress within 2 s.

## 6. Approaches

| Approach | What it is | Verdict |
|---|---|---|
| A. Guided pairwise against a reference | Picks, optional region, fine alignment restricted to the region, never-worse guard, per pair | **Chosen.** Works for 3 to 5 clouds with very different coverage; the user's picks and region carry the knowledge an algorithm lacks (what is shared); each step is inspectable. |
| B. Automatic feature-based global registration | FPFH + RANSAC/FGR/TEASER++ proposes coarse transforms, then ICP | Rejected for v1. Repetitive façades and building symmetry give wrong but confident matches; descriptors need tuning per density; drone/TLS cross-source matching is weak. Comes back later as a "suggest pairs" helper feeding approach A. |
| C. Joint multi-scan network | Pairwise links into a pose graph, global least squares | Rejected for v1. With 3 to 5 clouds aligned to one TLS reference, chained errors are small and visible per pair; the graph adds UI (link matrix) and a solver for little gain. Later, for campaigns of many stations. |

## 7. Workflow and UI

### 7.1 The Register tool

- Tool rail: Register, key `R`, last in the group with Measure and Inspect (design system section 6, region C). Tools menu: "Register (R)".
- Glyph `reg`: `egui_phosphor::regular::INTERSECT` (two overlapping shapes: two clouds brought together). The builder may swap it for `GIT_DIFF` if `INTERSECT` reads poorly at 20 px; record the choice in the icon map.
- Disabled with fewer than two clouds; tooltip "Register needs two clouds".
- Options bar: tool icon and name, then the step bar, then the step's hint.
- Step bar: `Clouds · Pairs · Region (optional) · Refine · Review`. Done steps show a tick in `OK`, the current step a filled `ACCENT` number, later steps an outlined number. Every step is revisitable by clicking it; going back keeps later inputs and marks later results stale.
- The Register panel replaces the Inspector (280 wide) while the tool is active. Transform values stay one click away: leaving the tool restores the Inspector.
- While the tool is active, only the two clouds of the pair are drawn (other clouds hidden for display only, restored on exit), and `Del`, `Enter` and the selection bar do not act on a pending selection (it is the region, 7.2.3).
- `Esc` cancels the pick in progress; with none, it returns to Navigate. The session (clouds, pairs, region, parameters, results) stays in memory until accepted, discarded, or the scene closes; pressing `R` resumes it. Sessions are not saved in the scene file.

### 7.2 Steps

#### 7.2.1 Clouds

```
CLOUDS
Reference   [ TLS_01 (reference) v ]   Use as reference
Align       [ Drone_2024        v ]
To          [ TLS_01            v ]   ✓ aligned clouds listed first
Drone_2024 is already registered to TLS_02 (12 Dec). A new run replaces it on Accept.
                                                     [ Next: pick pairs ]
```

- The scene has one reference cloud, stored in the scene file. Default: the first cloud. "Use as reference" sets it; it is also in the cloud row's context menu.
- The reference never moves: it is not offered under "Align".
- "To" lists every other cloud, aligned clouds (with a current record) first with a tick. Choosing an unaligned, non-reference target shows a warning: "TLS_03 is not aligned yet. Drone_2024 will follow it, not the reference."

#### 7.2.2 Pairs

```
POINT PAIRS                                   3 needed, 4+ better
#  To (target)        Align (moving)     Error     Error after refine
1  11.20  6.01  1.40  3.10  8.71  1.52   4.1 mm    —
2  23.51  7.30  9.82  15.02 12.40 9.91   3.6 mm    —
3  32.04  4.11  3.20  pick…
[x] Keep vertical axis (no tilt)        Pairs imply tilt 0.04°
[ ] Estimate scale                      Pairs imply scale 1.0132 (+13,200 ppm)
Pair RMSE 3.9 mm · pick precision ±4 mm      [ Preview ]  [ Next ]
```

- Click a point on the target, then the same feature on the moving cloud, in either order: a hit on the target fills the pair's target slot, a hit on the moving cloud its moving slot. A hit on any other cloud is refused with a reason. Picks use the existing GPU pick and store a point reference (node, record, cloud-local position), like measurements, so they stay valid when either cloud moves.
- Markers are numbered discs in the registration pair colours (design system section 2); pair `n` uses colour `(n - 1) mod 3`, so the number always disambiguates. A dashed ring marks the slot awaiting its match; a label "Click the match for pair 3" follows it.
- Each pick records its precision: the drawn point spacing of the hit node, the value the measure label shows as "± 4 mm at this zoom". The status line repeats it and says "zoom in to refine".
- Rows: click selects the pair (its markers turn `SKY`); `Del` removes it; re-picking a slot replaces it.
- The solve runs on every change once 3 pairs exist (instant). Each pair's error is shown; with 4 or more pairs, a pair whose error is above 3 times the median and above twice its pick precision is flagged in `ERROR` with "Check this pair".
- "Preview" moves the moving cloud to the pair result through the scene's transform preview (as Inspector edits do), so later picks happen on overlapping clouds. Discarding the session cancels the preview.
- Show control (floating, top centre of the viewport): `Both · Target · Moving`, `Tab` cycles. Each mode keeps its own camera, so the clouds can be far apart before the first solve. `F` frames the shown clouds.
- Tint (checkbox in the Show control, on by default): the target draws in one uniform registration tint and the moving cloud in another, without changing their saved colour mode. The two tints are data colours added to the design system table; they must differ from `PENDING`, `MEASURE`, the pair colours and the residual ramp (builder picks the values).

#### 7.2.3 Region (optional)

```
REGION                                         optional · whole clouds if empty
[x] Use the pending selection on TLS_01 (2 shapes)
[ ] Use the clip box of TLS_01
Left drag draws a lasso on TLS_01 · Shift adds · Alt subtracts
                                                     [ Skip ]  [ Next ]
```

- In this step a left drag draws a lasso through the existing Lasso code path (modes, depth, invert), on the target cloud. The Plane tool and the Clip box tool work as usual (switch with `P`, `C`, come back with `R`; the pending selection survives tool switches).
- The region is geometric: the lasso and plane shapes of the target's pending selection, and optionally the target's clip box. Filter steps in the pending selection are refused: "A region takes lasso and plane shapes only."
- A sampled point of either cloud belongs to the region when it is inside the shapes after mapping it into the target's local frame through the current transforms (8.3). The pending selection draws in `PENDING` on the target as usual; that is the region's display.

#### 7.2.4 Refine

```
REFINE
Max start distance   0.20 m      Levels      3
Iterations / level   30          Sample      200 k points per cloud
[ ] Estimate scale   bound ±2 %  Anchor weight  20 %
[x] Keep vertical axis
                                  [ Skip refine ]  [ Run ]
— running —
Level 2 of 3 · iteration 7 · threshold 31 mm · RMSE 6.2 mm · overlap 41 %
[convergence plot: RMSE per iteration, threshold dashed]       [ Cancel ]
```

- Run starts a background job, a row in the Activity popover ("Register Drone_2024 to TLS_01", level and iteration, cancel). The moving cloud's preview follows the current estimate, throttled to about 4 updates per second, so the user watches it converge.
- "Skip refine" goes to Review with the pair result.
- Parameters live in an Advanced section except Estimate scale and Keep vertical axis.

#### 7.2.5 Review

```
RESULT                                            Pairs      Refined
Score (truncated RMS, 0.20 m cut)                 14.8 mm    6.1 mm
RMSE (point-to-plane, 18 mm threshold)            9.7 mm     5.2 mm
Overlap (moving points within 18 mm)              33 %       41 %
Pair RMSE                                         3.9 mm     4.6 mm
Scale                                             1.0132     1.0127 ± 0.0004
! Weakly constrained along X (long flat wall). Add a region with another wall.
Show  ( ) Pairs result  (•) Refined result      [x] Colour by residual
[ Charts… ]  [ Export report… ]           [ Discard ]  [ Apply to Drone_2024 ]
```

- Every row names its unit and threshold; hovering a label gives its definition (section 8.8).
- The "Show" radio flips the preview between the two results.
- When the guard (8.8) rejects the refined result, the Refined column is shown in `INK_3` with "Refine made the fit worse (score 14.8 mm to 15.3 mm). Keeping the pair result.", and the primary button applies the pair result.
- "Colour by residual" switches the moving cloud to the residual colour map (8.10) for display only.
- "Charts…" opens the non-modal registration charts window (like the filter dialog): tabs Convergence, Residuals, Pairs, Scale (10.3).
- "Apply to <cloud>" sets the transform as one undo step and stores the registration record (9.3). "Discard" cancels the preview and clears the session.

### 7.3 Viewport: overlay, not split (divergence from board 07)

Board 07 shows side-by-side viewports. The renderer draws one camera into one viewport and streams one node set under one budget; a second view doubles that work and changes the streamer. v1 uses one viewport with the Show control and per-mode cameras, which covers the board's purpose (picking the same feature on clouds that do not yet overlap). The split view is logged as a divergence with decision "defer"; it comes back if the owner finds Show switching too slow on real data.

### 7.4 Inspector: Transform and Registration

- Transform section gains a Scale field: mono, 7 decimals, with the ppm difference from 1 beside it ("1.0127000 · +12,700 ppm"). Typed values are allowed and are one undo step, like Move and Rotate. "Reset transform" resets scale to 1. The gizmo has no scale handle.
- A Registration section (read-only) on a cloud with a record: "Aligned to TLS_01 · 12 Dec 2026 · score 6.1 mm · scale 1.0127 ± 0.0004", a link "Export report…", and state lines: "Not current: the transform changed since" when the cloud's transform differs from the record's result; "TLS_02 moved after this alignment" when the target's transform differs from the one recorded. No automatic propagation along chains in v1.

### 7.5 Design system work in this round

- Rewrite section 15 of `design-system.md` with the rules of section 7 of this file (step bar, panel, pair markers, Show control, tints, residual ramp, Review layout), and fill the `reg` row of the icon map and the Register row of the tool table (section 9). Every difference from board 07 is a divergence row: overlay instead of split view, five steps instead of four ("Choose clouds, Pick point pairs, Refine (ICP), Apply"), panel title and buttons ("Apply to <cloud>" instead of "Align (3 pairs)"), the Register panel taking the Inspector's place.
- Board 07 is updated to match after the owner decides the rows.

## 8. Algorithms

### 8.1 Frames and terms

- World point of a cloud-local point `l`: `w = offset + pivot + s · R (l − pivot) + t` (9.1).
- The fine alignment estimates an update `ΔT` (rotation, translation, scale) applied on the left of the moving cloud's current world transform; the result is converted back into `(t, R, s)` about the cloud's existing pivot.
- `h`: a sampling spacing, in world units. `d`: a correspondence threshold.
- All registration math is f64. Coordinates are centred on the region's centroid (or the pair centroid) before solving, for conditioning.

### 8.2 Point-pair solve

- Input: pairs `(m_j, r_j)` in world coordinates (moving at its current transform, target), each with precision `p_j = sqrt(σ_m² + σ_r²)` from the two picks.
- Rigid: Horn's closed form (quaternion, symmetric 4x4 eigen problem). Similarity: Umeyama scale on top of it. Keep vertical axis: rotation about world Z only (2D Procrustes on XY; scale, if estimated, from the full 3D centred coordinates; translation in 3D).
- Always also computed for display: the full similarity solve, from which the panel shows the implied tilt (angle between rotated and world Z) and implied scale even when those options are off.
- Refusals, with reasons in the status line: fewer than 3 complete pairs; pairs nearly collinear (smallest to largest singular value of the centred target points below 0.05: "Pairs lie almost on one line. Add a pair off that line."); with keep-vertical and 3 pairs, all pairs on nearly one vertical line.
- Per-pair error `e_j = |T(m_j) − r_j|`; pair RMSE over all pairs.

### 8.3 Region test

For each sampled point (8.4): map to the target's cloud-local frame through the current transforms of both clouds, then keep it if it passes each active region part: the pending selection's ops folded in order (Add, Subtract, Invert) with the same point tests as `cirrus-core/src/edits/select.rs` (lasso through the stored `local_to_clip`, plane distance), and the target's clip box if checked. The moving cloud's region membership is re-evaluated at the start of each level with the current estimate. Every sampled point must also be eligible as for any tool: visible effective class (so hidden vegetation and deleted layers never take part) and kept by its own cloud's clip box (`select::eligible`).

### 8.4 Sampling to a common spacing

1. For each cloud, find the finest octree level whose nodes intersecting the region's bounding box hold at most `Sample` points in total (counted from the hierarchy, no reads). Its world spacing is `metadata.spacing / 2^level · s_cloud`.
2. `h_final` = the larger of the two clouds' spacings, so the denser cloud is thinned to the sparser one's density.
3. Levels `k = 0 .. L−1` use `h_k = h_final · 2^(L−1−k)`.
4. Per level and cloud: read the nodes of every octree level whose spacing is at least `h_k / 2` (coarse nodes are small), keep eligible region points, then voxel-subsample on a grid of cell `h_k` aligned to the world origin: one point per cell, the one nearest the cell centre, ties to the lower `(node name, record index)`. Deterministic by construction.
5. Reads go through the existing node reader; the job never reads a level finer than needed for `h_final`.

### 8.5 Normals

On each level's samples, for both clouds: PCA of the neighbours within `2.5 · h_k` (hash grid), at least 6 neighbours, else the point has no normal and is not used. Normal orientation is ignored (only `|n·n'|` and squared residuals are used). A point is planar enough when the smallest eigenvalue is at most 5 % of the eigenvalue sum; non-planar target points are not used as plane targets (they still count for overlap).

### 8.6 Fine alignment loop

Per level `k`, starting from the pair result (or the previous level):

1. Threshold: level 0 starts at `d = clamp(3 · pair RMSE, 4 · h_0, Max start distance)`; each later level starts at the previous level's last threshold, but not below `2 · h_k`.
2. Correspondences: for each moving sample `p` (transformed), the nearest target sample `q` within `d`. Accept when the target point has a planar normal and `|n_p · n_q| ≥ cos 30°`.
3. Residual `r = n_q · (T p − q)`. Weight: Tukey biweight with cutoff `d`: `w = (1 − (r/d)²)²` for `|r| < d`, else the pair is dropped (trimming).
4. Anchors: each picked pair adds three point-to-point rows. The pairs' total weight is `α` times the total surface weight (Anchor weight, default 20 %), split between pairs in proportion to `1 / p_j²`. `α = 0` disables anchors.
5. Solve: one Gauss-Newton step of the linearised small-motion problem (6 parameters; 4 with keep vertical; plus `log s` when scale is estimated, 8.7), normal equations by Cholesky.
6. Update `T`, then shrink the threshold: `d ← max(2 · h_k, min(d, 3 · 1.4826 · MAD(r)))` over accepted residuals.
7. Stop the level when the update is below 0.001° rotation, `0.01 · h_k` translation and 1e-6 relative scale (converged), at `Iterations / level` (limit), when fewer than max(100, 1 % of the moving samples) correspondences remain ("too little overlap", which ends the run and goes to Review with the last good estimate), or on cancel.

Each iteration logs: level, iteration, threshold, correspondences, RMSE of accepted residuals, overlap (accepted correspondences over moving samples), rotation and translation step, scale. The log is stored in the record (9.3) and drives the charts.

### 8.7 Scale

- Off by default (owner). When on, scale is fixed at the pair result for levels `0 .. L−2` and estimated only at the finest level, from the trimmed inlier set (coarse correspondences bias scale).
- Bounded: `|s / s_pairs − 1| ≤ b`, default `b = 2 %`, editable from 0.1 % to 10 %. A step that would cross the bound is clamped and the result carries the warning "Scale hit its ±2 % bound. The estimate is not trustworthy; check the pairs or widen the bound." The scale is then shown with that warning, never as a plain number.
- When scale is estimated, the finest level is also run with scale fixed at `s_pairs`, and both scores are reported ("with scale 6.1 mm, without 7.4 mm"), so the user sees whether scale earned its keep. A change smaller than 2σ is labelled "not significant".

### 8.8 Scores and the never-worse guard (owner)

- Evaluation set `E`: the moving samples of the finest level in the region, fixed before refinement starts. Evaluation cutoff `d_eval`: the level-0 starting threshold, fixed with it.
- **Score** `S(T) = sqrt(mean over E of min(r², d_eval²))`, with `r` the point-to-plane residual to the nearest planar target sample within `d_eval`, and a point with no such neighbour counting as `d_eval`. One number that falls when the fit tightens and when overlap grows.
- **RMSE** and **overlap** are also reported for both transforms, on `E` at the final threshold of the refined run, so both columns share one threshold.
- **Guard**: the refined result is offered only if `S(refined) ≤ S(pairs)` and `pair RMSE(refined) ≤ max(pair RMSE(pairs), 2 · RMS(p_j))` (refining may move the pairs only within their pick precision). Otherwise Review says so with both numbers and offers the pair result (7.2.5). The guard's outcome and both inputs go into the record.

### 8.9 Uncertainty and degeneracy

- **Spatial block bootstrap.** At the last iteration, accumulate the normal equations per block: cells of a world grid over the region with cell size the region's bounding-box diagonal / 8 (non-empty cells only). Draw `B = 200` resamples of the blocks with replacement (seeded PRNG, fixed seed stored in the record), add the anchors unchanged, solve each, and report the standard deviation of each parameter (three angles, three translations, scale). Resampling sums small matrices, so it costs milliseconds. Shown as "± σ (1σ, spatial block bootstrap, 200 draws)".
- **Degeneracy.** Eigen-decompose the 6x6 rotation-translation block of the final normal matrix, rotations scaled by the region radius so units match. If the condition number exceeds 1e3, warn and name the weakest direction in world terms ("along X", "rotation about Z"): "Weakly constrained along X (long flat wall). Add a region with another wall or a pair along X."

### 8.10 Residual colour map

- While "Colour by residual" is on, every loaded node of the moving cloud gets a per-point scalar: the signed point-to-plane distance to the nearest planar target sample of the finest level within `d_eval`, or "no correspondence". It is computed on the read workers when a node decodes, following the class overlay pattern (`ViewerEngine::set_class_overlay`), and reloaded nodes recompute it.
- Renderer: one optional scalar per point and a "Scalar" colour mode with a diverging ramp clamped at `±d_final`, "no correspondence" in a neutral grey. This is the first use of the scalar-field display the roadmap plans for C2C and deviation; keep it to one scalar and one ramp.
- The ramp is a data colour: colour-blind-safe diverging, light in the middle, added to the design system's data colour table. A legend sits in the viewport's bottom left above the scale bar: ramp, "−18 mm … +18 mm", "grey: no match".

### 8.11 Determinism

- No randomness except the bootstrap PRNG with its stored seed.
- Parallel work (rayon) reduces over fixed chunks in a fixed order, so results are bit-identical across runs and thread counts on one machine.
- The record stores the software version, every parameter, both clouds' source identities and transforms at solve time, and the seed, so a later run reproduces it (10.2).

### 8.12 Defaults

| Parameter | Default | Range | Status |
|---|---|---|---|
| Sample per cloud (finest level) | 200 k | 20 k – 2 M | builder may tune |
| Levels `L` | 3 | 1 – 5 | builder may tune |
| Iterations per level | 30 | 1 – 200 | board 07 value |
| Max start distance | 0.20 m | > 0 | builder may tune |
| Normal radius | 2.5 h | – | builder may tune |
| Normal compatibility | 30° | 5° – 90° | builder may tune |
| Planarity | λ_min ≤ 5 % of sum | – | builder may tune |
| Threshold floor | 2 h_k | – | decided |
| Threshold shrink | 3 · 1.4826 · MAD | – | decided |
| Anchor weight `α` | 20 % | 0 – 100 % | builder may tune |
| Scale bound `b` | ±2 % | 0.1 – 10 % | decided default |
| Convergence | 0.001°, 0.01 h_k, 1e-6 | – | builder may tune |
| Bootstrap | 200 draws, 8 cells per diagonal | – | builder may tune |
| Degeneracy warning | condition number > 1e3 | – | builder may tune |
| Keep vertical axis | on | – | board 07 value |
| Estimate scale | off | – | owner |

## 9. Data model

### 9.1 Transform gains a uniform scale (owner)

`cirrus_render::Transform` gets `scale: f64` (finite, positive; default 1): `local_to_world = offset + pivot + scale · R (local − pivot) + translation`, `world_to_local` divides by `scale`. Every consumer changes in the same plan:

| Consumer | Change |
|---|---|
| `points.wgsl` uniforms (`gpu.rs`) | Scale the three rotation rows by `scale`; `base_relative` unchanged |
| Adaptive splat size (`engine.rs` spacing) | Node spacing times `scale` |
| Elevation range (`gpu.rs`) | Include scale |
| LOD error and frustum (`selection.rs`) | Already via `local_to_world`; test it |
| Lasso `local_to_clip` (`scene.rs`) | Matrix includes scale |
| `move_pivot` (`scene.rs`) | `t' = t + (I − s·R)(p − p')` |
| `valid_transform` (`scene.rs`), scene validation | Reject non-finite or non-positive scale |
| Picking, measurements, plane picks | Already via `local_to_world` / `world_to_local`; measurements are therefore in world units after scale. Add tests |
| Clip box | Stays in cloud-local source units, as the Inspector already says |
| Inspector | Scale field (7.4) |
| Undo | `EditCommand::Transform` carries the whole transform; no change |
| Export matrix (`export.rs` `local_to_world`) | Includes scale |
| Core LAS writer (`cirrus-core/src/export.rs`) | Per-axis LAS scale = min over clouds of octree step times that cloud's matrix column length, so a cloud shrunk by `s < 1` keeps its resolution. No API change: scale is read from the matrix |
| Processing report Transform line | Adds "scale 1.0127000 (+12,700 ppm)", always printed |
| Processing report Sources | One line per source with a current registration record: "Registered to TLS_01, score 6.1 mm, see registration report #4" |

### 9.2 Scene file version 4

- `SCENE_VERSION` becomes 4. `TransformDto` gains `scale`, with a serde default of 1, so versions 1 to 3 open unchanged (scale 1, no reference set, no records). Files are written as version 4. Older builds refuse version 4 as they refuse any unknown version today.
- New fields: `reference: Option<u64>` (cloud id) and `registrations: Vec<RegistrationRecord>`, both `#[serde(default)]`.
- A record whose moving cloud is removed from the scene is dropped. A record whose target is removed stays, marked "target removed".

### 9.3 Registration record

Stored in the scene JSON (small: no point data). Enough to regenerate the report and every chart without the clouds:

- `id`, `created` (UTC), `software` (Cirrus version), `seed`.
- `moving`, `target`: cloud id, name, source identity, transform at solve.
- `pairs`: both picks as point references (node, record, local position), pick precisions, error after the pair solve and after refinement.
- `region`: the pending selection's ops (as `SelectOp`, target-local) and the clip box if used.
- `parameters`: every value of 8.12 and the options.
- `sampling`: per level and cloud, octree levels read, `h_k`, points read, points kept.
- `log`: the per-iteration rows of 8.6.
- `results`: pair transform, refined transform, applied transform (`which`), scores, RMSE and overlap for both, pair RMSE for both, scale and σ, the fixed-scale comparison, bootstrap σ for all parameters, condition number and weak direction, guard outcome, stop reason per level, phase timings.
- `histogram`: signed residual bins on `E` for both transforms (fixed 61 bins over `±d_eval`, plus under/overflow counts), and percentiles (median, 95th of `|r|`).
- `warnings`: the texts shown in Review.

"Not current" (7.4) is derived: the moving cloud's transform no longer equals the record's applied transform. Undoing an Apply therefore needs no record bookkeeping.

## 10. Operation reports (owner)

### 10.1 Mechanism

New module `crates/cirrus-app/src/report.rs`:

- `Chart`: one data type for every chart: title, x and y labels with units, series (line or step, points), optional vertical markers (level boundaries, cutoffs), optional band (± σ), or histogram bins. The app draws it with `egui_plot`; the report writes it as SVG with the same data and the same axis ranges, so screen and file agree.
- `Table`: title, column names with units, rows of numbers or text. Written as a Markdown table in the report when it has at most 30 rows (else a pointer to its CSV), and always as CSV.
- `OperationReport`: title, a metadata block (software version, date, no user name, inputs with source identities, parameters, seed), then ordered sections of text, tables and charts. `write(folder)` creates `<folder>/report.md`, one `chart-<n>-<slug>.svg` per chart, one `<slug>.csv` per table, and refuses to overwrite a non-empty folder without confirmation.
- SVG: plain text, fixed 640 x 360 viewBox, Inter or system sans-serif, axis ticks at 1-2-5 steps, colours from the data colour table; no scripts, no external references.
- CSV: comma separated, `.` decimals, header row with units in the column names (`rmse_m`), UTF-8, numbers at full f64 precision.
- Scope: registration uses it in this round. The LAS processing report and the filters migrate later.

### 10.2 Registration report structure

`report.md`:

1. Title "Registration — <moving> to <target>", date, Cirrus version.
2. Result: applied transform (`which`), the transform as translation, rotation (degrees XYZ and as a 3x3 matrix) and scale, and the 4x4 world matrix, the guard outcome in one sentence.
3. Inputs: both clouds with source files (path, size, modification time), octree path, point counts, transforms before.
4. Method: the steps run, with the parameters table and a one-paragraph description of each step written from section 8, with citations (Horn 1987, Umeyama 1991, Chen and Medioni 1991 for point-to-plane (verify), Chetverikov et al. 2002 for trimming, the Tukey biweight). Citations live in code like `filter_info`.
5. Quality: the Review table (7.2.5) with every definition spelled out, warnings, the four charts.
6. Reproducibility: seed, determinism statement (8.11), software version, "Re-running with these inputs and parameters gives the same transform."

### 10.3 Charts

| # | Chart | Content |
|---|---|---|
| 1 | Convergence | RMSE (mm) per iteration, threshold dashed, level boundaries as markers |
| 2 | Overlap | Overlap % and correspondence count per iteration |
| 3 | Residuals | Signed residual histogram on `E`, pairs result and refined result overlaid, `±d_final` marked |
| 4 | Pairs | Per-pair error after pairs and after refine, pick precision as a marker per pair |
| 5 | Scale | Scale per iteration at the finest level with the final ± 2σ band and the bound; only when scale is estimated |

### 10.4 CSV tables

| File | Columns |
|---|---|
| `iterations.csv` | `level, iteration, h_m, threshold_m, correspondences, moving_samples, rmse_m, overlap_fraction, rotation_step_deg, translation_step_m, scale` |
| `pairs.csv` | `pair, target_x_m, target_y_m, target_z_m, moving_x_m, moving_y_m, moving_z_m, precision_m, error_pairs_m, error_refined_m` |
| `histogram.csv` | `bin_low_m, bin_high_m, count_pairs, count_refined` |
| `summary.csv` | `metric, unit, pairs, refined, sigma, definition` |
| `sampling.csv` | `level, cloud, octree_levels, h_m, points_read, points_kept` |

## 11. Performance

### 11.1 Targets (acceptance laptop, RTX 4050, 2B+ point project)

| Measure | Target |
|---|---|
| Pair solve and preview after a pick | under 50 ms |
| Sampling and normals, one pair, default parameters | under 3 s warm cache, under 15 s cold |
| Fine alignment, one pair, default parameters, after sampling | under 5 s (roadmap 4.3) |
| First progress row and first convergence point | under 1 s after Run |
| Cancel | job row closes within 500 ms |
| Orbit while the job runs | p95 frame interval at most 33.3 ms, none above 250 ms (round 02 bar) |
| Residual map | first coloured nodes within 1 s of the toggle; frame time unchanged within noise once loaded |
| Peak memory of the job | under 1 GB beyond the idle tier budget |
| Accuracy on synthetic pairs | under 1 mm and 0.01° (roadmap 4.3); scale within 2σ of truth |

The job's thread pool leaves the render and egui threads free, as the filter jobs do; if orbit p95 misses, the builder lowers the job's thread count before anything else.

### 11.2 How to measure

- Use the roadmap's `--job <recipe.json>` harness (roadmap 4.4): the recipe names the scene, the moving and target clouds, saved pairs and region, and the parameters. The app orbits for 60 s, starts the job 5 s in, and the JSON report gains the job's phase timings (sampling, normals, each level, bootstrap) and the frame samples split before and during the job. A second recipe cancels at 50 %.
- Phase timings come from the same numbers the record stores, so every registration report is also a benchmark record.
- A criterion bench in `cirrus-core/benches/` runs one fine-alignment level on a fixed synthetic pair of 200 k points per cloud.
- The acceptance pair on the 2B+ project is the owner's hardest real case: the drone cloud to a TLS station.

## 12. Testing

- **Synthetic scene generator** (in the core's test support, shared with the roadmap): a building with walls, gables, roof, floor and a few interior walls; a "TLS" view (façades and interior, dense near a station, noise σ 2 mm), a "drone" view (roof, terrain, upper façades, uniform, noise σ 1 to 3 cm, density 10 to 50 times lower), tree blobs as outliers, and a known similarity transform.
- **Pair solve:** recovers a known rigid and a known similarity exactly from noiseless pairs (1e-9); keep vertical recovers yaw only; collinear pairs are refused; the implied tilt and scale are correct.
- **Fine alignment:** from picks perturbed by 5 cm and 1°, recovers the transform within 1 mm and 0.01° on TLS-TLS with 30 % overlap; with the drone view and scale on, recovers scale within 2σ and σ is within a factor 2 of the spread over 20 seeded noise draws (calibration check).
- **Never worse (property test):** over 200 seeded cases (random transforms, pick noise, overlaps from 10 % to 80 %, density ratios to 50x), `S(offered) ≤ S(pairs)` always, and refinement improves `S` in at least 95 % of well-conditioned cases.
- **Guard:** a crafted case where refinement drifts along a corridor is rejected, and Review shows the pair result.
- **Degeneracy:** a single long wall triggers the warning naming the right axis.
- **Scale bound:** a true scale outside the bound clamps and warns.
- **Region:** hidden classes, deleted layers and points outside the region never become samples; filter ops in the region are refused.
- **Determinism:** two runs and runs with 1 and 8 threads give bit-identical records.
- **Transform scale:** `local_to_world` / `world_to_local` round trip with scale; `move_pivot` keeps points fixed with scale; measurement between two picks equals the world distance after scale; GPU pick of a scaled cloud (ignored GPU test); LOD and frustum on a scaled cloud.
- **Scene file:** version 3 files open with scale 1 and no records; version 4 round trip; non-positive scale rejected with the field named.
- **Export:** LAS of a cloud with scale 0.98 and 1.02 round-trips points to within the LAS step; the header scale follows 9.1; the report's Transform line prints scale.
- **Report:** a fixed chart writes the expected SVG text (snapshot); CSV headers match 10.4; a record from a saved scene regenerates an identical report.
- **UI:** snapshot tests of each step and of Review with a rejected refine (round 04 harness).
- **Real data (ignored fixture test and owner check):** the owner's TLS, SLAM and drone project registers end to end; the owner compares the result with CloudCompare on the same picks.

## 13. Risks

- **Scale with partial overlap is unsolved in general** (survey A2). Mitigated by off by default, finest level only, a bound, bootstrap σ and the fixed-scale comparison; the real-data check decides if the bound default holds.
- **Drone doming and SLAM drift** leave structured residuals no similarity removes. The residual map shows them; the report states that one global transform was fitted. Non-rigid correction is later.
- **Facade-only overlap is degenerate** (a single plane leaves two translations free). The degeneracy warning and anchors cover it; the user must add a region or pairs on another direction.
- **Bootstrap σ underestimates** when blocks are correlated at a larger scale than the cell. The calibration test bounds this on synthetic data; the report names the method.
- **Pick precision** depends on the loaded level; a pick at a coarse zoom carries a large precision value, which the guard and anchor weights use, so the cost is a looser guard, not a wrong one.
- **Chained alignment goes stale** when a target is re-registered. v1 shows it (7.4) and does not propagate.
- **Residual map cost** on GPU memory (one scalar per resident point). Only allocated while the map is on.
- **Own linear algebra** may hide numeric bugs. Tests against closed forms and synthetic truth; swap to `nalgebra` with the owner's agreement if a test fails for precision.

## 14. Decisions made by the author (owner to review)

1. Single viewport with a Show control and per-mode cameras instead of the board's split view (7.3), logged as a deferred divergence.
2. Five steps (Region optional) instead of the board's four; the Register panel replaces the Inspector while the tool is active.
3. Region = the target's pending selection (lasso and plane shapes) and optionally its clip box, evaluated geometrically on samples; no new region tool.
4. No `nalgebra` or `kiddo`: own small Jacobi/Cholesky and the filters' hash grid. The roadmap's dependency column for round 05 should say so.
5. Keep vertical axis (4-DoF) on by default, as board 07 shows; pairs report their implied tilt so the user knows when to turn it off.
6. Scale estimated only at the finest level, bound ±2 % around the pair scale, plus a fixed-scale comparison run.
7. The single score `S` (truncated RMS) and the pair-precision rule as the never-worse guard; a rejected refine cannot be applied in v1.
8. Spatial block bootstrap for σ (200 draws, fixed seed).
9. Residual map as a general one-scalar "Scalar" colour mode, so C2C reuses it.
10. Glyph `INTERSECT` for `reg`.
11. Other clouds hidden while the tool is active; registration sessions are not saved in the scene; one reference per scene stored in the file.
12. No per-point residual CSV in v1 (the report stays regenerable from the scene alone).
13. Top-down visual pre-alignment and the roadmap's automatic coarse alignment and network rows are not in this round; the roadmap's section 2.2 status column should move them to "later".

### Builder-check answers (controller, owner to review)

A builder read this design and asked six questions. The owner asked the work to continue without pausing, so the controller settled them; each overrides any conflicting line above.

1. Start distance. The user's Max start distance is the upper bound and always wins: level-0 threshold `d_0 = min(MaxStart, max(3·pairRMSE, 4·h_0))`; each level's floor is `min(2·h_k, d_k)`, so no clamp has min above max. `d_eval` uses the same rule.
2. Scale outcome. With Estimate scale on, the Refined result is the scaled run only when the scale differs from the pair scale by more than 2σ and the scaled run fits the shared points no more than 1 % worse than the fixed-scale run, keeping 90 % of its overlap; otherwise the Refined result is the fixed-scale run and the panel and report say "Scale not significant: kept the pair scale {s}" with both scores. Never silent.
3. Scope. The roadmap's filter-performance fixes are not part of this round. The synthetic scene generator is built as a test helper in this round. Performance targets in 11.1 are measured by an ignored benchmark test over a synthetic cloud and by a timed run on the acceptance project recorded in PROGRESS; the `--job` harness option is later.
4. Pick precision. A pick's σ is half the drawn point spacing of the hit node (`σ_j = spacing/2`); anchor weights, the "Check this pair" flag and the guard slack use that σ.
5. Neighbour search. Stay on the own hash grid (built per level with the level's threshold as cell size). If the 5 s target is missed, record the measurement in PROGRESS and leave `kiddo` as a later decision; do not add it in this round.
6. Residual map. Computed only for the result being shown when a run ends and on each Pairs/Refined flip (one recompute per flip); never during the live preview.

### Left to the builder

Exact tint colours and residual ramp stops (within 7.2.2 and 8.10); the `egui_plot` version; field widths and the chart window size; whether the per-node residual is f32 or quantised; the PRNG (any small seeded generator, recorded by name); every default marked "builder may tune" in 8.12, changed only with a test or a measurement that justifies it and a note in the plan.
