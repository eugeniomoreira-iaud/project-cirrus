# Section

![The Section tool's options bar](../images/section_options_bar.png)

A section shows only a thin slab of the clouds: a **plan** (a horizontal
slice, for example at 1.10 m above the floor) or an **elevation** (a vertical
slice along a wall). Press **S** to open the tool. It sits in the Clip group
next to Clip box; Shift C cycles between them.

## Cutting a section

- **Horizontal:** click a point. The slab is cut at that height.
- **Vertical:** click the start and the end of the section line. The slab runs
  along that line; **Flip** chooses which side the view looks from.

Set **Thickness** in the options bar (0.05 m by default; the smallest allowed
is 0.001 m). Drag the arrow handle on the slab to move it along its normal.
Esc drops a first click that is waiting for its second.

The slab covers every open cloud, shown or not, plus 1 m around them. With no
cloud open nothing is clipped.

Only one section is applied at a time. While one is applied and **New
section** is not pressed, a click in the viewport re-places it instead of
creating another. Press **New section** to make a second one.

**Show** chooses the look: **Slab only** hides everything else, **Slab +
context dimmed** draws the rest of the cloud at 25 % brightness. Dimmed points
cannot be clicked, so measures snap only to the cut. Show is not saved with the
scene.

## Series

Tick **Series**, set the **Step** (0.50 m by default) and the **Count** (5),
then click: Nebula creates that many sections, each one step further along the
normal from the first, named Section 1, Section 2 and so on. Use it for a
set of plans every 0.5 m.

## Fit lines

With a section applied, the Inspector's Section header has **Tolerance**
(0.010 m) and **Min length** (0.200 m) and a **Fit lines** button. Fit lines
extracts every point in the slab from the full-detail cloud, then fits straight
lines to them: a line is a run of at least Min length whose points lie within
Tolerance of it. The point count then replaces the dash in
[Results](../results.md). Changing the slab clears its lines.

Fitted lines draw in the Section tool only, in the guide colour. Click a line
to remove it, for example a stray one. Fit lines waits while a shown cloud is
still applying an edit.

A DXF drawing carries a `CRS: EPSG:<code>` comment when the scene has an
[EPSG code](../registration/georeference.md#epsg), and so does the report.

Lines are measured in the section's 2D frame: in a plan u is world X and v is
world Y; in a vertical section u is the distance along the section line from
its start and v is world Z. The Inspector and the
report state the frame.

## PNG and the world file

A section can also leave as a picture: **Export section** with **Orthophoto,
one per** ticked writes `<name>.png` and `<name>.pgw`, and
[Export orthophoto](export.md#export-orthophoto) renders a section view on its
own. In a vertical section the frame runs left to right as you see it from the
view side, so the image is not mirrored and its world file has a positive
pixel width. A vertical section saved with fitted lines before this change
shows them mirrored until you fit again.

## Look along section

While a section is applied the Inspector shows a **Section** header such as
"Section 2 · vertical · 0.050 m · —" with a **Look along section** button. It
turns the camera to face the slab in an orthographic view. The same command is
in a section's right-click menu in [Results](../results.md).

The slab only clips what you see. Selections, filters and registration ignore
it. Sections are saved with the scene, and changing them is not an undo step
(the scene is marked as changed).
