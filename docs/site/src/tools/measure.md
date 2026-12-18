# Measure and inspect

## Measure (M)

Press **M** to open the Measure tool; it keeps the mode you used last. Pick a
mode from the Measure group's flyout, or press Shift M to cycle Distance,
Polyline, Area, Height and Inspect point.

- **Distance:** click the first point, then the second.
- **Polyline:** click each vertex in turn. Double-click the last one (or press
  Enter) to finish; the measure is the total length of its legs.
- **Area:** click the corners in turn, at least three. Double-click the last
  (or press Enter) to finish; the outline is drawn closed. The area is taken on
  the best-fit plane of the corners.
- **Height:** click two points. Nebula draws a vertical line and a horizontal
  line between them and reports the height difference (Δz).

**Snap to** in the options bar sets how picks land. **Nearest point** (the
default) takes the drawn point under the cursor. **Plane** fits a plane to the
points around the cursor and puts the pick on it; **Plane intersection**
finds up to three planes and picks their corner, or the edge where two meet.
**Radius** (m, default 0.250, up to 1.000) sets how far around the cursor to
look; it is hidden for Nearest point. When no plane or corner is found, the
pick falls back to the nearest point (one plane falls back to it for Plane
intersection, and a result farther than the radius is dropped). A snapped
endpoint is labelled, for example "Snap: corner of 3 planes", and follows its
cloud when you move it. The choice is not saved with the scene.

![Snap to and Radius in the options bar](../images/measure_snap_options.png)

While vertices are pending, Backspace removes the last one and Esc drops the
unfinished measure. Switching mode also drops it. Enter finishes only while
vertices are pending; otherwise it keeps its usual job, Assign last class.

The viewport labels each measurement "#n · value", at the middle of the last
segment drawn. The points may lie on different clouds. Values are in source
units (areas in square source units), measured in scene space, so they follow
the clouds when you move them.

You can only click points that are drawn. Zoom in before clicking for a
precise pick.

The **Measures** panel lists every measurement, for example "#1 3.210",
"#4 23.418 · 5 legs", "#5 41.206 · perimeter 27.100" and
"#6 Δz 3.204 · horizontal 1.250". Click a row to highlight it in the viewport;
a distance row then shows its components (Δx, Δy, Δz). The bin button deletes
it. Measurements are saved with the scene. A finished measure is not an undo
step; delete it from the list.

![The Measure group's flyout](../images/rail_flyout_measure.png)

If a measured cloud is missing, or its source changed since the measurement
was taken, the measurement is shown as unavailable.

## Inspect points (I)

Press **I** (or Shift M from Measure) and click a point. A card at the bottom
left of the viewport shows the values stored for that point.

Right-clicking in the viewport also offers **Inspect point** and **Measure
from here**.
