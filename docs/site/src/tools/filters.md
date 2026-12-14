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

Lengths are in source units. The defaults for r and v follow each cloud's
point spacing; **Reset** restores them.

Typical uses:

- **Statistical** for scattered noise around surfaces, such as mixed pixels
  at edges.
- **Radius** for isolated points in empty space.
- **Small-cluster** for floating clumps: birds, passers-by, reflections.
