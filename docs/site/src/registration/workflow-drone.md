# Workflow B: drone onto TLS

A photogrammetry cloud from a drone covers roofs and upper façades that the
scanner cannot see, but it is usually sparser and noisier, and its scale can be
off by a fraction of a percent. This workflow registers the drone cloud onto a
registered TLS cloud and corrects its scale.

Before starting, register the TLS stations together
([Workflow A](workflow-tls.md)) and make the TLS reference the scene's
reference.

## 1. Clean the drone cloud

Remove obvious noise first: run the
[statistical or small-cluster filter](../tools/filters.md) on the drone cloud
and delete what it finds. Noise near surfaces pulls ICP off.

## 2. Align by pairs with scale

1. Select the drone cloud and press **R**. Check **Reference**: the TLS
   cloud, **Align**: drone cloud.
2. Pick at least four pairs, better six or more, spread over the whole
   overlap: the scale is only as reliable as the distance between your pairs.
   Pick features that are sharp in the drone cloud too: roof ridges, building
   corners, ground markers. Zoom in; drone picks are less precise than TLS
   picks.
3. Look at the implied scale next to **Estimate scale**, for example
   "1.0132 (+13,200 ppm)". If it is far from 1 and the pairs agree, tick
   **Estimate scale**: the pairs now set the scale as well.
4. Untick **Keep vertical axis** if the drone cloud is not in a levelled
   frame (a tilt is shown next to it).
5. Check the pair RMSE and flagged pairs, then **Apply to *drone cloud***.

## 3. Fine align with a scale bound

1. Press **Shift R**, go through **Clouds**.
2. In **Region**, select the surfaces both clouds see well: façades, the
   ground, the top of walls. Leave out roofs (the scanner does not see them)
   and trees.
3. In **Refine**, keep **Hold point pairs as anchors** on, tick **Estimate
   scale**, and keep the **bound** at ±2 % unless the pair scale was further
   off. Turn **Keep vertical axis** off when the drone cloud is tilted.
4. Click **Run**.

Fine align estimates scale only at its finest level. It keeps the new scale
only when it differs from the pair scale by more than twice its uncertainty
and fits the points both clouds share no worse; otherwise it keeps the pair scale and says
"Scale not significant: kept the pair scale…". A scale that reaches the bound
is never offered; Cirrus warns that the estimate is not trustworthy.

## 4. Review

In **Review**, check:

- **Scale** on the Refined side, with "± σ";
- the **Scale** chart (see [Charts](charts.md)): the line should settle well
  inside the ±2σ band and away from the bound;
- the **Pairs** chart: the refined errors should stay near the pick
  precision;
- the residual colours on façades and the ground.

Apply when satisfied. The scale multiplies into the cloud's own scale, shown in
the Inspector's Transform section in ppm.

Sparse drone clouds tend to bias the estimated scale slightly low when
**Max start distance** is large. If the refined scale looks lower than the
pair scale, lower Max start distance and run again (see
[Troubleshooting](troubleshooting.md)).
