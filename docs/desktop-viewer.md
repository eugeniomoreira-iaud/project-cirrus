# Cirrus desktop viewer

## Starting the viewer

Build the release executable once (see the README), then double-click
`target\release\cirrus-app.exe` in Explorer. The release build opens no console
window; if it cannot start, it shows an error dialog. For development,
`cargo run --release -p cirrus-app` runs the same program from a terminal.

The viewer needs a GPU with Vulkan or Direct3D 12 support. It has not yet been
accepted on real GPU hardware (see [round-02-acceptance.md](round-02-acceptance.md)).

## Opening clouds

Use the folder icon in the title bar (or Ctrl+O), or drop files onto the window.

- **Open cloud...** accepts LAS, LAZ, E57, PLY, or an octree's `metadata.json`.
- **Open .octree folder...** opens an existing cache directly.

A source file is first converted into an `.octree` cache, written next to the
source as `<name>.octree`. Later opens reuse the cache and are fast. Each input
becomes a separate cloud in the Scene panel. If the destination is not writable,
the status bar offers **Choose destination...** to pick another folder.

The **Conversion** section of the Properties panel sets the memory budget (GiB,
default 8) and thread count (default 4) for future conversions. Conversion runs
in the background; the X (Cancel opening) button on its row in the Scene panel
cancels it.
Opening, detail loading and errors are reported in the status bar, which also
shows drawn points and CPU/GPU cache use.

In the Scene panel, the eye icon shows or hides a cloud, a click selects it, and
a double-click fits the view to it. Right-click offers Fit, Close and Rebuild
cache. Close waits for the renderer to release the cloud.

## Navigating

The mouse works while the pointer is over the viewport.

| Action | Control |
| --- | --- |
| Orbit | Left drag |
| Pan | Middle drag |
| Zoom | Mouse wheel |

A drag that starts in the viewport continues even if the pointer leaves it.
The view cube (top right) snaps to a face when you click it. The floating bar at
the bottom of the viewport has Fit all, the Perspective/Orthographic switch,
the eye-dome lighting (EDL) toggle and the color mode menu.

| Shortcut | Action |
| --- | --- |
| Ctrl+O | Open cloud |
| Ctrl+S / Ctrl+Shift+S | Save scene / Save scene as |
| Ctrl+Z | Undo |
| Ctrl+Y or Ctrl+Shift+Z | Redo |
| F / Shift+F | Fit selected cloud / fit all |
| 1 / 3 / 7 | Front / side / top view |
| 5 | Toggle perspective and orthographic |
| E | Toggle EDL |
| M | Measure tool |
| Esc | Cancel the current edit or measurement, then return to Select |

Shortcuts do not fire while a text or number field has focus.

## Display

In the Properties panel, **Display** sets the color mode (RGB, Intensity,
Elevation, or a Uniform color), the point size (1 to 20 physical pixels) and EDL
strength and radius. EDL darkens depth edges so clouds without color read as
surfaces. EDL settings apply to the whole viewport; color and point size apply to
the selected cloud. A mode the cloud cannot supply (no RGB, no intensity, or an
all-zero RGB range) is disabled with an explanation.

## Tools

The rail on the left selects exactly one tool. The active tool decides what a
left-click does in the viewport.

- **Select** (default): navigation only.
- **Transform**: edit Move, Rotate (degrees, XYZ), Pivot and Scale of the selected
  cloud in the Transform section. Reset transform restores the original
  placement.
- **Clip box**: tick Clip, then edit Min and Max, and choose whether to keep the
  region Inside or Outside. Values are in the cloud's own source coordinates.
  Reset clip removes it.
- **Inspect**: click a displayed point to read its attributes in the card at the
  bottom left of the viewport.
- **Measure**: click two displayed points. The Measurements section lists each
  distance and its X/Y/Z differences, in source units. Select an entry to
  highlight it; the bin icon deletes it. Esc drops a pending first point.

Picking (Inspect and Measure) only finds points that are currently loaded and
drawn. In a coarse view it can miss detail that would load after zooming in, so
zoom in and let loading settle before measuring precisely.

