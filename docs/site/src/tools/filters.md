# Filters

![The Statistical outlier removal dialog](../images/filter_dialog.png)

The filters find noise and stray points. A filter never deletes anything: its
result becomes a [pending selection](select.md#the-pending-selection), which
you then delete, classify, [split](select.md#splitting-a-cloud) or clear.

1. Select one cloud.
2. Choose a filter from the **Filters** menu or the Filters group on the rail.
3. Adjust the parameters (hover a parameter for help) and click **Find
   outliers** or **Find small clusters**. Hold Shift to add to the current
   selection or Alt to subtract from it.
4. Check the highlighted points, then press **Del** to delete them or assign
   them to a class such as 7 Low Noise.

Each dialog explains what the filter removes, what it misses, and the
published method it follows. **Help > Filters guide…** compares the three.

Filters run on every point at full resolution. Hidden and deleted points are
ignored and do not count as neighbours.

| Filter | Selects | Parameters (default) |
|---|---|---|
| Statistical outlier removal | Points whose mean distance to their k nearest neighbours exceeds the global mean by more than n standard deviations | Neighbours k (6), Deviations n (1.0) |
| Radius outlier removal | Points with fewer than N other points within radius r | Radius r (4 × the cloud's point spacing), Min neighbours N (4) |
| Small-cluster removal | Groups of touching voxels holding fewer than M points in total | Voxel size v (2 × the cloud's point spacing), Min points M (50) |
| Ground (cloth simulation) | Points within the max distance of a simulated cloth draped over the inverted cloud | Terrain (Gentle slope), Cloth cell (0.50 m), Max distance (0.50 m) |

Lengths are in source units. The defaults for r and v follow each cloud's
point spacing; **Reset** restores them.

Typical uses:

- **Statistical** for scattered noise around surfaces, such as mixed pixels
  at edges.
- **Radius** for isolated points in empty space.
- **Small-cluster** for floating clumps: birds, passers-by, reflections.

## Ground

**Filters > Ground (cloth simulation)…** selects the ground points. It follows
the cloth simulation filter of Zhang and others (2016): the cloud is turned
upside down and a cloth falls onto it, so the cloth settles on the terrain.
Points within the max distance of the cloth are ground.

- **Terrain** sets how stiff the cloth is: Flat, Gentle slope or Steep slope.
- **Cloth cell** is the spacing of the cloth grid in metres. Larger cells run
  faster and follow small features less.
- **Max distance** is how far a point may lie from the cloth and still count
  as ground.

The filter runs on the selected cloud. Click **Find ground**; the ground
becomes a pending selection like any other filter's result. The cloth is kept
as the scene's ground model and saved with the scene as
`<scene>.cirrus-edits/ground.raster`. A second run on another cloud replaces
the model. The ground model appears in [Results](../results.md); **Export
report…** in the dialog writes the report. Its counts and residual histogram
come from a coarse sample of the cloud, so shares differ slightly from the
pending selection. **File > Export contours…** turns the ground model into
contour lines; see [Export](export.md#export-contours).
