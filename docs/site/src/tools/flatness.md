# Flatness and verticality

![The Plane fit section of the Inspector](../images/plane_fit_inspector.png)

**Analyse > Flatness and verticality** fits a plane to the selected points
and reports how far they stray from it. Use it to check that a wall is plumb
and flat, or that a floor is level and even.

## Run it

1. Select the points of one wall or floor with the [Select](select.md) tools
   and wait for the selection to finish.
2. Choose **Analyse > Flatness and verticality**. There is no dialog. The
   command is disabled with a reason until a complete selection exists, and
   while another plane fit runs.

The fit covers the cloud that holds the selection. The result appears in
[Results](../results.md) and in the Inspector's **Plane fit** section.

## Wall or floor, and the side

A plane more upright than 45° is a wall; otherwise it is a floor. Distances
to the plane are signed. Positive is the side you were looking from when you
ran the command, and the report states it; run it from the other side and the
signs flip.

## What it reports

- **Tilt:** the angle from vertical (wall) or from level (floor), in degrees.
- **Lean or Fall:** the offset in millimetres over the selection's height
  (wall) or length (floor), with the direction as a whole-degree bearing
  clockwise from +Y towards +X. In a georeferenced scene this is relative to
  grid north.
- **Statistics:** RMS, 95th percentile and maximum of the distances, and the
  lowest and highest signed deviation.
- **Straightedge:** the worst gap under a straightedge of the given length
  laid across the surface, and the number of windows tested. A gap is read only
  where there is surface under both ends of the straightedge, and is never
  deeper than the surface's own relief under it. Edit
  **Straightedge** in the Inspector (default 2.00 m); a change reruns the fit
  on the selection that is still pending, and is disabled with the reason when
  it is gone.

## Colour by deviation

Every run writes a scalar field, **Distance to plane**, for the selected
points. **Colour by deviation** in the Plane fit section shows it with the
Scalar colour mode of the Display popover.

## Report

**Export report…** (in the section, or the run's Results menu) saves the
figures, timings and charts. **Show chart** in the Results menu opens the
position profile and the deviation histogram in Charts.

Recompute is not offered: after a cloud moves the run reads Not current, and
you run the command again on a new selection.
