# Clip boxes

Owner-agreed design (December 2026 sessions). Replaces the Inspector-only
Min/Max clip box with boxes edited in the viewport and by typed values.

## 1. Two boxes

- **Cloud box**: one per cloud, in the cloud's own frame, axis-aligned in that
  frame (it turns with the cloud's transform). This is today's clip box.
- **Scene box**: one per scene, in world coordinates, with a **yaw** (rotation
  about the vertical axis through its centre). It clips every cloud.
- A point shows only if both boxes keep it. Each box keeps its inside or its
  outside.
- Registration keeps using the cloud box only (its "Use clip box" option).
  Selections and filters respect both boxes, captured when the layer is
  created, as the cloud box is today.

## 2. States

Each box has three independent states:

- **Shown**: its outline is drawn.
- **Active**: it clips.
- **Editing**: its faces and edges can be grabbed. Only while the Clip tool is
  open (the Clip window shows); otherwise clicks pass through to the scene.
  The **Edit** button of a saved box recalls it and opens the Clip tool.

## 3. Editing in the viewport

- Hovering a face fills it lightly; dragging it pushes or pulls that face
  along its normal, and the box redraws live.
- Holding **Shift** grabs the back face under the pointer instead of the
  front one, so a box can be shrunk from behind.
- Dragging a vertical edge of the scene box turns its yaw. Horizontal edges do
  nothing.
- Each finished drag is one undo step.

## 4. Clip window (Clip tool)

- Box: Scene or Cloud (the selected cloud).
- Shown, Active, Keep inside / Keep outside.
- Centre X/Y/Z, Size X/Y/Z and, for the scene box, Yaw: typed absolute values.
- Move by / Resize by / Rotate by: a typed amount applied with X/Y/Z (or yaw)
  buttons, e.g. +0.50 m on X, +15°.
- Align to wall (scene box): pick two points along a wall; the yaw turns so the
  box's X axis runs along that wall.
- Fit: resets the box around the visible clouds (scene) or the cloud (cloud).
- Each typed change is one undo step.

## 5. Saved boxes

- A **Boxes** tab next to Classes and Measures lists saved boxes by name.
- **Save current** stores the box being edited under a name.
- Clicking a row recalls it (makes it the current box of its kind, shown and
  active). **Edit** recalls it and opens the Clip tool. **Update** overwrites the
  saved copy with the current box of the same kind; **Rename**; **Delete**.
- Saved boxes are stored with the scene.

## 6. Not in this round

- Scene axes (realigning the app's X/Y to a plane or box without changing
  registration) is the next step.
- Outlines are drawn without depth testing against the points.
- Clip boxes never shrink automatically.
