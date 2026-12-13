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
| F / Shift+F | Fit selected clouds / fit all |
| 1 / 3 / 7 | Front / side / top view |
| 5 | Toggle perspective and orthographic |
| E | Toggle EDL |
| M | Measure tool |
| Esc | Cancel the current edit or measurement, then return to Select |

Shortcuts do not fire while a text or number field has focus.

## Selecting clouds

Click a cloud in the viewport (Select or Transform tool) to select only it. Shift
or Ctrl click adds or removes a cloud; a click on empty space clears the
selection. In the Scene list, click a row to select only it, Shift or Ctrl click
to add or remove it. Each selected visible cloud gets a dashed blue box.

With several clouds selected the Inspector shows only their names. Anything that
edits one cloud (Inspector fields, clip box, color mode, point selection,
filters) is disabled with "Select one cloud first". Fit selected (F) fits all
selected clouds.

## Display

In the Properties panel, **Display** sets the color mode (RGB, Intensity,
Elevation, or a Uniform color), the point size (1 to 20 physical pixels) and EDL
strength and radius. EDL darkens depth edges so clouds without color read as
surfaces. EDL settings apply to the whole viewport; color and point size apply to
the selected cloud. A mode the cloud cannot supply (no RGB, no intensity, or an
all-zero RGB range) is disabled with an explanation.

## Tools

The rail on the left selects exactly one tool. The active tool decides what a
left-click does in the viewport. Each rail button stands for a group and shows the
group's last used member: Navigate, Select (Lasso select, Plane), Clip (Clip box),
Transform (Move, Rotate), Measure (Distance, Inspect point) and Register (Align by
pairs, Fine align). Below one divider are command groups: Filters, Classify and
Export.

- A button with a small corner triangle has a flyout. Click runs the shown member;
  hold the button for 0.3 s, right-click it, or click the triangle to list all
  members, and pick one to run it and make it the shown member. Esc closes the flyout.
- A tool's own key selects it. Shift plus a tool's key selects the next member of
  its group: Shift L (Select), Shift T (Transform), Shift M (Measure), Shift R
  (Register).

- **Navigate** (default): navigation, plus click selection. A plain click
  selects only the cloud under the cursor, Shift or Ctrl click toggles it, and a
  click on empty space clears the selection.
- **Transform**: drag handles in the viewport (below), or edit Move, Rotate (degrees, XYZ), Pivot and Scale of the selected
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

## Panels

Scene, Classes, Measures, Inspector and History are tabs in one dock on the right
(Charts floats; Pairs and Fine align appear while their tool is active).

- **Dock**: drag a tab between leaves or to a leaf edge to split; drag it out to
  float it and back onto a leaf to dock it. The collapse button of a leaf folds it to
  its tab bar; click a tab to expand it. The tab's X (or right-click, Close) closes
  a panel.
- **Window menu**: tick a panel to show it (it opens floating), untick to close it.
  **Collapse panels to icons** (also the double-caret button on the tab bar) shrinks
  the dock to a narrow icon strip; click an icon to open that panel as a popover,
  click it again or press Esc to close it. **Reset layout** restores the default
  dock and every group's shown tool.
- The layout, collapsed state and shown tools are remembered per user in
  `layout.json` in the per-user data folder (`%LOCALAPPDATA%\Cirrus`, `~/Library/Application Support/Cirrus` or `~/.local/share/Cirrus`). If that file cannot be read the app starts
  with the default layout and says so in the status line.

## Registration

Registration moves one cloud onto another with two tools, **Align by pairs**
(key `R`) and **Fine align (ICP)**. Both are in the Register group on the
rail (`Shift R` runs the next one) and are disabled with fewer than two clouds. While one is active only the two
clouds of the pair are drawn. The Show control at the top of the viewport picks
Both, Target or Moving, and `Tab` cycles them. Each mode keeps its own camera, and
Tint colours the two clouds so they can be told apart. `Esc` cancels a pick in
progress, or leaves the tool. Each tool keeps its own session, so switching
between them loses nothing.

### Align by pairs

The **Point pairs** dialog opens at the top left of the viewport; the Inspector
stays in place. Choose the Reference, Align (the cloud to move) and To (the cloud
to align it to) clouds in the dialog; the reference never moves.

- **Pick.** Click a point on the target, then the same feature on the moving cloud
  (either order). Three pairs solve; four or more are better. The Residual column
  shows each pair's error, and "Check this pair" flags one that looks wrong.
- **Enable.** The checkbox on a row turns the pair off ("off"): it leaves the
  solve, the stored record and later anchors.
- **Re-pick.** The crosshair button selects the row; click the new point on either
  cloud to replace that pair's point on that cloud.
- **Remove.** The trash button, or `Del` on the selected row, removes a pair.
  **Clear all** removes every pair.
