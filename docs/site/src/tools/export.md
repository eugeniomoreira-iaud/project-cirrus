# Export

Export writes new LAS or LAZ files with your edits, classes and transforms
applied. The source files and the cache are not changed.

## Export LAS/LAZ (Ctrl E)

![The Export LAS/LAZ dialog](../images/export_dialog.png)

1. Choose **File > Export LAS/LAZ…** (Ctrl E) or the Export group on the rail.
2. Under **Clouds**, tick the clouds to export. Visible clouds start ticked.
3. Under **Files**, choose **One per cloud** or **Merged** (one file for all).
4. Under **Format**, choose **LAS 1.4 PDRF 7 (RGB)** to keep colour, or
   **LAS 1.4 PDRF 6** without colour. Tick **LAZ (compressed)** for smaller
   files.
   Under **Scalar fields**, tick the fields to write as LAS extra bytes (see
   [Scalar fields](#scalar-fields)).
5. Under **Classes to include**, tick the classes to write. These are the same
   switches as the export icons in the Classes panel. Deleted layers are left
   out unless you tick them.
6. Leave **Processing report** ticked to write a report next to each file.
7. Under **Folder**, click **Choose…**. The default is the saved scene's
   folder.
8. Click **Export N files**. The footer shows an upper estimate of the size
   for LAS.

The export runs in the background; follow and cancel it from the jobs button
in the status line. Cirrus never overwrites a file: if a file of the same name
exists in the folder, choose another folder.

### What is written

- Every point at full resolution whose class is ticked, with the cloud's
  transform (move, rotation, scale and registration) applied.
- X, Y, Z, intensity, RGB (PDRF 7 only) and classification. Points without
  intensity or colour get 0. Normals are not exported.
- Each ticked scalar field is an extra-bytes attribute (32-bit float) named
  after the field; see [Scalar fields](#scalar-fields).
- Deleted points, when you include them, carry the LAS **withheld** flag and
  the class they would have without the deletion.
- Coordinates keep the precision of the cache, with an offset at the first
  cloud's origin. The report records the scale and offset.

### Scalar fields

The **Scalar fields** list shows one row per field of the clouds chosen under
**Clouds**, with a checkbox. A field that is in only some of the clouds says
"in 2 of 3 clouds"; points without a value, and the clouds without it, carry
NaN, declared as the no-data value. **All** and **None** tick or clear every
row. New fields start ticked; the ticks last for the session, and a name that
no longer exists is dropped.

The list joins two kinds of field, and you do not need to tell them apart:

- **Run fields**: the whole-cloud scalar fields saved by a run, such as a
  cloud-to-cloud distance.
- **Stored fields**: the extra attributes kept inside the cache, such as the
  **Source** field and the fields of a [merged](merge.md) cloud, or the extra
  bytes of a LAS that was converted. Each value follows its point, in a part of
  a cloud, in a cloud with a transform and in a cloud with deleted points.

When both kinds have the same name, one field is written and its values come
from the run field, the newer of the two.

A field that cannot export is greyed with the reason: **not current**,
**preview only** or **file missing**. LAS limits an attribute name to 32 bytes.
A longer name is cut, and two names that become equal after the cut get " 2",
" 3". When a name was cut or numbered, hover its row to see the name that is written.

The [processing report](#processing-report) lists each written field and where
it came from (a run, or "stored in the cache"), and the fields skipped.

File names are the cloud name (one per cloud) or the scene name (merged),
with `.las` or `.laz`.

What the export does **not** filter: class visibility (the eye), the clip box,
and cloud visibility. Only the class export switches and the cloud ticks
decide what is written. Delete points you do not want.

## Export section

![The Export section dialog](../images/export_section_dialog.png)

**File > Export section…** (also in a section's right-click menu in
[Results](../results.md) and in the Export group on the rail) writes each
selected section, or the applied one, as a DXF R12 drawing.

1. Under **DXF**, tick **Points, one per** (a spacing, 0.010 m by default)
   and/or **Fitted lines**.
2. Tick **Orthophoto, one per** (2.0 mm/px by default) to also write each
   section as a PNG with a world file, as in
   [Export orthophoto](#export-orthophoto).
3. Under **Folder**, click **Choose…**.
4. Click **Export N sections**.

Per section it writes `<name>.dxf` and a `<name>-report` folder with
`report.md`, `lines.csv` and the residual chart as SVG. The drawing is in the
section's 2D frame; the report records the frame, plane, thickness, point
count, timings and a table of the lines. A section not yet fitted is fitted
first. Cirrus never overwrites: if a name exists in the folder the dialog says
so. With an EPSG code set, the DXF has a `CRS: EPSG:<code>` comment and the
report a `CRS` line.

## Export orthophoto

![The Export orthophoto dialog](../images/export_ortho_dialog.png)

**File > Export orthophoto…** (also in the Export group on the rail) renders
the visible clouds as a georeferenced PNG, flat as seen from above or along a
section.

1. Under **View**, choose **Top plan**, or **Section** and pick one. A section
   view shows **Section depth**: **Slab only**, or **Beyond the plane** for
   everything behind the slab (a facade).
2. Under **Area**, choose **Visible extent** or **Current view**. The size in
   metres is shown beside it.
3. Set **Resolution** in mm/px. The line below shows the image size, the number
   of files and an estimate of the size.
4. Under **Gaps**, set how many pixels of empty space to fill from the nearest
   points. Pixels still empty stay white.
5. Tick **Split into tiles of 8192 px** for several files. Above 200 Mpx the
   image is always split.
6. Under **File**, click **Choose…**, then **Export orthophoto**.

Next to `<name>.png` Cirrus writes `<name>.pgw`, the world file, so a CAD
program places the image at its true position and scale, and a
`<name>-report` folder with `report.md` and a coverage mask. Points are read
at the level of detail the resolution needs, which can take longer than
loading. With an [EPSG code](../registration/georeference.md#epsg) set, the
report has a `CRS` line; the world file cannot carry it. The viewport shows each tile while it renders; you cannot orbit until
the export ends. Follow and cancel it from the jobs button in the status line.

## Export contours

**File > Export contours…** writes the ground model's contour lines as a DXF.
It needs a ground model: run **Filters > Ground (cloth simulation)…** first.

- **Interval** is the spacing between lines in metres (0.50 by default). Lines
  lie at whole multiples of the interval.
- **Index every** makes every n-th line an index contour (5 by default), drawn
  on its own layer.
- **Range** limits the elevations. **Auto** uses the lowest and highest point
  of the ground model.
- **Show in viewport** draws the lines over the cloud until it is cleared. The
  viewport skips lines above 200,000 vertices and the dialog says so; the DXF
  is still written in full.

The DXF holds 3D polylines in world coordinates, with a CRS comment when the
scene has one. The settings are saved with the scene.

## Processing report

With **Processing report** ticked, each export writes `<file>.report.md` next
to the file. **File > Export processing report…** writes the same report for
the whole scene without exporting points.

The report is a Markdown text file with:

- **Export**: file, format, number of points, coordinate scale and offset,
  classes, and how deleted points were handled;
- **Sources**: for each cloud, its cache, its source files (path, size, date),
  its transform (translation, rotation, pivot, scale in ppm) and its current
  registration;
- **Edits**: a table of every edit (the selection shapes or filter parameters,
  the target class and the number of points);
- **Scalar fields**: the fields written and the ones skipped, with the reason;
- **Citations**: the published methods of any filter used.

It is written to document a deliverable: it states that the source point data
was never modified.
