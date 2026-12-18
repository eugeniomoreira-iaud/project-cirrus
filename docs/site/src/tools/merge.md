# Merge

Merge turns two or more clouds into one new cache. The new cloud keeps the
attributes and scalar fields of all of them, and can record which cloud each
point came from.

## Merge clouds…

1. Select two or more clouds in the Scene panel, then choose **Edit > Merge
   clouds…**, or right-click one of the selected rows and choose **Merge N
   clouds…**. To merge a whole folder, right-click the folder and choose **Merge
   clouds in folder…**.
2. In the dialog, check the name and the folder, tick or untick the Source
   field, and click **Merge**.

The command is disabled with "Select two or more clouds" until at least two
clouds are open and selected, with "Wait for running edits" while an edit or
filter still runs, and with "A merge is running" while another merge runs. Clouds
that are not open yet are left out.

### The dialog

- **Name**: the name of the new cache. It starts as the name of the first cloud.
  A name that is not a valid folder name shows "*name* is not a valid name".
- **Save to**: the folder of the new cache, which starts as the folder of the
  first cloud's cache. Click **Choose…** to pick another.
- **Add a "Source" scalar field**: ticked by default. The numbered list of the
  clouds below it, for example `0 station 1 · 1 station 2`, tells which number
  stands for which cloud.
- **Fields**: how many scalar fields the new cloud will carry, for example "3
  in all, 1 not in every cloud (no value there)". Hover it to see the fields
  that are left out. A field that is not current, or is only a preview, is left
  out as an [export](export.md) leaves it out.
- **Colour**: shown only when a cloud has no colour, for example "station 3 has
  none: its points are grey".
- A cloud with every point deleted is listed, for example "station 3: every
  point is deleted, nothing is taken from there." It adds no points but still
  has a number in the Source list. If no cloud has a point left, **Merge** is
  disabled with "Nothing to merge".
- The footer gives an upper estimate such as "About 42 M points, about 1.3 GB".

Nebula never writes over anything. If `<name>.octree` or `<name>.octree.partial`
already exists in the folder, **Merge** is disabled and the dialog says "*file*
already exists there. Choose another name or folder."

## What is merged

Every point a cloud still has, at full resolution:

- Deleted points are out. Points of hidden classes and points outside a clip
  box are in: Merge ignores class visibility and clip boxes. Delete what you do
  not want first.
- Each cloud's transform (move, rotation, scale and registration) is applied to
  the positions and the normals, so the merged cloud starts with no transform.
- A cloud's edits that move points between classes are applied: the merged cache
  stores the classes as they show.
- Attributes are the union of the clouds'. A point from a cloud that lacks one
  gets a neutral value: grey for colour, 0 for intensity and class, zero for a
  normal.

Merging a part gives only the part's points. Merging a clone with its source
duplicates the points, as you asked.

The merge waits for running edits to finish ("Merge waiting for edits") and runs
in the background as the job "Merge clouds", with the memory and thread limits
of the other conversions. Follow it, and cancel it, from the jobs button in the
status line. A cancelled or failed merge leaves no `.octree` and no `.partial`
folder behind. If the clouds lie so far apart that their positions do not fit
the cache, it fails with "The clouds are too far apart to merge".

## Fields and Source

Scalar fields with one name become one field. A point from a cloud that has no
value for a field carries no value there, and shows grey.

**Source** is a field that holds, for each point, the number of the cloud it came
from, counting from 0 in the order of the dialog's list. If a cloud already has a
field called Source, the new one is called Source 2, then Source 3.

Show a merged field the way you show any scalar field: **Display > Scalar** in
the viewport bar, then pick it under **Field**. The legend names the field and,
for Source, adds a note such as "0 station 1 · 1 station 2". A merged field has
no unit.

### Where fields live

A field of a merged cloud is stored in the cache itself, as an extra attribute of
every point, not in a `.field` file of the scene. It travels with the cache and
needs no file in the scene's edits folder. Display lists the stored fields of any
cache this way, including the extra bytes of a converted LAS or LAZ file.

Because a stored field has no `.field` file, **Split by range** does not work with
it: the entry says "Only a field saved to a file can split a cloud". To cut a
merged cloud by cloud of origin, use [Split by source](select.md#by-source).

## The new cloud and the originals

When the merge finishes, the new cloud opens next to the first original and is
selected. The originals are **hidden**, not removed. The status line says
"Merged. Originals are hidden · Ctrl Z". A cloud that was already hidden stays as
it was.

Ctrl Z removes the merged cloud and shows the originals again as one undo step;
Ctrl Y (or Ctrl Shift Z) brings the merged cloud back and hides them. The cache
stays on disk either way.

If the scene was replaced while the merge ran, the cache is still written but the
cloud is not added: the status line says "Merged to *path*, but the scene
changed: the cloud was not added."

## A merged cloud has no source file

A merged cache records no source file: it is the only copy of its points. Nebula
therefore never rebuilds or rewrites it. **Rebuild cache** is disabled for it, with
the hint "Rebuild disabled: this cache records no source file." Opening it with
**Recompute normals** on just opens it as it is. Nebula refuses only a conversion
that would write over it, for example opening a source file whose cache path is
the merged cache: that fails with "*path* is a merged cloud with no source file.
Export it first." The cache is protected whether or not it is open in the scene.

To keep the points in another form, [export](export.md) them to LAS or LAZ. The
export keeps position, colour, intensity and class, and writes the stored fields
(Source and the merged fields) you tick under **Scalar fields**. Keep the merged
`.octree` folder: it is still the only copy of the cloud.

Save the scene to remember the merged cloud, which a scene stores like any other
cache. See [Files and formats](../files.md#point-cloud-caches-octree).