- "Keep vertical axis" forbids tilt and "Estimate scale" lets the pairs set a
  scale; each shows what the pairs imply. The dialog also shows the pair RMSE and
  the pick precision.
- **Preview** moves the moving cloud to the pair result so later picks happen on
  overlapping clouds. **Discard** drops the session. **Apply to <cloud>** moves the
  cloud as one undo step and stores the registration with the scene; `Ctrl+Z`
  undoes it, and `Shift+R` refines it.

### Fine align (ICP)

The Fine align panel takes the Inspector's place and the options bar shows four
steps: Clouds, Region (optional), Refine and Review. Click a step you have already
reached to go back; later inputs are kept.

1. **Clouds.** Choose Reference, Align and To, then **Next**.
2. **Region (optional).** A left drag draws a lasso on the target; the pending
   selection, and optionally the target's clip box, limit the refine to the part
   the two clouds share. Skip uses the whole clouds.
3. **Refine.** **Run** starts a multi-level ICP in the background, from the moving
   cloud's current transform (an Align by pairs result, an Inspector edit or a
   pasted matrix), with a progress line, a live convergence plot and **Cancel**.
   "Hold n point pairs as anchors" keeps the pairs of the cloud's point-pair
   alignment to this target in the solve; it is disabled when there is none.
   Advanced holds the parameters.
4. **Review.** The Before and Refined columns list the score, RMSE, overlap and
   scale (and the pair RMSE with anchors); hover a label for its definition. The
   refinement is never allowed to be worse than where it started: if it made the
   fit worse, Review says so, greys the Refined column and keeps the current
   alignment. **Show** picks which result the viewport draws. **Colour by
   residual** colours the moving cloud by its distance to the target surface (a
   ramp from −limit to +limit, with a legend at the bottom left and grey for
   points with no target surface within the score cut). **Charts…** opens the
   Charts panel and **Export report…** writes a report folder
   (`report.md`, the charts as SVG and the tables as CSV). **Discard** drops the
   session; **Apply to <cloud>** moves the cloud as one undo step, and is disabled
   until a refined result is current. `Ctrl+Z` undoes it.

If the clouds, region, options, anchors or visible points change after Refine, or
either cloud moves (undo, revert, a matrix, a pairs Apply), Review says the
refinement is out of date; run Refine again. After Apply, the moved cloud's
Inspector shows a Registration section: "Aligned to <target>", the date, the score
and the scale, a note if the cloud or its target moved since, and an **Export
report…** link.

### Transform handles

In the Transform tool, choose **Move** (three arrows) or **Rotate** (three
rings) in the options bar, or from the Tools menu. Arrows and rings follow the
scene X, Y and Z axes and keep their screen size. Drag one to
move or rotate; a label shows the amount (`Δx +0.250`, `Rz +12.5°`). Hold Ctrl to
snap to 0.1 units or 5°. Esc cancels the drag. Each drag is one undo step and one
History step (Move or Rotate) per cloud.

With several clouds selected the handles act on all of them together about the
mean of their pivots (the pivot cross). Hidden clouds stay where they are and do
not count toward the centre. Inspector fields keep working for a single cloud.

### History

The **History** panel (a tab beside the Inspector) lists every change to
the selected cloud's transform, oldest first: Start (the placement before the first
change), Transform, Reset, Move, Rotate, Pairs, ICP, Matrix and Inverse of n, with the date and,
for Pairs and ICP, the RMS. Click a row to see its 4×4 matrix.

- **Revert to here** sets the cloud back to that step and drops the later steps;
  `Ctrl+Z` restores them. It is disabled on the current step.
- **Apply inverse** applies the inverse of that step's change on top of the
  current matrix, as a new step, and keeps the later steps.
- **Copy** puts the step's matrix on the clipboard.
- **Matrix…** opens the Cloud matrix dialog: type values or paste a 4×4 matrix
  into any cell (a whole matrix pasted into one cell fills the grid). **Invert**
  and **Copy** act on the grid. Esc closes the dialog when no cell has focus. With "Apply on top of the current matrix" the new
  matrix is multiplied by the current one, as in CloudCompare's Apply
  transformation. **Apply** adds a Matrix step; `Ctrl+Z` undoes it.
- **Export CSV…** saves one row per step with its matrix at full precision.

The matrix maps the cloud's source coordinates (the file's own) to scene
coordinates. As text it is four lines, row-major, four numbers with 12 decimals
separated by single spaces, which CloudCompare reads and writes. A matrix needs a
last row of `0 0 0 1` and a rotation with one uniform scale; shear and mirroring
are refused. Caveat: with a global shift active, CloudCompare's matrices act on
shifted coordinates, so their translation differs; such a matrix pastes correctly
only when the shift is zero.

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
