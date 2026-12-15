# Overlap thinning

![The Thin overlaps dialog](../images/thin_overlaps_dialog.png)

**Edit > Thin overlaps…** removes the doubled-up points where scans overlap.
It selects the points of one cloud that sit where another cloud is denser, so
you can delete them and keep the better coverage.

## The rule

Space is cut into cubes of the **Voxel size**. In each cube, the cloud with the
most points keeps them and the others yield theirs. Ties go to the cloud
that is earlier in the Scene list, so the result does not depend on the order
you thin the clouds in.

## Run it

1. Select the cloud to thin in the Scene panel.
2. Choose **Edit > Thin overlaps…**.
3. Under **Against**, check the clouds to compare with. By default every other
   visible cloud is checked.
4. **Voxel size** (mm) starts at the finest spacing of the clouds involved.
   Larger voxels thin harder.
5. Choose **Select overlaps**.

The points that yield become the cloud's pending selection, and the status line
reads, for example, `Selected 18.2 M points in overlaps (31 %)`. Choose
**Delete** to remove them; Ctrl Z restores them.

One run thins one cloud. To thin both scans of a pair, run it once on each and
Delete after each run. Counting uses every original point of every cloud,
ignoring class visibility, clip boxes and earlier deletions, so the result is
the same whichever cloud you thin first; the count can be higher than what
Delete removes when some points are already hidden or deleted.

## Results

The run adds a row, `Thin overlaps · Scan 2`, with the share selected. Its
menu offers **Export report…**, which lists the points yielded to each cloud
and the timings. If you change the layers of the pending selection before
Delete, run the thinning again.
