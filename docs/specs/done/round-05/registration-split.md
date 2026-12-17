# Round 05 addendum: register split and transform history

Status: implemented by plan 06 (updated 2026-12-13). Supersedes the parts of [registration-design.md](registration-design.md) named in section 1; everything else there still holds. Plan: [06-register-split.md](../../../plans/done/round-05/06-register-split.md).

The owner asked for the CloudCompare flow: point picking as its own tool, with the pairs in a floating corner dialog, then ICP as a separate tool from wherever the cloud is now, and full control of each cloud's transformation matrix as a history that can be reverted. Owner decisions are marked "owner"; the rest are the author's calls, listed in section 9.

## 1. What changes

| Original | Superseded by |
|---|---|
| 7.1 one Register tool, key `R` | Two tools (section 2): Align by pairs (`R`) and Fine align (ICP) (`Shift R`) (owner) |
| 7.2 five steps `Clouds · Pairs · Region · Refine · Review` | Align by pairs has no steps (a floating dialog). Fine align has four: `Clouds · Region (optional) · Refine · Review` |
| 7.2.2 pairs in the side panel | Pairs in a floating dialog at the viewport's top left, with enable, re-pick, delete and clear (owner) |
| 7.2.4 "Skip refine" | Removed. Fine align has nothing to apply without a refine |
| 7.2.5 columns "Pairs" and "Refined"; Apply of the pair result | Columns "Before" and "Refined"; Apply only when the refined result is offered |
| 8.6 step 1, level-0 threshold from the pair RMSE | Unchanged with anchors. With no anchors, `d_0 = d_eval = Max start distance` |
| 8.8 guard copy "Keeping the pair result." | "Keeping the current alignment." |
| 8.6 step 4 anchors are the session's picks | Anchors are the picks of the moving cloud's registration record, held only when the checkbox is on (owner: optional, on by default) |
| 9.2 scene file fields | Adds `transform_steps` (section 5), version stays 4 |
| 7.4 Inspector Transform | Adds a History section and a matrix dialog (section 4) |

Unchanged: the engine (sampling, normals, loop, scale, bootstrap, guard rule), the region, charts, residual map, reports and records, the Show control, tints and per-mode cameras.

## 2. Two tools

| | Align by pairs | Fine align (ICP) |
|---|---|---|
| Key, glyph | `R`, `CROSSHAIR` | `Shift R`, `INTERSECT` |
| Right panel | Inspector (so History updates live) | Register panel (replaces the Inspector, as today) |
| Options bar | icon, name, hint | icon, name, step bar, hint |
| Moves the cloud by | the pair solve | refine from the cloud's current transform |
| History step | `Pairs`, RMS = pair RMSE | `ICP`, RMS = refined point-to-plane RMSE |

Each tool keeps its own session in memory; switching tools does not lose the other's picks or refinement. Both draw only the pair of clouds, with the Show control, tints and `Tab`. Both refuse with fewer than two clouds ("Align by pairs needs two clouds", "Fine align needs two clouds"). Apply in either tool stores a registration record as today (one per moving cloud, the latest wins).

### 2.1 Align by pairs: the floating dialog

Anchored at the viewport's top left (`VIEWPORT_INSET`), dialog frame, not movable (the view cube owns the top right, the Show control the top centre).

```
POINT PAIRS                                              3 needed, 4+ better
Reference [ TLS_01 (reference) v ]  Align [ Drone v ]  To [ TLS_01 v ]
     #  Reference x y z                 Moving x y z                    Residual
[x]  1  455123.120 5123456.780 12.450   455120.101 5123450.703 10.402   4.1 mm   (+) (x)
[ ]  2  455130.511 5123461.002 14.900   455127.488 5123455.010 12.850   off      (+) (x)
[x]  3  455140.000 5123470.000 15.000   pick…                                     (+) (x)
[x] Keep vertical axis (no tilt) · tilt 0.04°   [ ] Estimate scale · 1.0132 (+13,200 ppm)
Pair RMSE 3.9 mm · pick precision ±4 mm
[ Clear all ]  [ Preview ]                               [ Discard ]  [ Apply to Drone ]
```

- Coordinates are world (scene) coordinates at the clouds' current transforms, mono, 3 decimals. Residual is the pair's error in the current solve, `ERROR` with the hover "Check this pair" when flagged, "off" for a disabled pair, blank for an unfinished one.
- The checkbox enables or disables a pair. Disabled pairs leave the solve, the record and the anchors, and their markers draw in `MUTED`.
- `(+)` (re-pick, `CROSSHAIR_SIMPLE`) selects the row; the next pick on either cloud replaces that pair's point on that cloud (the existing selected-row rule). The hint then reads "Click the new point for pair {n} on either cloud". Clicking the number also selects.
- `(x)` (remove, `TRASH`) removes the pair; `Del` removes the selected pair; "Clear all" removes every pair.
- Preview, Keep vertical axis and Estimate scale (owner: optional scale) behave as in 7.2.2. Apply moves the moving cloud as one undo step and says "Applied to {moving}. Ctrl Z undoes it · Shift R refines it." Discard and Apply start a fresh session.

