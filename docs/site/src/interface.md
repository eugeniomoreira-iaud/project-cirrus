# Interface tour

![The Nebula window with no cloud open](images/empty_workspace.png)

The window has six parts:

1. **Menu bar** at the top, with the scene title in the middle and the
   **Search commands** button on the right.
2. **Options bar** under the menus: the active tool, its hint and its settings.
3. **Tool rail** on the left.
4. **Viewport** in the middle, with the view cube at the top right and the
   view bar at the bottom.
5. **Dock** on the right, holding the panels.
6. **Status line** at the bottom.

With no cloud open, the viewport shows a welcome card: drop scans on it, or
use **Open cloud…** or **Open scene…**.

## Menu bar

![The File menu](images/menu_file_open.png)

| Menu | Contents |
|---|---|
| File | Open cloud…, Open .octree folder…, Open scene…, Save scene, Save scene as…, Export LAS/LAZ…, Export section…, Export orthophoto…, Export processing report…, Export contours…, Render still…, Render path…, Quit |
| Edit | Undo, Redo, Delete selection, Clone, Merge clouds…, Assign last class, Assign to (a list of classes), New class from selection…, Thin overlaps…, Reset transform, Reset clip box |
| Select | Select all, Invert selection, Clear (these act on points) |
| View | Fit selected, Fit all, Front, Side and Top view, Perspective / orthographic, Color by (RGB, Intensity, Classification, Elevation, Uniform), Eye-dome lighting |
| Classes | New class…, Split by class…, Restore all deleted |
| Analyse | Cloud-to-cloud distance…, M3C2 distance…, Flatness and verticality, Detect planes…, Segment planes…, Find clutter…, Geometric features… |
| Filters | Statistical, Radius, Small-cluster, Ground (cloth simulation), Height above ground, Vegetation |
| Tools | Navigate, Lasso select, Plane, Clip box, Section, Transform, Move, Rotate, Measure, Distance, Polyline, Area, Height, Inspect, Align by pairs, Fine align (ICP), Georeference, Render |
| Window | One row per panel, Collapse panels to icons, Reset layout |
| Help | Command palette, Keyboard shortcuts, Filters guide…, Check for updates…, Diagnostics |

On macOS the menus (plus Window and Help) are in the system menu bar at the
top of the screen, so they also work in full screen; the in-window bar keeps
only the logo, the scene name and **Search commands**. Windows and Linux are
unchanged. The **Nebula** app menu holds About Nebula, Hide Nebula, Hide
Others, Show All and Quit Nebula (Command Q); Quit is not in File there. The
Window menu starts with Minimize, Zoom and Enter Full Screen, then the panel
rows, and Help has the macOS search field. Only Command shortcuts are shown in
these menus; single-key shortcuts still work (see Keyboard shortcuts). While
you type in a text field, Command Z, Command Shift Z / Command Y and
Command A act on the text; other Command shortcuts act on the scene.

The title in the middle shows the scene name and the number of clouds. A dot
(●) after it means the scene has unsaved changes.

## Tool rail

![The grouped tool rail](images/rail_groups.png)

The rail has ten buttons, one per group of related tools. Six groups hold
tools that stay active until you pick another: Navigate, Select, Clip,
Transform, Measure and Register. Filters, Classify and Export run a single
command. Render, the last group, is a tool again.

| Group | Members | Key |
|---|---|---|
| Navigate | Navigate | Esc |
| Select | Lasso select, Plane | L, P |
| Clip | Clip box, Section | C, S |
| Transform | Move, Rotate | T |
| Measure | Distance, Polyline, Area, Height, Inspect | M, I |
| Register | Align by pairs, Fine align (ICP), Georeference | R |
| Filters | Statistical, radius and small-cluster outlier removal (Ground, Height above ground and Vegetation are in the Filters menu only) | |
| Classify | Assign last class, Restore all deleted | Enter |
| Export | Export LAS/LAZ…, Export section…, Export orthophoto…, Export processing report… | Ctrl E |
| Render | Render (the camera icon; see [Render](tools/render.md)) | |

A small triangle in a button's corner means the group has more than one
member. The button shows the member you used last, and a plain click runs it.

**To reach the other members**, open the group's flyout in one of three ways:
right-click the button, press and hold it for a moment, or click its small
bottom-right corner. Pick a member from the list; it runs and becomes the one
the button shows.