Clipping and transforms only change what is shown. They do not delete or move
points in the files. Transform and clip edits can be undone and redone (Ctrl+Z, Ctrl+Y). Display
settings such as color and point size are not part of the undo history.

## Registration

Registration moves one cloud onto another. Open at least two clouds, then choose
**Register** (key `R`, the last tool on the rail; it is disabled with fewer than
two clouds). The Register panel takes the Inspector's place, and the options bar
shows five steps: Clouds, Pairs, Region (optional), Refine and Review. Click a
step you have already reached to go back to it; later inputs are kept. While the
tool is active only the two clouds of the pair are drawn. `Esc` cancels a pick in
progress, or leaves the tool; `R` returns to the same session.

1. **Clouds.** Reference is the scene's fixed cloud and never moves. Align is the
   cloud to move and To is the cloud to align it to. Aligned clouds show a tick in
   every list, and To lists the reference first, then the aligned clouds.
2. **Pairs.** Click a point on the target, then the same feature on the moving
   cloud (either order). Three pairs solve; four or more are better. Each row
   shows the pair's error, and "Check this pair" flags one that looks wrong.
   Select a row and press `Del` to remove its pair. **Preview** moves the moving
   cloud to the pair result so later picks happen on overlapping clouds. "Keep
   vertical axis" forbids tilt, and "Estimate scale" lets the pairs set a scale.
   The Show control at the top of the viewport picks Both, Target or Moving, and
   `Tab` cycles them. Each mode keeps its own camera, and Tint colours the two
   clouds so they can be told apart.
3. **Region (optional).** A left drag draws a lasso on the target; the pending
   selection, and optionally the target's clip box, limit the refine to the part
   the two clouds share. Skip uses the whole clouds.
4. **Refine.** **Run** starts a multi-level ICP in the background, with a progress
   line, a live convergence plot and **Cancel**. Advanced holds its parameters.
   **Skip refine** goes straight to Review with the pair result.
5. **Review.** The Pairs and Refined columns list the score, RMSE, overlap, pair
   RMSE and scale; hover a label for its definition. The refinement is never
   allowed to be worse than the pairs: if it made the fit worse, or moved the
   pairs more than their pick precision, Review says so, greys the Refined
   column and uses the pair result. **Show** picks which result the viewport
   draws and Apply uses. **Colour by residual** colours the moving cloud by its
   distance to the target surface (a ramp from −limit to +limit, with a legend at
   the bottom left of the viewport and grey for points with no target surface within the score cut).
   **Charts…** opens the Registration charts window (Convergence, Overlap,
   Residuals, Pairs and, when scale was estimated, Scale). **Export report…**
   writes a report folder (`report.md`, the charts as SVG and the tables as CSV)
   before you apply. **Discard** drops the session; **Apply to <cloud>** moves the
   cloud as one undo step and stores the registration with the scene. `Ctrl+Z`
   undoes it.

If you change the pairs, region, options or visible points after Refine, Review
says the refinement is out of date; run Refine again. After Apply, the moved
cloud's Inspector shows a Registration section: "Aligned to <target>", the date,
the score and the scale, a note if the cloud or its target moved since, and an
**Export report…** link.

## Scenes

A scene stores which clouds are open, their view settings, transforms, clip
boxes, measurements and the camera. It stores references to the `.octree`
caches, not the points themselves, so saving a scene does not export any point
data.

- **Save scene** (Ctrl+S) writes a `.cirrus-scene` file; **Save scene as**
  (Ctrl+Shift+S) picks a new file.
- **Open scene...** (in the open menu) replaces the current scene.
- The title bar shows the scene name with `*` when it has unsaved changes.
  Closing the window or opening another scene then asks to Save, Discard or
  Cancel.
- If a referenced cache has moved, its row shows a broken-link icon. Right-click
  it and choose **Relink...** to select the moved `.octree` folder, or
  **Remove from scene** (which also removes its measurements). A cloud whose
  source changed since a measurement was taken keeps that measurement
  unavailable.

## Known limits

- Deleting points and exporting points or edited clouds are planned for Round 03.
- Round 02 acceptance on a real GPU is pending; frame-rate and memory targets
  are not yet verified.
- No installer, code signing or automatic update exists; run the executable
  directly.
