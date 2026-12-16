# Troubleshooting

## The refinement is rejected ("made the fit worse")

![A rejected refinement](../images/register_review_rejected.png)

The [never-worse guard](concepts.md#the-never-worse-guard) rejected the
result. The Refined column turns grey, Apply stays disabled and the cloud stays
where it was. The message says which check failed:

- **"Refine made the fit worse (score a mm to b mm)."** The surfaces fit
  worse than at the start. Usually the region includes areas that differ
  between the clouds, or the start is too far off.
  - Draw a tighter region on surfaces both clouds see clearly.
  - Improve the start: add or re-pick pairs and apply them again.
  - If the start is good but ICP drifts, lower **Max start distance**.
- **"Refine moved the pairs more than their pick precision."** The surfaces
  pulled the cloud away from your pairs. Either a pair is wrong (check the
  **Pairs** chart for one with a large error, fix it in Align by pairs, apply,
  and run again) or the surfaces do not constrain the fit well (see below).

When the pairs alone are good enough, simply keep the pair result: it is
already applied.

## Too few pairs, or pairs that do not solve

- With fewer than three complete, ticked pairs, Preview and Apply stay
  disabled.
- **"Pairs lie almost on one line. Add a pair off that line."** Add a pair
  away from the line, ideally at a different height.
- **"The pairs give a negative scale. Check the pairs."** Pairs are swapped
  or mis-picked; look for a pair joining two different features.
- A pair flagged **Check this pair** has a much larger error than the others.
  Re-pick it or untick it. With only three pairs no pair can be checked; add a
  fourth.
- High pair RMSE with no flagged pair: zoom in and re-pick; compare with the
  pick precision in the footer.

## Sparse clouds and small overlap

- **"Too little overlap at level k of L: stopped with the last good
  estimate."** Too few points found a match. Check that the coarse alignment
  is close, that the region covers the real overlap, and that the clouds'
  visible classes and clip boxes do not hide it. Raise **Max start distance**
  if the start is far off.
- **"Too little overlap at level k of L: went on to the next level."** A coarse
  level had too few points to match, and a finer one took over. No action is
  needed if the final fit is good; raise **Sample (points per cloud)** to give
  the coarse levels more points.
- For a sparse drone cloud, raise **Sample (points per cloud)** and keep the
  region on large, smooth surfaces (walls, ground). A large Max start distance
  can bias the scale low on sparse clouds; lower it once the start is good.

## Weak geometry

- **"Weakly constrained along X (long flat wall)."** or **"Weakly constrained
  in rotation about Z."** The region has surfaces facing too few directions,
  so the cloud can slide or turn without changing the fit. Add a region with
  another wall, the floor or a corner, or add a pair in the weak direction.

## Scale warnings

- **"Scale hit its ±x % bound."** The scale estimate ran into the bound and is
  not trusted. Check the pairs; if the drone cloud really is that far off,
  widen the bound.
- **"Scale not significant: kept the pair scale."** The surfaces did not
  improve on the pair scale. This is normal for clouds already at true scale.
- **"Scale x fits the shared points worse."** The estimated scale was
  dropped because the parts both clouds see fit worse with it. Check the pairs.
- **"The scale was not changed."** Every pass with the scale free was refused.
  Check the pairs, or untick anchors and run again.
- **"The first pass was refused."** Automatic mode could not use its widest
  pass. Check the scale and position against your pairs before applying.

## Anchors against the surfaces

**"The point pairs held as anchors keep the cloud off the surfaces: RMSE a mm,
b mm without them."** The surfaces alone would fit clearly better than the
anchored result. Check the pairs for a wrong or offset pick, or untick anchors
and run again.

**"The surfaces fit much better tilted: RMSE a mm level, b mm tilted."** Keep
vertical is on, but the surfaces fit clearly better with a tilt. Check that both
clouds are levelled, or untick Keep vertical and run again.

## Out-of-date results

**"Refine is out of date"** appears when the clouds, the region, the options,
the visible classes, a clip box or an edit changed after the run. Run again
before applying.

## Other messages

| Message | Meaning |
|---|---|
| Align by pairs needs two clouds | Open a second cloud |
| No displayed point there. | Click on drawn points; zoom in |
| Pick on A or B. | Click on one of the two clouds in the session |
| *name* is still loading | Wait for the cloud to finish loading, then Run |
| The selection is the registration region | Del is blocked in Fine align so the region is not deleted by accident |
| Registration ended: *name* was closed. | A session cloud was removed from the scene |
| Report not saved: … is not empty. | Choose an empty folder for the report |