### 2.2 Fine align (ICP)

- Steps `Clouds · Region (optional) · Refine · Review`, numbered 1 to 4, same states and rules as 7.2. Clouds: the same three combos and notes; the button reads "Next".
- The run starts from the moving cloud's current transform (owner): `Setup.start` is the identity similarity and the moving cloud enters the engine at its current `local_to_world`.
- Anchors (owner): checkbox "Hold {n} point pairs as anchors" in the Refine step, on by default. Available when the moving cloud's registration record has the session's target as target and has picks; then its picks (cloud-local, with their stored sigmas) are mapped to world at both clouds' current transforms and their current errors form `start.errors` and `start.rmse`. Otherwise the checkbox is disabled with the hover "No point-pair alignment of {moving} to {target}". An ICP record stores the anchors it held as its picks, so a second ICP can hold them again.
- A refinement goes out of date when the region, options, visible points, anchors or either cloud's transform change since it ran. Stale copy: "Refine is out of date: the clouds, region, options or visible points changed since it ran."
- Review: column heads "Before" and "Refined"; radio "Before" / "Refined result"; the "Pair RMSE" row only with anchors; Apply is enabled only while the refined result is current and offered (hover otherwise: "Apply needs a current refined result"). Charts, residual map, Export report… and Discard as built.
- Report: the Method opens with "Start. The fine alignment started from {moving}'s transform at the time, holding {n} picked pairs from its point-pair alignment as weighted anchors." (or "… with no anchors."), in place of the point-pair paragraph, for records whose start is the identity. The Pairs chart is left out without anchors. The residual series "Pair result" is renamed "Before".

## 3. Transform history (owner)

Every committed change of a cloud's transform that changes its cloud matrix (section 4) adds one step:

| Source | Label | RMS |
|---|---|---|
| Inspector Transform edits (Move, Rotate, Scale typed or dragged) | Transform | — |
| Reset transform | Reset | — |
| Align by pairs Apply | Pairs | pair RMSE |
| Fine align Apply | ICP | refined RMSE |
| Matrix dialog Apply (typed or pasted) | Matrix | — |
| Apply inverse of step n | Inverse of n | — |

- A cloud's first step is preceded by a `Start` step holding the transform it had before, so the original placement can be reverted to.
- Pivot-only edits and commits that change nothing add no step. Previews (Inspector drags in progress, the pairs Preview, a running refine) add nothing until committed.
- Revert to step n (owner): sets the cloud to step n and drops the later steps.
- Apply inverse of step n: applies the inverse of that step's change (`Δ_n = M_n · M_{n−1}⁻¹`, `M_0` taken as the identity before the first step) on top of the current matrix, as a new step. Unlike Revert it keeps the later steps.
- Undo rule (simplest consistent one): history follows the transform. Ctrl Z of a transform change removes the steps it added and restores the steps it dropped; Ctrl Y does both again. A revert is one undo step. So the last step always equals the cloud's transform.
- Records and reports: unchanged. A record is still the latest alignment of a moving cloud and "Not current" is still derived from transform equality, so reverting past an alignment marks it not current. Steps are not linked to records (records are replaced, a link would dangle).

### 3.1 Inspector: History section

After Transform, collapsed by default. One mono row per step, oldest first: "3  ICP · 13 Dec 2026 14:02 · RMS 4.1 mm"; the last (current) row in `INK`, earlier rows in `INK_2`; "No transform changes yet" when empty. A click selects a row and shows below it its cloud matrix as a 4-column mono grid (rotation-scale columns 6 decimals, translation 3) and the buttons Copy, "Revert to here" (disabled on the current step: "This is the current step") and "Apply inverse". Footer: "Matrix…" and "Export CSV…".

### 3.2 Matrix dialog

A non-modal dialog (charts window style) titled "Cloud matrix", subtitle "{name}: source coordinates to scene coordinates". A 4 × 4 grid of text cells prefilled with the current matrix, the hint "Type values or paste a 4×4 matrix into any cell.", a checkbox "Apply on top of the current matrix" (hover: "As CloudCompare's Apply transformation: the new matrix is this one times the current one."), buttons Invert and Copy on the left, Cancel and Apply on the right, refusals in `WARNING` under the grid. Paste lands in one cell; when that cell parses as a whole matrix its 16 numbers fill the grid (no clipboard-read dependency). Apply adds a `Matrix` step. Esc closes.

## 4. Matrices

