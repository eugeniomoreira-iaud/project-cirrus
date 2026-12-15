# Georeference

Georeference puts every cloud in the scene into a national coordinate
system, such as ETRS89 / UTM, from control points a surveyor measured on the
ground. It moves all clouds by one rigid transform (a scale too, if you ask),
so their registration to one another is unchanged.

![The Control points panel](../images/control_points_panel.png)

Choose **Tools > Georeference** (Shift R cycles the Register group to it).
The **Control points** panel opens over the viewport and closes when you leave
the tool. It is not kept in the saved layout.

## Control points

One row per target: its name and surveyed X (E), Y (N) and Z. Click **+ Point**
for a row, or **Import CSV…** to append a list. Untick a row to leave it out of
the solve; the trash button removes it.

A CSV has one point per line: a name, then X, Y and Z. A header line is
skipped. Comma, semicolon, tab or spaces separate the fields; with `;` or tab,
a comma inside a number is a decimal comma. Importing twice duplicates the
rows.

```
Name;E;N;H
CP01;512034,112;4381220,905;41,233
CP02;512101,870;4381198,044;40,917
CP03;512066,305;4381260,512;42,008
```

## Picking

Click the target on a cloud. The pick fills the row Cirrus is waiting for
("Click the point for CP04"), or the selected row. Different rows may be
picked on different clouds. Zoom in before you click: the status line states
the pick precision for that zoom. Click a row's number to select it and pick
again.

Three picked rows solve it; four or more are better. The panel shows each
row's **Residual** in millimetres (red when Cirrus suggests checking the
point), the **RMS**, and the tilt and scale the solve implies.

- **Keep vertical** (on) turns the clouds about the vertical axis only.
- **Estimate scale** (off) also fits a scale; TLS clouds are metric, so
  leave it off unless the clouds are not.

## Apply to every cloud

**Apply to N clouds** moves every open cloud, hidden ones included, as one
undo step, and adds a history step **Georeference** to each. **Ctrl Z** puts
all of them back. Apply is disabled until the solve works and while a saved
cloud is not open: the tooltip names it ("Open or relink Scan 9 first").

The georeference record stays after Ctrl Z; its [Results](../results.md) row
then describes a transform the clouds no longer carry. Reopening the tool
solves again.

## EPSG

The **EPSG** field sets the scene's coordinate system as typed, whole numbers
only. It takes effect at once, outside Apply and undo, so data already in
national coordinates can name its code without control points. Cancel does
not revert it.

The code appears in the Results row ("Georeference · 4 points · EPSG:25829"),
as `CRS: EPSG:25829` in section DXF comments, and as a `CRS` line in the
section, orthophoto, registration and georeference reports. World files and
the LAS processing report carry no CRS; set it by hand when you import them in
a GIS.

## Report

Right-click the Georeference row in Results and choose **Export report…**. It
writes `report.md`, `control_points.csv` with the surveyed, picked and residual
values, and the residual chart.
