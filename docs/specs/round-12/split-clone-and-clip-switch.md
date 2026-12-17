# Round 12: split and clone without files, merge, split by class and range, clip box checkboxes

Status: approved on 2026-12-17.

## Why

**Split** today deletes the selected points from their cloud, writes them to
`<name> split 1.las` next to the source, converts that file to a second
`.octree` and opens it. The user waits for a conversion, gets files they did
not ask for, loses normals and extra attributes, and Ctrl Z restores the
original but leaves the new cloud and its files, so the points are duplicated.

A clip box can be removed from the view, but there is no quick way to stop it
clipping while keeping it. The **Active** checkbox exists only inside the Clip
box window, and **Save** turns it back on.

Clouds cannot be merged. **Export LAS/LAZ > Merged** writes one file with the
scalar fields in it, but opening that file does not bring them back as scalar
fields, and nothing records which cloud each point came from.

## Goals

- Split and Clone are immediate and write nothing to disk.
- Several clouds can be merged into one that keeps their scalar fields, with a
  field that says where each point came from.
- A new cloud made this way keeps everything the source shows: colour,
  intensity, normals, extra attributes, classes, edits and scalar fields.
- One Ctrl Z undoes a split or a clone completely.
- Files appear only on **Export**, **Save scene** and **Merge**.
- Each clip box can be switched off and on again without losing it.
- A cloud can be split by class and by the range of a scalar field.

## Non-goals

- Merging without writing a cache (see Merge).
- Keeping normals and extra attributes in exported LAS (unchanged: they are
  still dropped).
- Several boxes clipping the same target at once.
- One switch for all clip boxes.

## Approaches

| Approach | Trade-off |
|---|---|
| A. Keep writing a LAS per split (today) | Nothing to build. Slow, leaves files, loses attributes, broken undo. |
| B. Copy the points into memory (CloudCompare) | Simple mental model. Cirrus streams from the cache on disk, so this needs a second point container in the renderer and every tool; RAM grows with each copy. |
| **C. Share the `.octree`, store which points belong (chosen)** | Instant, no copy of the points. Every reader of a cloud must respect the point mask; the scene format changes. |

## Design

### Parts

A **part** is a cloud that shares the `.octree` of another and owns only some
of its points. It has its own row in the Scene panel, name, visibility, point
size, colour mode, transform, cloud clip box and edit layers. After it is made
it is independent of its source: moving, editing, classifying, restoring or
removing one never changes the other.

A part has a **point mask**: for each node, which record indices belong to it.
Points outside the mask do not exist for that cloud. They are not drawn,
picked, snapped, selected, filtered, analysed, registered, measured, counted
in its bounds or exported, and no Restore command brings them back. The mask
is therefore not an edit layer and not a deletion class that the user can see.
It is excluded always, including by tools that can take in hidden classes, and
it is never disabled the way an edit layer is when its source changes.

Its point count and bounds are those of the mask, everywhere the app shows or
uses them (Scene row, Inspector, Fit, new clip boxes, export estimate,
histograms).

### Split

1. The selected points are deleted from the source cloud, as today, in a
   class named "Split off — *new name*".
2. A part named `<source> split <n>` appears under the source in the same
   folder, holding exactly those points.
3. The part copies the source's edit layers as they were **before** step 1, so
   the new deletion does not hide the part's own points. It starts with the
   source's transform, view settings and cloud clip box, and is selected.

No export job and no conversion run.

### Clone

**Clone** (Scene row menu and Edit menu, one cloud selected) adds a cloud
named `<source> copy` with the same points, edits, classes, transform and view
settings. The source is not changed. Cloning a part clones its mask.

### What the new cloud takes with it

| Item | Split part | Clone |
|---|---|---|
| Edit layers (deletions, classes) | copied, then independent | copied, then independent |
| Scalar fields and the shown field | yes, shared values | yes, shared values |
| Cloud clip box, transform, view settings | copied | copied |
| Measurements | stay on the source | stay on the source |
| Transform history, registration records | start empty | start empty |

A copied deletion layer gets its own new deletion class. Otherwise one row in
the Classes panel would cover two clouds, and restoring or renaming it would
change both.

Scalar field values are per record of the shared cache, so the new cloud reads
the same `.field` file; it is never duplicated on disk. Removing an analysis
run removes its field from every cloud that shows it.

### Undo