![The Measure group's flyout](images/rail_flyout_measure.png)

**Shift cycling.** Hold Shift and press a group's key to run the next member
of that group: Shift L or Shift P for Select, Shift C or Shift S for Clip,
Shift T for Transform, Shift M or Shift I for Measure (Distance, Polyline,
Area, Height, Inspect), Shift R for Register.

Hover a button to see its name and key. A greyed button explains why it is
unavailable, for example "Select one cloud first".

![A disabled button's tooltip](images/rail_disabled_tooltip.png)

## Dock panels

![The default dock](images/dock_default.png)

The dock on the right holds these panels:

| Panel | Use |
|---|---|
| Scene | The list of clouds: visibility, selection, the cloud menu |
| Classes | Point classes and deleted layers |
| Measures | Distance, polyline, area and height measurements |
| Boxes | Saved clip boxes: tick one to clip with it |
| Inspector | The selected cloud: info, transform, clip box, registration |
| History | The selected cloud's transform history |
| Results | What you have produced: registrations, analyses, sections and more (see [Results](results.md)) |
| Charts | Registration charts (floating, opens from Fine align) |
| Look | The look of rendered stills (Render tool) |
| Views | Saved views and camera paths (Render tool) |

By default the dock is one column: Scene at the top, Classes, Measures and
Boxes sharing a tabbed area in the middle, Inspector, History and Results
sharing one at the bottom. More panels appear only while their tool is in use:
**Pairs** (Align by pairs), **Fine align**, **Control points** (Georeference),
and **Look** and **Views** (Render). Window > Results brings back a closed
Results tab.

- Drag a tab to move it into another area. Drag the dock's left edge to
  resize it.
- Right-click a tab for **Float** (a free window over the viewport) or
  **Close**.
- The triangle at the left of an area's tab row collapses it.

![A floating panel and a collapsed area](images/dock_floating_collapsed.png)

### The Scene panel

![The Scene panel with nested folders and a hidden folder](images/clouds_folders.png)

Folders keep a long list of clouds in order. The folder button at the top of
the panel makes a folder called "New folder", ready to rename. With clouds
selected, the new folder holds them and takes the place of the first one.

- **Eyes.** A folder's eye hides every cloud inside it, subfolders included.
  A cloud keeps its own eye: it draws only when its own eye and the eye of
  every folder around it are on, and showing a folder again restores each
  cloud's own state.
- **Select.** Click a folder to select all its clouds. Shift-click or
  Ctrl-click adds or removes them as a group. **F** fits the view to the
  selected clouds; double-clicking the empty part of a folder row does the
  same.
- **Rename.** Double-click a folder's name, or right-click a folder or a
  cloud and choose **Rename**. Enter keeps the new name; Escape cancels.
- **Move.** Drag a row (a cloud or a folder) onto the middle of a folder to
  move it inside, or onto the upper or lower third of any row to put it
  before or after that row. A folder cannot go inside itself. A line or an
  outline marks the drop place; the row itself does not follow the pointer.
- **Remove a folder.** Right-click a folder: **Remove folder** deletes only
  the folder, and its contents move up one level. **Remove clouds in
  folder…** removes every cloud inside it, hidden or collapsed ones too.

To remove clouds, click the trash button that appears at the right of a hovered
row, or select them and press Delete or Backspace while the Scene panel has
focus (you clicked one of its rows last; a click in the viewport or another
panel, or Escape, ends it). In the viewport, Delete still deletes selected
points. Every route asks once: "Remove "scan_01.las" from the scene?". The
file on disk is kept, but the cloud's edits, measurements and undo history in
the scene are lost, and removing cannot be undone. Escape cancels.

Folders are saved with the scene, with their names, open or closed state and
eyes. Opening a cloud later adds it at the top level, at the end. Folder
changes are not in the undo history. Row names can no longer be selected as
text, because a press on a row starts a drag.

### Icon strip

To give the viewport more room, click the double arrow at the top right of the
dock ("Collapse panels to icons"). The dock shrinks to a strip of icons. Click
an icon to open that panel as a popover; click elsewhere to close it. The top
button, **Expand panels**, restores the dock.

![The dock collapsed to icons](images/dock_icon_strip.png)

![A panel opened from the icon strip](images/dock_strip_popover.png)

### Window menu

![The Window menu](images/menu_window.png)

The **Window** menu has a check row for each panel. Choose a closed panel to
open it again (it opens as a floating window beside the dock). **Collapse
panels to icons** does the same as the dock button. **Reset layout** returns
the dock, its width and the rail buttons to their defaults.

Nebula remembers your layout between sessions in a `layout.json` file (see
[Files and formats](files.md)).

## Command palette

![The command palette](images/command_palette.png)

Press **Ctrl K**, or click **Search commands**, to open the command palette.
Type a few letters of any command; the letters only need to appear in order,
so "fi" finds "Fit all" and "Filters guide". Use the arrow keys and Enter to
run the highlighted command, or Esc to close. Each row shows its shortcut.
Unavailable commands show why.

**Ctrl /** opens a sheet with every keyboard shortcut. See also the
[Keyboard reference](keyboard.md).

## Status line

The status line at the bottom shows, from the left:

- the current tool's hint, the number of selected points, or messages such as
  "Matrix copied" and the reason a command is unavailable;
- the progress of background work, for example a conversion or an edit;
- on the right, a jobs button when work is running (click it to see each job
  and cancel it), the number of points drawn, the frame rate, and a health
  badge.

Click the health badge to see the performance popover: points drawn and the
graphics and system memory in use.

![The performance popover](images/performance_popover.png)
