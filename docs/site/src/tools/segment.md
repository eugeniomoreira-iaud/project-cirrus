# Segment planes

**Analyse > Segment planes…** labels the planes of a [Detect planes](planes.md)
run as Wall, Floor, Ceiling or Roof, and selects all planes of one label so
you can assign them to a class. Run Detect planes first; the command works on
the Planes run shown in [Results](../results.md), or else the last Planes run
that found a plane.

## The rules

Each plane is labelled from its tilt (0° level, 90° vertical) and from the
other planes of the same run, in this order:

1. Tilt over 80°: **Wall**.
2. Tilt from 10° to 80°: **Roof**.
3. A level plane with no other non-wall plane above it (a plane whose outline
   overlaps by more than 0.1 m both ways and rises more than 0.5 m over it):
   **Roof**.
4. A level plane at least 1.8 m above the next level plane below it:
   **Ceiling**.
5. Any other level plane, including the lowest: **Floor**.

Only detected planes count as "above". Trees, ducts or furniture that were not
detected as planes do not stop a plane being labelled Roof.

## The dialog

It stays open and Esc closes it. The top table lists the four labels with the
number of planes and points of each. **Select** makes the planes of that label
the pending selection (one plane per entry in the selection history), ready
for Delete or Assign. The status line reads `Selected 2 Wall planes.`. The
button is disabled when no plane has the label.

The first time you select a label, a class with that name is created
(Wall, Floor, Ceiling, Roof), unless a class with that name already exists
(case ignored). **Assign last class** then assigns the selection to it.

The list below shows every plane, largest first. Click a row to frame the
plane. Use its combo box to correct a label, for example when the top
ceiling of an indoor scan reads as Roof because nothing lies above it:
change it to Ceiling, and Select again.

**Export report…** writes a folder with the labels, the planes (label, area,
tilt, height, inliers) and the timing.

Labels are not saved with the scene. They are worked out again each time the
dialog opens, so corrections are lost when it closes.

To find what is *not* on these planes (furniture, boxes), see [Find clutter](clutter.md).
