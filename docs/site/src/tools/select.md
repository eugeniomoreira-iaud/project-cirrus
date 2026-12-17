# Select: lasso and plane

The Select group picks points so you can delete or classify them. Both tools
need exactly one selected cloud.

## The Select window

Pressing **L** or **P** opens the **Select** window. It stays open while you
work, so you can combine shapes before deciding what to do with the points:

- **Shape** switches between Lasso and Plane without losing the selection.
- **Mode** sets what the next shape does, for both shapes: **Replace** starts
  a new selection, **Add (Shift)** adds to it, **Subtract (Alt)** removes from
  it. Holding Shift or Alt while drawing or clicking does the same.
- **Steps** lists the shapes so far, for example "1 Add lasso", "2 Subtract
  plane". **Undo** (Ctrl Z) removes the last one.
- **Invert** (Ctrl I) swaps selected and unselected points.
- The bottom row finishes the selection: **Delete**, **Assign to**, **New
  class…**, **Split** or **Clear** (see below).

Selections are computed at full resolution: every point of the cloud that
falls inside the shape is selected, not only the points drawn on screen.
Hidden classes and clipped points are never selected.

## Lasso select (L)

![The Lasso tool and its options](../images/lasso_tool.png)

1. Select the cloud and press **L**.
2. Orbit (right drag) until the points to select are clear of the rest.
3. Hold the left button and draw around them. Releasing the button closes the
   lasso.

The lasso selects every point whose position on screen, as seen at the moment
you drew, falls inside the outline, through the whole depth of the cloud.

The Select window's **Mode** sets what a new lasso does. Combine several lassos from different viewpoints to cut a precise shape.

## Plane (P)

![The Plane tool and its options](../images/plane_tool.png)

The Plane tool selects a slab of points around a plane: a wall, a floor or a
façade.

1. Select the cloud and press **P**.
2. Click three points on the surface, not in a line. The options bar counts
   "N of 3 points".
3. Set **Thickness ±**: the distance on each side of the plane, in source
   units. The default is 0.01. The selection updates as you change it.

The third click applies the plane with the window's **Mode**; hold Shift or
Alt on it to add or subtract instead. A fourth click starts a new plane.

A click only needs to land near a point: the pick takes the displayed point
nearest the cursor, within a few pixels. The plane has no edges; use the
[clip box](clip.md) to limit it.

## The pending selection

Selected points are highlighted and counted in the status line. The selection
is pending: nothing has changed yet, and it survives orbiting and switching
tools. While it is still being computed the count reads "≥ N selected".

The Select window, or in other tools a floating bar over the viewport, offers
what to do with it:

| Button | Key | Effect |
|---|---|---|
| Delete | Del | Moves the points into a new deleted layer |
| Assign to *last class* | Enter | Puts the points into the last class you used |
| Assign to ▾ | | Puts the points into a class you choose |
| New class… | | Creates a class and assigns the points to it |
| Split | | Moves the points into a new cloud (see below) |
| Clear | Esc | Drops the selection |

The Select menu also has **Select all** (Ctrl A) and **Invert selection**
(Ctrl I). While a selection is pending, Ctrl Z removes its last shape.

## Splitting a cloud

**Split** turns the selection into a cloud of its own. It works for any
pending selection: lasso, plane or a filter's result.

1. The selected points are deleted from their cloud, as with **Delete**, in a
   class named "Split off — *new name*".
2. A new cloud named `name split 1` (the number goes up when the name is
   taken) appears in the same folder of the Scene panel, holding exactly those
   points, and is selected.
3. It starts with the original cloud's edits as they were before the split,
   its transform, view settings and cloud clip box. It shows the same scalar
   fields, normals and attributes.

No file is written and nothing is converted: the new cloud is a **part**. It
reads the original cloud's cache and keeps only its own points. Its Scene row
shows a puzzle icon with the tooltip "Part of *source*, saved only in the
scene". From then on the two clouds are independent: moving, editing or
removing one never changes the other.

Split waits until running edits and filters finish ("Wait for running edits").
Ctrl Z removes the part and restores the points in the original cloud; Ctrl
Shift Z brings it back with the same edits.

A part exists only in its scene: save the scene to keep it. To get a file of
its own, right-click it in the Scene panel, choose **Export…**, and open the
LAS file. While a part uses a cache, Cirrus refuses to rewrite that cache
(**Rebuild cache**, opening the source with **Recompute normals** or with
**Estimate normals** on a cache without normals, or the rebuild of a changed
source): "Export
or remove its parts first." See [Files and formats](../files.md#parts-part).

## Cloning a cloud

**Clone** (right-click a row in the Scene panel, or the Edit menu, with one
cloud selected) adds a cloud named `name copy` with the same points, edits,
classes, transform and view settings. The original cloud does not change.
Measurements stay on the original. Like a split, a clone shares the cache, is
saved only in the scene, and Ctrl Z removes it. Cloning a part keeps only the
part's points.

## Deleting is reversible

Delete never removes points from the cache or the source. The points move into
a new class in the **Deleted** group of the Classes panel, named after the
tool, for example "Deleted — Lasso #1". Deleted classes are hidden and left
out of exports by default.

To bring points back, right-click the deleted layer in the Classes panel and
choose **Restore to source class**, or use **Restore all deleted** (Classes
menu, or the Classify group on the rail). See [Classify](classify.md).