- The cloud matrix `M` maps a cloud's source coordinates (the file's own coordinates) to scene coordinates: `M = local_to_world_matrix(offset) · translate(−offset)`. An untouched cloud has `M = I`. It does not depend on the pivot.
- Text format (CloudCompare compatible): four lines, row-major, four numbers with 12 decimals separated by single spaces, each line ending in a newline. Copy writes it; CloudCompare's "Apply transformation" and matrix files read it.
- Parsing takes any 16 numbers separated by whitespace, commas or semicolons, row-major. Refusals: "A matrix is 16 numbers, four per row.", "Not a number: {token}", "The last row must be 0 0 0 1." (tolerance 1e-9), "The matrix must be a rotation with one uniform scale (no shear, no mirror)." (`det > 0`, `Rᵀ R` within 1e-6 of `I` after dividing by `cbrt(det)`).
- A matrix becomes a transform keeping the cloud's pivot: `scale = cbrt(det)`, `rotation` from the normalised 3 × 3, `translation = t_M − (offset + pivot) + scale · rotation · (offset + pivot)`.
- CloudCompare caveat: with a global shift active, CloudCompare's matrices act on shifted coordinates, so their translation differs; such a matrix pastes correctly only when the shift is zero. The viewer guide says so.

## 5. File format

- `SceneFileV1.transform_steps: Vec<TransformStep>`, `#[serde(default)]`; the version stays 4. Older v4 files open with an empty history. Builds before this change ignore the field and drop it when they save.
- `TransformStep { cloud: u64, transform: TransformDto, source: StepSource, created: i64 (UTC seconds), rms: Option<f64> (metres, serde default) }`; `StepSource = Initial | Transform | Reset | Pairs | Fine | Matrix | Inverse(u32)` (the step number).
- Saving keeps the steps of open and unresolved clouds, as for records. Validation: "transform_steps[{i}].cloud: no cloud with ID {id}" and the cloud transform checks under "transform_steps[{i}].transform.…".
- Export CSV: header `step,source,created_utc,rms_m,m00,m01,m02,m03,m10,m11,m12,m13,m20,m21,m22,m23,m30,m31,m32,m33`, one row per step, matrix row-major at full precision.

## 6. Engine

One change in `refine_points`: with no pairs, `d_eval` (and so `d_0`) is `params.max_start`. With no pairs `start.rmse = 0` and the old rule gave `4 · h_0`, too tight for a cloud moved by hand. Refusal copy ends "Keeping the current alignment.".

## 7. Design system

Section 15 is rewritten for two tools, the pairs dialog, the four-step bar, History and the matrix dialog; section 5 gains `CROSSHAIR` for Align by pairs; section 13 gains `R` and `Shift R`; section 9's tool table gains both tools. New divergence rows: the pairs list as a floating dialog instead of board 07's panel, two tools instead of one, History and the matrix dialog (not on any board).

## 8. Tests

- Matrix: identity at rest; round trip at survey offsets (1e6) to 1e-8 m; text and parse round trip; CloudCompare text with commas, semicolons and 12-decimal rounding; refusals for 15 numbers, a word, shear, mirror and a projective row.
- History: steps follow edits, undo, redo and revert; the last step equals the cloud's transform after any sequence, also after save and open; pivot-only and no-op commits add nothing; reset, pairs, ICP, matrix and inverse steps carry their source and RMS.
- File: round trip; older scenes open empty; a closed cloud's steps are not saved; validation names the field.
- Tools: `R` and `Shift R` open their tools; each keeps its session; disabled pairs leave the solve, record and anchors; re-pick, delete and clear; Apply from the dialog.
- Fine align: the start is the current transform; anchors come from the record only for the same target; no anchors gives `d_0 = Max start`; a cloud moving after the run makes it stale; Apply only with an offered refined result; ICP step with RMS.
- UI snapshots: the pairs dialog, the Fine align steps, History, the matrix dialog.

## 9. Decisions made by the author (owner to review)

1. `R` opens Align by pairs and `Shift R` Fine align, so the keys follow the flow order. `Tool::Register` stays as the code name of the fine tool.
2. Align by pairs keeps the Inspector visible and puts the pairs in a fixed top-left dialog with the cloud combos at its head; it has no step bar.
3. Fine align drops "Skip refine" and applies only an offered refined result; applying the start would be a no-op.
4. With no anchors the first threshold is Max start distance (the user's bound), since there is no pair RMSE to scale it.
5. Anchors are the picks stored in the moving cloud's record, re-mapped at the current transforms, and only when that record's target is the session's target.
6. Either cloud's transform is part of what makes a refinement current.
7. Every matrix shown, copied or typed is the cloud matrix (source to scene). The dialog sets it, or applies it on top of the current one when ticked (CloudCompare's semantics). "Apply inverse" undoes one step's change, which is the only inverse that means something for the same cloud.
8. A `Start` step precedes a cloud's first step; pivot-only edits add none.
9. History follows undo and redo; records and reports stay as they are and are not linked to steps.
10. The scene file stays version 4 with a defaulted field.
11. Export is CSV only; Copy covers single matrices as text.
12. Paste goes into a grid cell; no "Paste" button, because egui cannot read the clipboard without a new dependency.
13. Short step labels (Start, Transform, Reset, Pairs, ICP, Matrix, Inverse of n) so a row fits 280 px.
