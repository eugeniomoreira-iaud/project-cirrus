# Tools

Each tool group on the rail has a page here:

- [Select: lasso and plane](select.md) picks points to delete or classify.
- [Clip box](clip.md) hides everything outside (or inside) a box.
- [Section](section.md) cuts a thin slab, a plan or an elevation, to look at.
- [Transform](transform.md) moves, rotates and scales clouds, and keeps a
  history of every change.
- [Measure and inspect](measure.md) measures distances and reads point values.
- [Classify](classify.md) manages point classes and deleted points.
- [Filters](filters.md) finds noise and outliers.
- [Merge](merge.md) joins clouds into one new cache with a field for the source.
- [Export](export.md) writes LAS or LAZ files and a processing report.
- [Render](render.md) sets the look and saves still images.
- [Cloud-to-cloud distance](distance.md) compares two clouds (cloud-to-cloud and M3C2).
- [Flatness and verticality](flatness.md) checks a wall or floor against its best-fit plane.
- [Plane detection](planes.md) finds the walls and floors of a cloud.
- [Segment planes](segment.md) labels detected planes Wall, Floor, Ceiling or Roof.
- [Find clutter](clutter.md) finds the furniture and objects that are not on the room's planes and assigns them to a class.
- [Geometric features](features.md) turns the local shape around each point (planarity, roughness, dip and more) into scalar fields.
- [Overlap thinning](thin.md) selects doubled-up points where scans overlap.
- [Results](../results.md) lists registrations, georeferences, analyses, planes, thinning runs, sections and the ground model.

Registration has its own chapter: [Registration](../registration/index.md).

Every change made with these tools is one undo step: **Ctrl Z** undoes it and
**Ctrl Y** (or Ctrl Shift Z) redoes it.
