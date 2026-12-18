# Cloud-to-cloud distance

![The Cloud-to-cloud distance dialog](../images/c2c_dialog.png)

**Analyse > Cloud-to-cloud distance…** measures, for each point of one cloud,
the distance to the nearest point of another. The result becomes a scalar
field on the compared cloud, shown in the Display popover and listed in
[Results](../results.md). The command is disabled until two clouds are open.

## The dialog

It stays open after a run, so you can adjust and run again. Esc closes it.

- **Compared** is the cloud that receives the field; **Reference** is the
  cloud it is measured against. **Swap** exchanges them.
- **Cutoff** (m, default 0.100) is the largest distance looked for. A point
  with no reference point within the cutoff gets no value.
- **Tolerance** (mm, default 5.0) sets the band whose share of points is
  reported, for example "93.2 % within ±5.0 mm". Changing it means a rerun.
- **Applies to** chooses the points measured.

| Applies to | What is measured | Cost |
|---|---|---|
| Visible part | Loaded nodes of both clouds; class visibility and clip boxes are ignored, and a coarsely loaded reference reads farther | A preview in memory, not saved; each run replaces the last |
| Selection | The compared cloud's pending selection (it must be complete) | Writes a field file for the whole cloud |
| Whole cloud | Every point of the compared cloud | Writes a field file, about 4 bytes per point (1.6 GB for 400 M points) |

Whole cloud and Selection ignore class visibility and clip boxes: distance is
geometry, so hidden noise classes can be nearest neighbours.

## Sign and normals

Both clouds are compared in world coordinates, so registered scans line up.
When the reference has normals the distance is signed: positive on the side
its normal points to, negative behind it. Normals that are not oriented are
flipped consistently (towards +Z on floors and roofs, away from the cloud's
centre on walls), so a wall pair offset outward reads positive on both walls.
Without normals the distance is unsigned and the legend says `unsigned (no
normals in <reference>)`.

## Results, Charts and report

A finished run adds a row "C2C · Scan 3 to Scan 1" to Results with its RMS as
metric. **Show chart** opens [Charts](../registration/charts.md) with a
histogram of 64 bins over ±cutoff. The legend gives RMS, median, p95 and mean;
two markers show the tolerance and the share inside it. Median and p95 are
accurate to cutoff/4096 (24 µm at 0.10 m).

**Export report…** on the row writes a folder with the statistics, timings
and histogram as CSV tables, the chart and the run's settings.

## Recompute

When a cloud moves after a run, its row reads Not current. **Recompute** reruns
it with the stored settings; a Selection run uses the current selection. It is disabled, with a reason, when the reference
is closed or a Selection run's selection no longer exists.

## Files

Fields are written to the temp folder first and copied into the scene's
`.nebula-edits` folder on save; see [Files and formats](../files.md).
Cancelling a run leaves no file and adds no row.

## M3C2 distance

![The M3C2 distance dialog](../images/m3c2_dialog.png)

**Analyse > M3C2 distance…** opens the same dialog with Method set to M3C2
(Lague et al., 2013). It measures along the surface normal instead of to the
nearest point, which suits terrain and walls that moved or deformed, and gives
a level of detection for each value.

- **Max depth** (m, default 0.100) is the cutoff field: the cylinder extends
  this far either side of a core point.
- **Normal scale** (m, 0.200) is the diameter of the neighbourhood in the
  reference used to fit each normal.
- **Cylinder diameter** (m, 0.100) is the width of the cylinder that gathers
  points from both clouds.
- **Core spacing** (m, 0.050) sets the core points: the compared cloud's
  octree level whose spacing is closest, so every point of that level is a
  core. A spacing finer than the cloud makes every point a core.
- **Registration error** (mm, 0.0) is typed by hand; Nebula does not read it
  from a registration. It adds to the level of detection.
- Tolerance does not apply and is hidden.

Each core gets the distance between the mean positions of the two clouds in
its cylinder, along the normal. Every compared point then takes the value of
its nearest core, so the field is smooth at the core spacing and **from core
points at 5 cm** appears in the legend.

**Normals.** Each normal is the smallest principal axis of the reference points
within the normal scale, oriented like normals in cloud-to-cloud distance
(towards +Z on floors and roofs, away from the cloud's centre on walls), so
signs agree across the surface. Positive means the compared cloud lies on the
normal's side.

**Level of detection and significance.** For a core, the 95 % level of
detection is `1.96 · sqrt(σ1²/n1 + σ2²/n2) + registration error`, with `σ`
the sample standard deviation of the projections and `n` the point counts. A
core is significant when its distance exceeds that level. The field's legend
shows the median as `LoD95 …`; the Results metric is the share of significant
cores.

**Results, Charts and report.** The chart, statistics and report are over core
points, not filled points, with ±LoD as markers. **Export report…** adds
`core_points.csv` (position, distance, level of detection, significance, point
counts). Visible part runs write no core file. The CSV sits beside the field
file as `<name>.cores.csv` and is copied on save.
