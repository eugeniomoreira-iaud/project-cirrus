# Navigation and selection

## Camera

| Action | Mouse or key |
|---|---|
| Orbit | Left drag or right drag |
| Pan | Middle drag, or Shift with an orbit drag |
| Zoom | Wheel. Close to the centre of the view it flies forward, through walls |
| Fit the selected clouds | F |
| Fit all clouds | Shift F |
| Front, side, top view | 1, 3, 7 |
| Perspective / orthographic | 5 |
| Eye-dome lighting on or off | E |

In the Lasso tool, left drag draws instead of orbiting; use right drag to
orbit.

Navigation keys do nothing while the cursor is in a text field.

### View cube

The cube at the top right of the viewport shows the camera's orientation.
Each face is a 3 by 3 grid; the zone under the pointer lights up:

- the **centre** of a face (TOP, BTM, FRONT, BACK, L, R) looks straight at the
  scene from that side;
- an **edge** strip looks from 45° between its two faces, for example
  top-front;
- a **corner** square looks from the isometric direction of its three faces,
  for example top-front-right. Switch to Orthographic (5) for a true
  isometric view.

### View bar

The dark bar at the bottom centre of the viewport has, from left to right:

- **Fit selected** (F) and **Fit all** (Shift F);
- **Perspective** and **Orthographic** (5 toggles between them);
- **Eye-dome lighting** (E), a shading effect that brings out edges and depth
  in clouds without normals;
- **Display**: the colour mode (RGB, Intensity, Class, Elevation, Uniform,
  Scalar), the point size and adaptive point size. The View menu's **Color
  by** list calls Class "Classification".

![Display with Scalar](images/display_scalar.png)

**Scalar** colours the cloud by a field an analysis produced. It is greyed
until the cloud has one. Choose the field under **Field**, then set **Low** and
**High**, or drag the two handles on the histogram, which shows how the values
spread. Low and High must stay in order; an inverted pair is ignored. Points
beyond the range, or with no value, draw grey. **Ramp** picks the colours:
Blue-red (the default), Grey, Viridis or Rainbow. Tick **Hide outside range**
to stop drawing the points beyond the range and those with no value; hidden
points cannot be picked either. A legend at the viewport's
bottom left shows the field name, the colour ramp and the range with its unit.
It also reads "grey: no value or beyond the range" (or "hidden: …" while
hiding), and "Not current: Scan 3 moved since" when a cloud has moved since
the field was computed. The ramp and Hide outside range
are saved with the scene and with saved views, and rendered stills and videos
follow them.

A colour mode is unavailable when the cloud lacks that data, for example RGB
on a cloud without colour.

### Right-click menu

A right click (without dragging) in the viewport opens **Inspect point**,
**Measure from here** and **Clear selection**.

## Selecting clouds

Most tools act on the selected cloud or clouds. In the Navigate and Transform
tools:

- click a cloud to select only that cloud;
- Shift-click or Ctrl-click a cloud to add it to the selection or remove it;
- click empty space to clear the selection.

The Scene panel rows work the same way. Selected clouds show a dashed blue
bounding box.

Selecting **points** is a different task: see
[Select: lasso and plane](tools/select.md).

## Level of detail

Nebula draws a level of detail that depends on the distance to the camera, and
loads finer detail while the camera is still. The status line says
"Loading detail" while it does. Tools that pick a point by clicking (Measure,
Inspect, Plane, Align by pairs) can only hit points that are drawn, so zoom
in before picking for the best precision.
