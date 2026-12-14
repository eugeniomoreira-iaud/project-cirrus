# Clip box

![The Clip box tool and its window](../images/clip_tool.png)

A clip box hides the points outside (or inside) a box. Use it to look inside a
building, isolate a room, or limit a selection.

There are two kinds of box:

- The **scene box** clips every cloud. It lives in world coordinates and can
  turn about the vertical axis (its yaw), so it can follow a wall that does not
  run along X or Y.
- The **cloud box** clips one cloud. It lives in that cloud's own coordinates
  and moves with the cloud's transform.

A point shows only when both boxes keep it.

## Editing a box

1. Press **C**. The **Clip box** window opens.
2. Choose **Scene** or **Cloud** (Cloud edits the selected cloud's box).
3. With no box yet, click **Create around the clouds**.
4. In the viewport:
   - Drag a face to push or pull it. The hovered face is filled lightly.
   - Hold **Shift** to grab the back face instead of the front one, so a box
     can be shrunk from behind. From inside the box only Shift works, so a
     plain click there still orbits.
   - Drag a vertical edge of the scene box to turn it.
5. Or type values in the window:
   - **Centre** and **Size** set the box directly; **Yaw °** turns the scene box.
   - **Move** and **Resize** add or remove the **Step** along X, Y or Z.
   - **Turn** turns the scene box by the given angle.
   - **Align to wall**: click two points along a wall. The scene box turns so
     its X axis runs along the wall.
   - **Fit** resets the box around the clouds; **Remove** deletes it.

Faces and edges can only be grabbed while the Clip box tool is active. In the
other tools clicks pass through the box.

## Shown and Active

- **Shown** draws the box outline.
- **Active** makes the box clip.

They are independent: a box can clip without being drawn, or be drawn while it
clips nothing.

## Saved boxes

The **Boxes** tab, next to Classes and Measures, keeps named boxes with the
scene.

- **Save current** stores the box the Clip box window edits under the typed
  name.
- Click a row to recall it. The recalled box becomes active and shown.
- The row buttons are **Edit** (recall it and open the Clip box tool),
  **Update** (store the current box of that kind in the row), **Rename** and
  **Delete**.

## Notes

Clipping only hides points. It deletes nothing, and clipped points cannot be
selected. Every box change is an undo step. Saved boxes are not on the undo
stack.

Fine align (ICP) uses the cloud box only, through its **Use clip box** option.

The clip box does not limit export: exported files contain all points of the
exported classes, whatever is clipped. To leave points out of an export,
delete them first.
