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
pending selection: lasso, plane, a filter's result or the points of
[a class](classify.md#selecting-the-points-of-a-class). To split without
selecting first, see [By class](#by-class) and [By range](#by-range).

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

A part exists only in its scene: save the scene to keep it. While new parts are
still opening, saving is refused with "Wait for the split to finish". To get a
file of its own, right-click it in the Scene panel, choose **Export…**, and
open the LAS file. While a part uses a cache, Cirrus refuses to rewrite that cache
(**Rebuild cache**, opening the source with **Recompute normals** or with
**Estimate normals** on a cache without normals, or the rebuild of a changed
source): "Export
or remove its parts first." See [Files and formats](../files.md#parts-part).

### By class

**Split by class** moves each class you tick into a part of its own.

1. Right-click the cloud in the Scene panel and choose **Split by class…**, or
   select one cloud and use Classes > Split by class….
2. The dialog lists the classes of the shown points, each with its point count.
   The counts fill in while "Counting points…" shows.
3. Tick the classes to move out, leaving at least one unticked, and click
   **Split**.

Each part is named after the cloud and the class, for example `name Ground`,
with a number added when the name is taken. One Ctrl Z removes all the parts of
that split and restores their points.

### By range

**Split by range** moves the points whose value of a scalar field lies from
**Low** to **High**, both included, into one part.

1. Show the field on the cloud: choose **Display > Scalar** in the viewport bar
   and pick it under **Field**.
2. Right-click the cloud in the Scene panel and choose **Split by range of
   *field*…**.
3. **Low** and **High** start at the range the field is shown with. Change them
   and click **Split**.

The part is named `name field range`. The dialog stays open with a message when
no point qualifies ("No shown point lies in the range") or when the cloud
changed while it ran ("The cloud changed; split again."). Low above High
disables **Split**.

The menu entry appears only when the cloud shows a field. It needs a field saved
to a file: it is disabled for Height above ground and for a preview of a run,
and for a field stored in the cache (such as a merged cloud's **Source**) with
"Only a field saved to a file can split a cloud".

### By source

**Split by source** takes a [merged cloud](merge.md) apart again: one part for
each cloud it was merged from.

1. Right-click the merged cloud in the Scene panel and choose **Split by
   source**. The entry appears only for a cloud with a Source field.
2. Each part is named after its input, for example `station 1`, with a number
   added when the name is taken, and holds the points with that Source value.

There is no dialog. Like the other splits, it is disabled with "Clear the
selection first" or "Wait for running edits", leaves points of hidden classes,
clipped points and deleted points in the merged cloud, and is one Ctrl Z step.
The merged cloud keeps the points whose Source value has no name in its list.

### What stays in the source

Splitting by class, range or source leaves these points where they are:

- points of hidden classes and points outside a clip box;
- deleted points, even while their deleted class is shown;
- by class, the points of unticked classes;
- by range, the points outside Low to High and the points with no value;
- by source, the points with no Source value.

The points that move are deleted from the source, those of each part in its own
"Split off — *part name*" class, and each part starts as a part from **Split**
does (see above). **Cancel** or Esc closes either dialog without splitting.

Clear a pending selection first: otherwise the menu entry is disabled with
"Clear the selection first". While edits run it is disabled with "Wait for
running edits".

To keep the cloud whole, [Clone](#cloning-a-cloud) it first and split the
clone.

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
