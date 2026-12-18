# Find clutter

![The Find clutter dialog](../images/clutter_dialog.png)

**Analyse > Find clutter…** finds the points of a room scan that are not on
the room's walls, floor or ceiling, groups them into objects, and lets you
give the ones you choose to a class called **Clutter**. Use it to take
furniture, boxes, people and plants out of a scan before modelling. Nothing is
deleted: Clutter is a normal class, so you can hide it, select it, delete it,
or leave it out of an export.

Run [Detect planes](planes.md) first. The command works on the Planes run
shown in [Results](../results.md), or else the last Planes run that found a
plane, and says "Run Detect planes first" when there is none. If you moved the
cloud after that run it says "Planes are not current: run Detect planes again".

## The dialog

It stays open and Esc closes it, like [Segment planes](segment.md).

| Field | Default | Meaning |
|---|---|---|
| Tolerance | 0.030 m | How far a point may sit from a plane and still count as that plane |
| Plane margin | 0.10 m | How far outside a plane's outline a point may sit and still count as that plane |
| Cluster distance | 0.050 m | Points closer than this belong to the same object |
| Min points | 100 | Objects with fewer points are noise and are left alone |

**Structure planes** lists the planes of the run, largest first, each with its
Segment planes label (Wall, Floor, Ceiling, Roof) and a checkbox, all ticked.
Untick a plane to treat its points as clutter, for example the top of a table
that was detected as a plane.

**Find** runs the search with a progress bar and **Cancel**. Cancelling
changes nothing.

## How a point is judged

1. A point is **structure** when it is within *Tolerance* of a ticked plane
   and its position on that plane is inside the plane's outline grown by
   *Plane margin*. The outline test matters: a wall's plane reaches past the
   wall in theory, and a cabinet in the next room must not be absorbed by it.
   The outline is the plane's rectangle in its own axes, so an L-shaped plane
   counts a little of its notch as structure.
2. Every other point is a **candidate**.
3. Candidates are joined into objects by a grid of cells of *Cluster
   distance*. Points in the same or neighbouring cells join, so two points up
   to about 2 × √3 × the distance apart (0.17 m at the default) can end up in
   one object; the check is not an exact distance. A box that touches a wall
   is its own object: the wall's points within *Tolerance* stay structure.
4. An object with fewer than *Min points* points is noise and keeps its class.

Points of hidden classes, points in a deletion class and points outside the
cloud's or the scene's clip box are not searched. Points already in Clutter are searched again.
The search reads the cloud node by node and keeps only the candidates, so
memory depends on the clutter, not on the size of the cloud.

## Review, then assign

**Objects** lists one row per object, largest first: `Object 1 · 245 points ·
0.25 m`, the number of points and the object's height above the lowest level
plane among the ticked ones. Click a row to frame the object. While the list is
shown each object is outlined in the viewport by its box, solid when ticked and
dashed when not.

Every object has a **Clutter** checkbox, ticked. Untick what belongs to the
room: a column, a beam, a radiator are off the planes but are structure.
**Assign** then gives the points of the ticked objects to the class **Clutter**.

- The class is created when missing. A class with that name is reused, case
  ignored.
- The status line reads `Assigned 14 objects (212 k points) to Clutter.`.
- It is one undo step: **Ctrl Z** undoes it, **Ctrl Shift Z** restores it.
- Assign refuses with "find clutter again" if the cloud moved, closed, or any
  edit or layer change happened since the search, because the objects would no
  longer match the points. After Assign and Undo the edit count has changed,
  so run **Find** again before assigning once more.

## The Object field

**Find** writes a scalar field **Object**: the object number (1, 2, …, by
size) for the points of every object found, ticked or not, and no value for
every other point. Assign does not change it, so unticking an object does not
remove its number. Colour the
cloud by it in the Display popover to see the objects. The field belongs to the
run, like every analysis field: it is saved with the scene, stays until you
remove the run, and **Ctrl Z does not remove it**.

## Hide, delete or export without it

Clutter works as any class does ([Classify](classify.md)): untick it in the
Classes panel to hide it, select it and press Delete, or untick **Clutter** in
**Export LAS/LAZ** so the file has no furniture. There is no "Select clutter"
command; Assign followed by Delete does the same.

## Results and report

A finished search adds a row, for example `Clutter · Scan 3`, with the number
of objects. Right-click it for **Export report…**: the parameters, the planes
used, the objects (points, box, height) and the timing. The run and the class
assignment are saved with the scene.

## Limits

- **Flat-to-wall furniture:** a cabinet against a wall is its own object, but
  the layers of it within *Tolerance* of the wall count as wall.
- **Columns, beams and radiators** are clutter until you untick them in the
  Objects list.
- **Curved or vaulted surfaces** are not planes, so they are clutter. Detect
  planes finds only flat surfaces.
- **No names:** objects are Object 1, Object 2 and so on, by size. The tool does
  not tell a chair from a table.
- It uses the Planes run as it is. If a wall was missed there, it is clutter
  here; fix the planes first.