Split and Clone are each one step: Undo removes the new cloud (and, for Split,
restores the source's points); Redo brings it back with the same edits.

### Saving

The scene format becomes **version 5**. A cloud entry may carry a mask file,
`<cloud id>.part`, stored in `<scene name>.cirrus-edits/` like layer files.
Versions 1 to 4 open as before. Before the scene is saved the mask lives only
in memory, so closing without saving loses the parts; the unsaved-changes
prompt covers this.

A part exists only in its scene. Opening the `.octree` folder alone shows all
the points of the cache.

### When the cache changes

Record indices mean nothing in another cache. A part must never show the wrong
points or all of them:

- If the mask file is missing or unreadable, or the cache identity differs
  from the saved one, the part does not open. The Scene panel lists it with a
  warning, and saving keeps its entry and file untouched. The check runs
  before the part is shown: today a changed cache still opens and only its
  layers are disabled, which for a part would show every point.
- While a part in the scene uses a cache, **any** conversion that would write
  that cache is refused: "Export or remove its parts first." This covers
  **Rebuild cache**, opening the source with **Recompute normals** or with
  **Estimate normals** on a cache without normals, and the automatic rebuild
  of a changed source.
- **Relink…** on any cloud of a shared cache relinks all of them.

A cache rewritten while no such scene is open (the source changed, or the
cache was deleted and rebuilt) makes its parts fall under the first rule.
`docs/site/src/files.md` today says a cache can be deleted and rebuilt at any
time; it must add that saved parts are lost by doing so.

### Removing and exporting

Removing the source leaves its parts working; the `.octree` stays on disk.
Export treats a part like any cloud. A merged export of a source and its split
part has no duplicate points; with a clone it has, as two clouds were asked
for. To get a standalone file or cache from a part, export it and open the
LAS.

A part's row in the Scene panel carries a small icon with the tooltip "Part of
*source*, saved only in the scene", so it is not mistaken for a cloud with its
own files. Its right-click menu has **Export…**.

### Splitting by class and by scalar field

Both move points from the source into parts, exactly as **Split** does: same
naming, same copied edits and fields, one undo step for the whole action.
Only points that take part in a selection today (visible class, kept by the
clip boxes) are moved; the rest stay in the source.

- **Split by class…** (Classes menu and Scene row menu) lists the classes the
  cloud's points have, with a checkbox each and counts that fill in as they
  are computed. Deletion classes are not listed. It makes one part per ticked
  class, named `<source> <class name>`. At least one class stays unticked, so
  the source is never left empty by this dialog.
- **Split by range of *field*…** (Scene row menu, enabled when the cloud shows
  a scalar field) makes one part from the points whose value lies from **Low**
  to **High**, named `<source> <field> range`. The source keeps the rest,
  including points with no value, so the two clouds are the "inside" and
  "outside" halves. **Clone** first to keep the source whole. It is not a
  button in the Display panel, which already fills the default window.

A class can also be selected without splitting: right-click it in the Classes
panel, **Select points**. That starts a pending selection, so Delete, Assign,
Invert and Split work on it.

### Merge

**Where.** Select two or more clouds in the Scene panel, then **Merge N
clouds…** in the right-click menu or the Edit menu. A folder's right-click menu
has **Merge clouds in folder…**. As in CloudCompare, the result is one cloud
that keeps the scalar fields.

**Dialog.**

```
Merge 3 clouds
Name      [ church merged             ]
Save to   [ D:\scans\church        ] Choose…
[x] Add a "Source" scalar field
    0 station 1 · 1 station 2 · 2 station 3
Fields    12 in all, 4 not in every cloud (no value there)
Colour    station 3 has none: its points are grey
About 42 M points, about 1.3 GB
                              Cancel   Merge
```

The name is filled in from the first cloud and the folder is its folder.
**Source** is ticked by default; values follow the order of the Scene panel.
The **Fields** and **Colour** lines appear only when they apply.

**What is merged.**

- Every point the clouds still have: deleted points are left out; hidden
  classes and clip boxes are ignored, as export ignores clipping.
- Each cloud's transform is applied, so points stay where they are shown.
- Classes as currently assigned.
- Colour, intensity, normals, extra attributes and scalar fields: **all of
  them**, not only those every cloud has. Where a cloud lacks one, the point is
  grey (colour), 0 (intensity), without a normal, or has no value.
- Fields with the same name become one field. Fields that are Not current or
  preview only are left out, as export does, and the dialog lists them.

**Where the fields live.** A `.field` file fits only the cache it was made
for, so merged fields, and **Source**, are stored as extra attributes inside
the new cache. **Display > Scalar** learns to list a cache's extra attributes
as fields, beside the fields an analysis produced. So the merged `.octree`
opened alone still has them. A side effect: extra attributes in any LAS, E57 or
PLY that Cirrus opens appear as fields too, which fixes the lost fields of an
exported and reopened file. Today the field list comes only from the scene's
analysis results.

**Inputs** are taken as they are when Merge starts; later edits do not go in.
If `<name>.octree` already exists in the folder, Merge refuses and the dialog
says so, as export never overwrites.

**Result.** A new `<name>.octree` is written; progress and Cancel are in the
jobs list, with the memory and thread limits of the Open dialog. When it
finishes, the merged cloud is selected, the merged clouds are **hidden, not
removed**, and the status line says "Merged. Originals are hidden · Ctrl Z".
Ctrl Z removes the merged cloud and shows the originals; the cache stays on
disk. Measurements, edit history and registration records stay with the
originals.

With **Source** shown, the legend's note names the values ("0 station 1 ·
1 station 2"), and the Scene row menu offers **Split by source**: one part per
cloud that went in, named after it.

A merged cache has no source file: its list of sources is empty, never the
original scans, or a freshness check could rebuild it from raw files without
transforms or edits. It is the only copy of the merged cloud, so **every**
path that would write over it is refused, not only **Rebuild cache** (disabled):
also opening with **Estimate** or **Recompute normals**. Code that assumes a
cache has a first source (the export report does) must be found and fixed.

**Why a new cache.** The alternative is a cloud that only points at the caches
of the others. It would be instant and write nothing, but every tool in
[Constraints](#constraints) would have to work across several caches and
transforms. A new cache costs time and disk, and every tool works on it
unchanged.

### Clip boxes

Each row in the **Boxes** tab, and each **Unsaved box** row, becomes:

```
[x] Box 1      Scene    eye  edit
[ ] Box 2      Scene    eye  edit
[x] Unsaved    drone    eye  save
```

- The **checkbox** says whether the box clips. It replaces clicking the row to
  apply or remove the box. Only one box clips per owner (the scene, or one
  cloud), as today: ticking a box unticks the other of the same owner.
- The **eye** shows or hides the outline, whether the box is ticked or not, as
  the eye does in the Scene panel. The viewport therefore also draws the
  outlines of unticked saved boxes, which it does not do today.
- **Edit** opens the box in the Clip box window. **Rename** and **Delete**
  move to the row's right-click menu, as on Scene rows. An unsaved box has
  **Save**, and **Remove** in its right-click menu.
- An unticked unsaved box stays listed (today it would disappear). Ticking a
  saved box of the same owner would replace it, so it is first saved under the
  next free name (`Box 2`, …). No box is dropped silently.
- The window's **Active** checkbox and the row checkbox show the same value,
  and **Save** keeps it instead of forcing it on.
- Ticking and unticking are undo steps. No scene format change.

This part does not depend on the rest of the spec and is the first task of the
plan.

## Constraints

- The render, selection and export paths already apply per-cloud edit layers;
  the mask should reach them through the same effective-class path where that
  is enough, with a reserved class that is never visible and never listed.
- Every job that reads points must be checked, not assumed: ground,
  vegetation, flatness, planes, features, C2C, M3C2, registration, thinning,
  section, orthophoto, contours, snapping and bounds. Each needs a test on a
  part that would fail if it read an unmasked point.
- Merge is not glue around today's converter, which opens files and keeps
  only the attributes every input has. It needs a new point source that reads
  an octree with its transform, edit layers, mask and field values applied,
  and a union of attributes.
- Two clouds on one cache decode shared nodes twice. Accepted; revisit if
  memory budgets suffer.

## Acceptance

- Split of 1 M selected points finishes in under 2 s and creates no file.
- Ctrl Z after Split leaves the scene as it was, with the same point counts.
- A part keeps normals and a scalar field through save, close and reopen.
- With the cache rebuilt, a saved part does not open and its `.part` file
  survives the next save.
- A merged export of source and part has the source's original point count.
- Merging three clouds, one with a deletion and two with a field the third
  lacks, gives the sum of the remaining points, one field with no value on the
  third cloud's points, and a Source field with 0, 1 and 2.
- A merged cloud keeps its scalar fields through save, close and reopen.
- Unticking a box shows all points; ticking it clips as before; both states
  survive save and reopen.
- Split by class of two classes makes two parts whose counts, with the
  source's, add up to the original; one Ctrl Z undoes all of it.
- Split by range puts no point with a value outside Low to High, and no point
  without a value, in the part.

## Decisions to check

These were made while writing and can be changed:

1. Split replaces today's LAS-writing behaviour; no option keeps the old one.
2. Clone is included.
3. **Deleting or rebuilding a cache loses its parts.** While a part is open,
   conversions of that cache are refused, not just warned. Outside the app
   nothing can prevent it; export a part you want to keep for good.
4. Measurements stay on the source.
5. Clipping is switched per box, with no "all boxes off" switch.
6. Split by class and by range move the points out of the source; use Clone
   first to keep it whole.
7. Split by class leaves at least one class in the source, under the source's
   name. CloudCompare instead makes one cloud per value.
8. Ticking a saved box auto-saves an unsaved box it would replace.
9. **Merge writes a new cache on disk** and takes about as long as a
   conversion. It is not instant like Split and Clone.
10. Merge hides the originals. CloudCompare removes them.
11. **Merged fields are stored inside the new cache**, which also makes Display
    list extra attributes as fields. The smaller alternative keeps them as
    scene files, lost when the folder is opened without the scene.
12. Merge takes hidden classes and clipped points; Split by class and by range
    leave them behind.

## Order

One plan at a time, in this order: clip box checkboxes; parts (Split, Clone,
Split by class and by range); Merge. Split by source needs parts.

## Left to the plan

How the mask is represented in memory, how field records name two clouds, the
undo operation for adding a cloud, and the order of the reader audit.
