# Concepts

## Reference, moving and target clouds

- The **reference** is the cloud that defines the project's coordinate system.
  It never moves during registration. A scene has one reference; by default it
  is the first cloud opened. Change it with the **Reference** list at the top
  of either tool, or right-click a cloud in the Scene panel and choose **Use as
  reference**.
- The **moving** cloud (the **Align** list) is the one being registered. It is
  the only cloud that moves.
- The **target** is the cloud it is registered onto. In Align by pairs it is
  always the reference. Fine align has a **To** list that can pick any cloud,
  which lets you chain clouds that do not overlap the reference (see
  [Workflow C](workflow-slam.md)).

A tick next to a cloud in the lists means it already has a current
registration. If you choose a target that is not yet aligned, Cirrus warns:
"*target* is not aligned yet. *moving* will follow it, not the reference."
Align the target first.

Changing either cloud clears the picks and results of the session.

## Point pairs

A **pair** is one point picked on the target and the same physical feature
picked on the moving cloud: a corner, a target sphere, a column base. Three
pairs are the minimum; four or more give a check on each other. Spread them
widely, in all three dimensions, and never along one line.

Each pick has a **precision**: half the spacing of the points drawn where you
clicked, shown in the status line as "Picked ±x mm at this zoom". Zoom in to
pick more precisely.

## Residuals and RMSE

A pair's **residual** is the distance, in millimetres, between its two points
after alignment. The **pair RMSE** (root mean square error) summarises all
enabled pairs. Compare it with the pick precision: an RMSE close to the
precision is as good as your picks allow.

A pair whose residual is much larger than the others (above three times the
median and above twice its pick precision, with four or more pairs) is
flagged **Check this pair** in red. It is usually a mis-pick.

Fine align reports residuals point-to-plane: the distance from each moving
point to the target's surface along that surface's normal.

## Scale in ppm

Laser scanners measure true distances, so TLS clouds need no scale. Drone
photogrammetry and some SLAM clouds can be slightly too large or too small.
Cirrus can estimate one uniform scale factor and shows its difference from 1
in **parts per million** (ppm): +13,200 ppm means 1.0132, or 13.2 mm too long
per metre.

Scale estimation is **off by default** in both tools. Both tools always
display the implied scale, so you can see whether it is needed even when it is
off.

## Keep vertical axis

Scanners are levelled, so their Z axis is already vertical. **Keep vertical
axis** (on by default) allows only a turn about the vertical axis plus a
shift, and shows the tilt that a free solve would have added. Turn it off for
clouds that are not levelled, such as handheld SLAM or drone clouds in a local
frame.

## Overlap region

Fine align works on the part the two clouds share. By default it uses the
whole clouds. You can limit it to a **region**: a lasso or plane selection
drawn on the target, and the target's clip box. A region speeds up the
refinement and keeps it away from parts that genuinely differ between the
clouds, such as vegetation, people or construction changes.

## Anchors

When the moving cloud was aligned by pairs onto the same target, Fine align
can **hold the point pairs as anchors**: the pairs act as weighted constraints
during refinement, so the surfaces cannot slide the cloud away from the
features you identified. Anchors are on by default when available.

## The never-worse guard

Fine align never offers a result that is worse than where it started. After a
refinement Cirrus compares the result with the starting alignment:

- the **score** (a point-to-plane RMS on a fixed sample, where a point with no partner counts as the cut distance, so it also measures how much overlaps) must not get
  worse (when the scale was estimated, the points both clouds share must fit
  no more than 1 % worse and keep 90 % of the overlap); and
- with anchors, the pair RMSE must not grow beyond the larger of its previous
  value and twice the combined pick precision.

If either check fails, the result is rejected, **Apply** stays disabled, and
the cloud stays where it was. The review explains which check failed.

## Registration records

Applying a registration stores a record on the moving cloud: the target, the
date, the score or pair RMSE, and the scale. The Inspector's
**Registration** section shows it, for example "Aligned to station 1 ·
date · score 2.1 mm · scale 1.0000". It warns if the target has moved or
been removed since. A new registration of the same cloud replaces the record.

## Automatic Fine align

Tick **Automatic** to refine without choosing a start distance. Fine align
starts from your pairs, or from where the cloud sits, and works only on the
part both clouds share. It runs passes from wide to tight (2 m, 0.5 m, 0.2 m,
with more samples each time), repeats a pass with twice the samples when it
runs short of overlap, and estimates scale in the last pass, or earlier if a pass is refused. A pass is
kept when the shared points fit no more than 1 % worse, the overlap holds and
the pairs stay within their pick precision.

**Max start distance** and **Sample** under Advanced become lower limits. Pairs
still help: without them a fit can be off by more in a direction the shared
part holds weakly. The [registration report](report.md) lists every pass and
its time.
