# Workflow A: TLS to TLS

Use this workflow for scanner stations of one survey: levelled, true to scale,
overlapping by a good margin. The example registers station 2 onto station 1.

The figures come from Nebula's interface tests on small synthetic clouds, so
their viewport is empty; the panels are what you will see.

## 1. Open the clouds and choose the reference

1. Open both stations ([Opening clouds](../opening.md)).
2. Make station 1 the reference: right-click it in the Scene panel and choose
   **Use as reference** (by default the first cloud opened is the reference).
3. Select station 2 in the Scene panel. The tools take the selected cloud as
   the moving cloud.

## 2. Align by pairs

Press **R**. The **Pairs** window opens over the viewport.

![Align by pairs with two complete pairs and a third awaiting its match](../images/register_pairs.png)

1. Check the lists at the top: **Reference** station 1, **Align** station 2.
2. The viewport is split in two: the reference alone on the left, the moving
   cloud alone on the right, each with its own camera. Orbit, pan and zoom act
   on the half under the pointer, and **F** frames that half. **Copy view** in
   a half gives the other half the same view direction and zoom. **Show** at
   the top switches between **Split** and **Overlay** (both clouds in one
   view, to check the result); **Tab** toggles. With **Tint** on, the
   reference is grey and the moving cloud violet.
3. Click a clear feature on the left, then the same feature on the right
   (either order). A numbered marker appears on each. While a match is
   awaited, the status line says "Click the match for pair *n*".
4. Repeat for at least three pairs, four or more for a check. Choose features
   far apart and at different heights: building corners, window reveals,
   column bases, scanner targets.

Zoom in before each pick: the precision is shown in the status line.

### Correcting pairs

- Untick a pair's box to leave it out of the solve without deleting it. Its
  markers turn grey.
- Click a pair's number to select it, then click the new point on either
  cloud to replace that pick (or use the re-pick button on its row).
- Select a pair and press **Del**, or click its bin button, to remove it.
- **Clear all** removes every pair.

### Reading the result

With three complete pairs, the footer shows "Pair RMSE *x* mm · pick precision
±*y* mm", and each row shows its residual. A pair marked **Check this pair**
is likely mis-picked: re-pick or untick it.

Keep **Keep vertical axis** ticked for levelled scanners; the implied tilt next
to it should be close to 0°. Leave **Estimate scale** unticked: the implied
scale shown next to it should be within a few hundred ppm of 1 for TLS data.

Click **Preview** to move station 2 to the result without committing it. When
the RMSE is acceptable, click **Apply to station 2**. The status line says
"Applied to station 2. Ctrl Z undoes it · Shift R refines it." Apply closes the command and returns you to the Navigate tool; the view is the single **Overlay** view, and **Tab** splits it again in the next Align by pairs run.

## 3. Fine align (ICP)

Press **Shift R**. The **Fine align** panel opens next to the Inspector with a
four-step bar: **Clouds · Region (optional) · Refine · Review**. Click a step
already reached to go back to it.

### Clouds

![Fine align, step 1: Clouds](../images/register_clouds.png)

The lists carry over from Align by pairs. Click **Next**.

### Region (optional)

![Fine align, step 2: Region, using a plane selection on the target](../images/register_region.png)

To refine on part of the overlap only, select points on the target with a
lasso (left drag on the target; Shift adds, Alt subtracts) or the Plane tool,
and leave **Use the pending selection on *target*** ticked. Tick **Use the clip
box of *target*** to use its clip box as well. **Skip** uses the whole clouds.

Good regions contain surfaces in several directions: two walls and a floor
constrain all six degrees of freedom; one long wall does not. Leave out
vegetation, people and anything that changed between scans.

Click **Next**.

### Refine

![Fine align, step 3: Refine, with Advanced open](../images/register_refine.png)

- **Automatic**: on by default. Nebula picks the start distance and the sample
  in several passes, and **Advanced** is greyed out.
- **Estimate scale**: leave off for TLS.
- **Keep vertical axis**: keep on for levelled scanners.

With **Automatic** off, the **Advanced** section applies:

| Setting | Default | Meaning |
|---|---|---|
| Max start distance (m) | 0.20 | The largest gap ICP will look across at the first level. Raise it if the coarse alignment is far off |
| Levels | 3 | Coarse-to-fine passes |
| Iterations / level | 30 | Iteration limit per pass |
| Sample (points per cloud) | 200,000 | Points used from each cloud |

Click **Run**. The progress line shows the level, iteration, threshold, RMSE
and overlap, and the **Convergence** plot grows as it runs. The moving cloud
follows the running estimate. **Cancel** stops it.

![The Refine step with its convergence plot](../images/register_refine_log.png)

### Review

![Fine align, step 4: Review, with an accepted refinement](../images/register_review.png)

The **Result** table compares **Before** and **Refined**:

- **Score**: a robust point-to-plane RMS, with residuals capped at the cut
  shown;
- **RMSE**: point-to-plane RMS of the matched points;
- **Overlap**: the share of moving points within the threshold of the target;
- **Scale**, with its uncertainty when estimated.

Hover any row for its definition. Switch **Show** between **Before** and
**Refined result** to compare in the viewport, and keep **Colour by residual**
ticked to see where the clouds still disagree (see
[Charts and residual map](charts.md)). **Charts…** opens the charts window.
**Export report…** writes the [registration report](report.md) before or
after applying.

Click **Apply to station 2**. The cloud moves as one undo step, and a new ICP
step with its RMSE appears in the History panel.

## 4. Repeat for the other stations

Register each further station the same way, onto station 1 where they overlap
it, or onto an already registered station otherwise (see
[Workflow C](workflow-slam.md)). Save the scene.
