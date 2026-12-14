# Transform

The Transform tool moves and rotates whole clouds. Every change is recorded in
the cloud's history, so you can always see, copy, export or revert any earlier
position. The source file is never changed: the transform is stored in the
scene and applied when you export.

## Handles in the viewport

Select one or more clouds and press **T**. The group has two members, **Move**
and **Rotate**; switch between them in the options bar, from the rail flyout,
or with **Shift T**.

- **Move** shows three arrows along the world X, Y and Z axes. Drag an arrow
  to slide the cloud along that axis. A label shows the distance, for example
  "Δx +0.123".
- **Rotate** shows three rings. Drag a ring to turn the cloud about that axis
  through the pivot. A label shows the angle, for example "Rx +12.5°".

Hold **Ctrl** while dragging to snap: moves snap to 0.1 units and rotations to
5°. Press **Esc** during a drag to cancel that drag.

## Move and rotate dialog

The tool opens the **Move and rotate** window for the selected clouds. Drags
and typed values only preview: the clouds move, but nothing is recorded until
you press **Apply**. You can combine as many moves and rotations as you need,
and the history gets one **Transform** step with the final matrix.

- **Move** and **Rotate** switch the handles, as the options bar does.
- **Move X, Y, Z** (metres) and **Rotate X, Y, Z** (degrees) show the total
  change since the window opened. Type or drag a value to change it; the
  handles follow.
- **Undo** (or **Ctrl Z**) steps back through the drags and edits made in the
  window.
- **Reset** returns the clouds to where they were when the window opened,
  without closing it.
- **Cancel** (or **Esc**) puts the clouds back and records nothing.
- **Apply** records the change as one undo step and one history step per
  cloud.

Leaving the tool or selecting other clouds keeps the pending change, as if you
had pressed Apply.

The handles work in world axes and keep the same size on screen at any zoom.
An arrow that points straight at you is hidden; orbit a little to use it.

With several clouds selected, the handles move or rotate them together about
the centre of their pivots, shown as a blue cross. Hidden clouds are left out.

Click a cloud (away from the handles) to select it; Shift-click or Ctrl-click
to add or remove clouds. See [Navigation and selection](../navigation.md).

## Typing values

The **Transform** section of the Inspector opens when you use the tool. All
values are in source units and degrees:

- **Move**: translation x, y, z;
- **Rotate**: rotation about X, Y and Z, in degrees;
- **Pivot**: the point the cloud rotates and scales about. Changing the pivot
  does not move the cloud;
- **Scale**: one uniform factor, shown also in parts per million (for example
  "+12,700 ppm"). Scale is set only here; there is no scale handle.

**Reset transform** (also in the Edit menu) returns the cloud to its source
position.

With several clouds selected the Inspector lists them; select one cloud to type
values.

## Transform history

![The History panel with a step selected](../images/history_section.png)

Open the **History** panel (next to the Inspector) with one cloud selected. It
lists each change to that cloud's position:

`N  Source · date and time (UTC) · RMS`

The source says where the change came from: Start (the original position),
Transform (the Move and rotate dialog or values typed in the Inspector), Move
and Rotate (single drags in scenes saved before the dialog), Reset, Pairs and ICP
(registration, with their RMS error), Matrix, or "Inverse of N". Steps are
saved with the scene.

Click a step to see its 4×4 matrix and these buttons:

- **Copy**: copies the matrix as four lines of text, readable by CloudCompare.
- **Revert to here**: puts the cloud back where it was at that step and drops
  the later steps. Ctrl Z brings them back.
- **Apply inverse**: undoes that step's change on top of the current position,
  as a new step "Inverse of N".

Two more buttons act on the whole history:

- **Matrix…** opens the matrix dialog (below).
- **Export CSV…** saves every step with its source, time, RMS (in metres) and
  the 16 matrix values, as `<cloud name> transforms.csv`.

## Matrix dialog

![The Cloud matrix dialog](../images/matrix_dialog.png)

**History > Matrix…** opens the **Cloud matrix** window for the selected
cloud. The matrix converts source coordinates to scene coordinates and starts
filled with the cloud's current matrix.

- **Type** values into the 16 cells, or **paste** a whole 4×4 matrix into any
  cell: 16 numbers separated by spaces, commas, semicolons or line breaks, as
  copied from CloudCompare, a registration report or another cloud's history.
- **Invert** replaces the cells with the inverse matrix.
- **Copy** copies the matrix as text.
- Tick **Apply on top of the current matrix** to combine the new matrix with
  the current one, as CloudCompare's "Apply transformation" does. Leave it
  unticked to replace the current matrix.
- **Apply** sets the matrix as a new "Matrix" step. Ctrl Z undoes it.

The matrix must describe a rotation, a translation and one uniform scale. The
dialog refuses shear, mirroring, and a last row other than `0 0 0 1`, and says
why.

To export a matrix to a file, use **Copy** and paste it where you need it, or
**Export CSV…** in the History panel for every step.
