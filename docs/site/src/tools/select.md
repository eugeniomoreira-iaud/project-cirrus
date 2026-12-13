# Select: lasso and plane

The Select group picks points so you can delete or classify them. Both tools
need exactly one selected cloud.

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

The options bar sets what a new lasso does:

- **Replace** starts a new selection;
- **Add (Shift)** adds to it; holding Shift while drawing does the same;
- **Subtract (Alt)** removes from it; holding Alt while drawing does the same;
- **Invert** (Ctrl I) swaps selected and unselected points.

Combine several lassos from different viewpoints to cut a precise shape.

## Plane (P)

![The Plane tool and its options](../images/plane_tool.png)

The Plane tool selects a slab of points around a plane: a wall, a floor or a
façade.

1. Select the cloud and press **P**.
2. Click three points on the surface, not in a line. The options bar counts
   "N of 3 points".
3. Set **Thickness ±**: the distance on each side of the plane, in source
   units. The default is 0.01. The selection updates as you change it.

Hold Shift or Alt on the third click to add to or subtract from the current
selection. A fourth click starts a new plane. The plane has no edges; use the
[clip box](clip.md) to limit it.

## The pending selection

Selected points are highlighted and counted in the status line. The selection
is pending: nothing has changed yet, and it survives orbiting and switching
tools. While it is still being computed the count reads "≥ N selected".

A floating bar over the viewport offers what to do with it:

| Button | Key | Effect |
|---|---|---|
| Delete | Del | Moves the points into a new deleted layer |
| Assign to *last class* | Enter | Puts the points into the last class you used |
| Assign to ▾ | | Puts the points into a class you choose |
| New class… | | Creates a class and assigns the points to it |
| Clear | Esc | Drops the selection |

The Select menu also has **Select all** (Ctrl A) and **Invert selection**
(Ctrl I). While a selection is pending, Ctrl Z removes its last shape.

## Deleting is reversible

Delete never removes points from the cache or the source. The points move into
a new class in the **Deleted** group of the Classes panel, named after the
tool, for example "Deleted — Lasso #1". Deleted classes are hidden and left
out of exports by default.

To bring points back, right-click the deleted layer in the Classes panel and
choose **Restore to source class**, or use **Restore all deleted** (Classes
menu, or the Classify group on the rail). See [Classify](classify.md).
