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

Pressing **C** opens the **Clip box** window and starts a *draft*. The box
changes live as you edit it; only **Save** keeps it.

1. Press **C**. The **Clip box** window opens.
2. Choose **Scene** or **Cloud** (Cloud edits the selected cloud's box).
3. With no box yet, the draft starts as a box fitted around the clouds. With
   no cloud shown there is nothing to fit.
4. In the viewport:
   - Drag a face to push or pull it. The hovered face is filled lightly.
   - Hold **Shift** to grab the back face instead of the front one, so a box
     can be shrunk from behind. From inside the box only Shift works, so a
     plain click there still orbits.
   - Drag a vertical edge to turn the box about the vertical axis.
5. Or type values in the window:
   - **Centre** and **Size** set the box directly; **Yaw °** turns the box.
   - **Move** and **Resize** add or remove the **Step** along X, Y or Z.
   - **Turn** turns the box by the given angle.
   - **Align to wall**: click two points along a wall. The box turns so its X
     axis runs along the wall. This works for the scene box and the cloud box.
   - **Fit** resets the box around the clouds; **Remove** deletes it.
6. Click **Save** to apply the draft, or **Cancel** to throw it away. When the
   draft is a new box, type its name next to **Save** (it starts as `Box 1`,
   `Box 2` and so on). A draft opened from a row with **Edit** keeps the row's
   name and updates that row.

Leaving the tool any other way (another tool, closing the window) discards the
draft. **Esc** steps back one thing at a time: first an edge or face drag in
progress, then an Align to wall pick, then the draft itself. While a draft has
unsaved changes, **Edit** on the rows is disabled.

Faces and edges can only be grabbed while the Clip box tool is active. In the
other tools clicks pass through the box.

## Shown and Active

- **Shown** draws the box outline.
- **Active** makes the box clip.

They are independent: a box can clip without being drawn, or be drawn while it
clips nothing. A row's checkbox in the **Boxes** tab is the same setting as
**Active**.

## Saved boxes

The **Boxes** tab, next to Classes and Measures, keeps named boxes with the
scene.

- Tick a row to clip with that box; untick it to stop clipping. The box stays
  in place, switched off.
- The eye on a row shows or hides the box outline without changing the
  clipping. **Save** hides the outline. On a row whose box is not the current
  one, the eye draws that box's outline in any tool (a cloud's box only while
  its cloud is the one selected and shown), and is not an undo step.
- A box that matches no saved row (an Inspector edit, an older scene, an undone
  Save) appears as an **Unsaved box** row, with a checkbox, the eye and a
  **Save** button.
- When ticking a row or using **Edit** would replace an unsaved box, that box
  is first saved as a row of its own (`Box 1`, `Box 2` and so on), so nothing
  is lost.
- The **Edit** button on a row opens the box as a draft in the Clip box tool.
- Right-click a row for **Rename** and **Delete**, or **Remove** on an unsaved
  box.

## Notes

Clipping only hides points. It deletes nothing, and clipped points cannot be
selected. Every box change is an undo step. Saved boxes are not on the undo
stack.

Fine align (ICP) uses the cloud box only, through its **Use clip box** option.

The clip box does not limit export: exported files contain all points of the
exported classes, whatever is clipped. To leave points out of an export,
delete them first.
