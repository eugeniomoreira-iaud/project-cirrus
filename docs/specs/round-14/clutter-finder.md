# Round 14: find clutter in a room scan

Status: approved on 2026-12-18.

## Why

A room scan holds the room (walls, floor, ceiling) and everything in it
(furniture, boxes, people, plants). For modelling, the second group is noise.
Today the user can detect planes and label them Wall, Floor, Ceiling or Roof,
and can select a plane and assign it to a class, but nothing finds the points
that are *not* on a plane, and nothing tells one object from the next. The
only way to remove furniture is a lasso, object by object.

## Goals

- One command finds the points that are not on the room's structural planes
  and groups them into objects.
- The user can review the objects, keep some as structure (a column, a beam),
  and assign the rest to a class such as "Clutter" in one step.
- The class works as every class does: hide it, select it, delete it, or
  untick it in **Export LAS/LAZ** so the file has no furniture.
- It works on scans too big for memory and never rewrites the cloud.

## Not in scope

- Naming what an object is (chair, table). That needs a learned model.
- Curved or vaulted surfaces. They are not planes, so they would count as
  clutter. Region growing would cover them; it waits until a real scan needs it.
- Doors, windows and openings, room splitting, moving-object removal.
- Making the plane detection itself better. This round uses a Planes run as it is.

## What the user sees

**Analyse > Find clutter…** opens a dialog that stays open and closes with Esc,
like Segment planes. It works on the **Planes** run shown in Results, or else
the last Planes run that found a plane; without one it says "Run Detect planes
first".

| Field | Default | Meaning |
|---|---|---|
| Tolerance | 0.030 m | How far a point may sit from a plane and still count as that plane |
| Plane margin | 0.10 m | How far outside a plane's outline a point may sit and still count as that plane |
| Cluster distance | 0.050 m | Points closer than this belong to the same object |
| Min points | 100 | Objects with fewer points are noise and are left alone |

**Structure planes** lists the run's planes, largest first, each with its
Segment-planes label and a checkbox, all ticked. Untick a plane to treat it as
clutter, for example the top of a table that was detected as a plane. The
labels are those of [Segment planes](../../site/src/tools/segment.md).

**Find** runs the job and fills **Objects**: one row per object, largest
first, with its point count, its height above the floor plane and a checkbox
**Clutter** (ticked). Click a row to frame the object. While the objects are
listed, each is outlined in the viewport by its box, ticked ones solid and
unticked ones dashed.

**Assign** gives the points of the ticked objects to the class **Clutter**
(created when missing, a class of that name is reused, case ignored). It is
one undo step. The status line reads `Assigned 14 objects
(212 k points) to Clutter.`.

**Export report…** writes the parameters, the planes used, the objects (points,
box, height) and the timing.

Points of hidden classes, points in a deletion class and points outside the
clip boxes are not searched, as in Detect planes. Points already assigned to
**Clutter** are searched again like any other.

## How it decides

1. A point is **structure** when it is within *Tolerance* of a ticked plane
   and its projection onto that plane is inside the plane's outline grown by
   *Plane margin*. The outline test matters: a wall's plane extends in theory
   past the wall, and a cabinet in the next room must not be absorbed by it.
2. Every other eligible point is a **candidate**.
3. Candidates are grouped into objects: two candidates closer than *Cluster
   distance* are in the same object. A candidate that touches a plane stays
   separate from the structure it touches, so a chair against a wall is its
   own object, not part of the wall.
4. An object with fewer than *Min points* points is noise: it keeps its class.

## Constraints

- Memory stays bounded by the clutter, not by the cloud: the job streams the
  octree node by node, tests each point against the planes, and keeps only the
  candidate points (as voxel indices) for clustering. A 2B-point scan with 5 %
  clutter must not need the whole cloud in memory.
- The job runs on a worker thread with progress and Cancel, like the other
  Analyse jobs, and does not block the viewport.
- The result is a committed layer with members (a class assignment) plus a
  field file; it is not a re-run operation, so later edits do not re-run it.
- A cloud that moved since the Planes run is refused with "Planes are not
  current: run Detect planes again" (new check: the run's `local_to_world` against the cloud's now).
- Nothing is written next to the cloud except the **Object** field file, which
  the field list already handles.
- Speed target, to be measured and recorded: the plane test and the grouping
  together at least 20 M points/s at 10 M points on the reference desktop. If
  the first measure misses, record it as the other rounds do.

## Acceptance

- A synthetic room (floor, four walls, ceiling) with three boxes and a
  chair-like cluster gives four objects and no point of the room assigned.
- A box standing against a wall is its own object, not part of the wall, and
  the wall's points near it stay structure.
- Unticking a plane in **Structure planes** makes the points of that plane
  candidates; unticking an object keeps it out of the assignment.
- Ctrl Z undoes the assignment in one step; redo restores it. The **Object** field belongs to the run, as every analysis field does, and stays until the run is removed.
- Unticking **Clutter** in **Export LAS/LAZ** leaves exactly those points out.
- Cancel mid-run changes nothing.
- A saved scene keeps the class, the assignment and the field.

## Decisions

1. It builds on the Planes run rather than detecting planes again. The user
   already reviews and corrects planes there, and the two steps stay separate.
2. Objects are reviewed before the assignment, because columns, beams and
   radiators are off the planes yet belong to the structure.
3. The class is a normal class, not a deletion class, so nothing is lost and
   the user decides whether to hide, delete or just not export it.
4. No names for objects: Object 1, Object 2, by size.
5. Noise (objects under Min points) is left alone rather than put in
   Clutter, because a handful of isolated points is as likely a scan artefact
   as furniture.

6. The **Object** field is written when Find finishes, for every object (ticked or
   not), not when Assign runs. The search already reads every point, and the
   field then stays valid when the user changes the ticks; Assign only moves
   points between classes. Ctrl Z therefore leaves the field alone.

## Settled with the owner

- The class is called **Clutter**.
- There is no **Select clutter** command; Assign followed by Delete does it.
