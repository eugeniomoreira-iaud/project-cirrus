# Clip box

![The Clip box tool and its options](../images/clip_tool.png)

The clip box hides the parts of a cloud outside (or inside) an axis-aligned
box. Use it to look inside a building, isolate a room, or limit a Plane
selection or a registration region.

1. Select one cloud and press **C**.
2. In the Inspector, open the **Clip box** section and tick **Clip**. The box
   starts at the cloud's full extent.
3. Type the **Min** and **Max** corners (x, y, z) in the cloud's own source
   units.
4. In the options bar choose **Keep inside** or **Keep outside**.

**Reset** in the options bar (or Edit > Reset clip box) removes the box.

Clipping only hides points. It deletes nothing, and clipped points cannot be
selected. Each cloud has its own clip box, saved with the scene, and every
change is an undo step.

The clip box does not limit export: exported files contain all points of the
exported classes, whatever is clipped. To leave points out of an export,
delete them first.
