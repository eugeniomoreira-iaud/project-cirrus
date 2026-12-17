# Results

![The Results panel](../images/results_panel.png)

The **Results** tab in the dock, beside Inspector and History, lists what you have produced: every
registration, georeference, analysis run and section, oldest first, numbered #1, #2, and so on. Open
it from **Window > Results**. A layout saved before this panel existed has no
Results tab; Window > Results adds it.

| Row | Text | Metric |
|---|---|---|
| Registration | Registration · Scan 3 to Scan 1 | the score or pair RMSE, as in the Inspector |
| Georeference | Georeference · 4 points · EPSG:25829 | the RMS of the control points, in mm |
| Analysis | C2C · Scan 3 to Scan 1 | the run's metric, or Not current in amber when a cloud moved since |
| Analysis | Flatness · Scan 3 wall | RMS in mm, or Not current in amber when the cloud moved since |
| Planes | Planes · Scan 3 · Visible part | the number of planes found; select it to list its planes and outline them in the viewport, and click a plane to select its points |
| Thin | Thin overlaps · Scan 2 | the share of points selected in overlaps |
| Section | Section 1 · horizontal 3.200 m, or Section 2 · vertical 0.05 m | a dash until the section has been extracted |
| Ground model | Ground model · cell 0.50 m · 61 % ground | the share of points that are ground |

The tab title shows the count ("Results 3").

- **Registration:** click a row to select and frame the moved cloud; Ctrl or
  Shift click adds rows. Right-click for **Export report…**. A row whose
  cloud is closed stays in the list.
- **Georeference:** click a row to show its control points in the viewport. Right-click for **Export report…** or **Show chart**. See [Georeference](registration/georeference.md).
- **Show chart:** a registration row's menu has **Show chart**, which opens
  [Charts](registration/charts.md) for it. A selected section row shows its
  line-fit residuals there once lines are fitted.
- **Analysis:** right-click for **Colour by this** (when the run has a scalar
  field), **Show chart** and **Export report…** (cloud-to-cloud and M3C2 runs; see
  [Cloud-to-cloud distance](tools/distance.md); Flatness runs show **Show chart** and **Export report…** too, see [Flatness and verticality](tools/flatness.md); Geometric features runs show **Export report…**, see [Geometric features](tools/features.md)); M3C2 rows show the share of
  significant cores as their metric, **Recompute** (only when Not
  current; disabled with a reason when it cannot run) or **Remove**. Ctrl Z restores a removed run with its
  field. Hovering a Not current row says which cloud moved.
- **Ground model:** right-click for **Show chart** (the residual histogram) and
  **Export report…**; see [Filters](tools/filters.md#ground).
- **Section:** click a row to apply it, click again to turn it off. Ctrl or
  Shift click adds rows to a selection for **Export section…** without changing
  the applied one. Right-click
  for **Look along section**, **Rename** or **Remove**. Removing the applied
  section stops the clipping at once.

See [Section](tools/section.md) for how sections are made.
