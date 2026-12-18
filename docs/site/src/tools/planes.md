# Plane detection

![The Detect planes dialog](../images/detect_planes_dialog.png)

**Analyse > Detect planes…** finds the flat surfaces of one cloud, such as
walls, floors and ceilings, and lists them in [Results](../results.md). Use it
to see the planes of a room scan, to select a wall without a lasso, or to
check how many planes a scan holds.

## The dialog

It stays open after a run. Esc closes it. The command works on the selected
cloud; planes spanning two scans are found once per scan.

| Field | Default | Meaning |
|---|---|---|
| Min area | 1.00 m² | The smallest connected patch that counts as a plane |
| Max distance | 0.010 m | How far a point may sit from a plane and still belong to it |
| Normal tolerance | 10° | How far a point's surface direction may differ from the plane's |

**Applies to** chooses the points searched:

| Applies to | What is searched |
|---|---|
| Visible part | The nodes loaded now; a preview that depends on what is on screen |
| Selection | The cloud's pending selection (it must be complete) |
| Clip box | The points kept by the cloud's clip box and the scene clip box |

Visible part and Clip box ignore class visibility, as
[Cloud-to-cloud distance](distance.md) does, so hidden noise classes can seed
planes. Detection reads a sample of the points, with normals from the cloud
when it has them and from the neighbours otherwise. The area of a plane is the
area of its connected patch, not of its hull, so a plane with a window cut out
reports less than its outline.

## Results

A finished run adds a row, for example `Planes · Scan 3 · Visible part`, with
the number of planes found. Select the row to show one row per plane
beneath it, each as `Plane 1 · 12.40 m² · tilt 0.3°, azimuth` with its RMS
distance below. Tilt runs from 0° (level) to 90° (vertical). Azimuth is
omitted for planes within 1° of level.

- **Outlines:** while the run or one of its planes is selected in Results,
  each plane is outlined in the viewport. They disappear when another row is
  selected.
- **Select a plane:** click its row, or click its outline in the Navigate
  tool. The plane's points become the pending selection, ready for Delete,
  Assign to a class or [Flatness and verticality](flatness.md).
- **Export report…:** right-click the run. The report lists every plane with
  area, tilt, azimuth, RMS, inliers and centre, and the timings.

A run shows its planes as found: if you move the cloud later the outlines
follow it, but the row's angles stay as detected until you run again. The run
is saved with the scene. There is no preview while the run works, only a
progress bar; one detection runs at a time.

[Find clutter](clutter.md) uses a Planes run to find the points that are not on the planes.
