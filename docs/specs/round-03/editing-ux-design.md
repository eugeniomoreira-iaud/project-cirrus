# Round 03 — Select-first editing and the class tree

Amends `editing-classes-design.md` (sections 5.1 and 6). Everything not
changed here stays as that spec says.

## 1. Intent

The owner tested the first editing build (plan 02, task 5) and found it
backwards: the target class had to be chosen before drawing, and a lasso
committed on mouse release. Cleaning a cloud is a select-then-decide task:
mark points, look at what got marked, refine, then delete or classify. The
class list was also buried in a collapsed Properties section, mixed
deletion classes with real ones, and preset eight ASPRS classes the user may
never use.

This round replaces that interaction with the pattern of established
point-cloud editors (Autodesk ReCap fence, CloudCompare segment, Leica
Cyclone fence) and a class tree in the style of the QGIS layer panel and
Blender outliner.

## 2. Goals

- Select first, act second: lasso and plane build a highlighted selection;
  nothing changes the cloud until the user picks an action.
- Refine a selection with the conventions users already know: Shift adds,
  Alt subtracts, Ctrl+I inverts, Esc clears (Photoshop, QGIS, Blender).
- One committed action is one edit layer and one undo step, as today.
- A class tree, always visible, with two groups: **Classes** and
  **Deleted**. Exporting without deleted points needs no clicks.
- No preset class list: the tree holds the classes the data contains plus
  the classes the user creates on the fly.
- New classes get meaningful LAS codes: typing a standard ASPRS name
  suggests its code.

## 3. Non-goals

- Selecting points by clicking a class in the tree (needs a full-cloud scan
  per click; later).
- Point counts on normal classes (the source histogram goes stale after
  edits and a recount is a full scan). Counts appear on Deleted rows and on
  the selection only.
- Subgroups inside Classes (Standard / Source / User).
- Intersect selection mode; number-key class shortcuts (1, 3, 5, 7 already
  switch views).
- The TerraScan-style "target first, then fence" quick mode. Revisit only
  if the owner misses it.
- A separate layers panel: the Deleted group covers per-edit control.

## 4. Anti-goals

- Any edit that changes the cloud without an explicit action.
- Losing a selection because the user orbited, zoomed or switched between
  Lasso and Plane.
- A selection that differs between what is highlighted and what the action
  applies to.
- Unknown or reused LAS codes on export (a class named "Ground" exporting
  as 64 when the user meant 2).

## 5. Approaches

- **A. One selection made of shapes (chosen by the owner).** The pending
  selection is one edit layer whose geometry is a list of shapes, each
  added or subtracted, plus an invert flag. Committing turns it into the
  final layer. Supports add, subtract and invert; needs a layer format
  change, cheap now because the branch is unmerged and the format never
  shipped. Each new shape restarts the selection job over the whole cloud.
- B. A stack of add-only pending layers. No format change, but no subtract
  and no invert. Rejected by the owner.
- C. Screen-space selection only (mask the drawn points, resolve at
  commit). Rejected: highlight and result could disagree (anti-goal), and
  full resolution is resolved anyway.

## 6. Design

### 6.1 Selection

- The pending selection is one edit layer in a new state, **Pending**: not
  saved, not on the undo stack, shown highlighted. It targets a temporary
  class entry ("Selection", highlight colour) that the renderer draws in
  every colour mode, not only Classification.
- `LayerSpec` geometry changes from one `kind` to an ordered list
  `ops: Vec<SelectOp>`, `SelectOp = Add(LayerKind) | Subtract(LayerKind) |
  Invert`. Folding the list in order gives the selection; `Invert` flips
  the set at that point, as Photoshop's Select Inverse does, so
  "Ctrl+I, then Shift+lasso" adds the lasso to the inverted set.
  Visible-class and clip-box rules from the base spec apply first: only
  eligible points can be selected, and inverting an empty selection selects
  every eligible point.
- Making a selection:
  - Lasso: left-drag draws the polygon; release adds the shape.
  - Plane: three clicks on displayed points add the shape; dragging the
    tolerance field and releasing it replaces that shape. The Apply button
    goes away.
  - A shape with no modifier replaces the whole list (invert included);
    Shift adds; Alt subtracts; Ctrl+I appends `Invert`; Esc clears;
    Ctrl+Z while a selection is pending removes its last op, and only once
    the list is empty falls through to the normal undo stack.
  - Plane: left-drag still orbits (clicks pick, drags orbit). The
    tolerance field replaces the last op when it is a plane, otherwise it
    sets the tolerance for the next plane. Shift and Alt are read at the
    third click.
- Each change cancels the running selection job and resubmits it with the
  full op list. Cancelling for a restart never discards the pending layer.
- Scheduling: the selection job processes the loaded nodes at once, so the
  highlight on screen updates immediately, even while an earlier committed
  edit is still filling in. Its pass over the rest of the cloud waits
  behind earlier queued and running jobs, so it never sees the members of
  an unfinished earlier layer as incomplete.
- The selection re-reads the clip box and class visibility each time it
  restarts, and changing either while a selection is pending restarts it,
  so the highlight always matches what the action will apply to.
- The selection survives orbiting, zooming and every tool switch, as a
  Photoshop selection does. It is cleared only by Esc / Clear, by a commit,
  or when the selected cloud changes.
- One cloud at a time: the selection belongs to the selected cloud (the
  app has a single cloud selection).

### 6.2 Actions

Shown in two places: a floating bar in the viewport next to the existing
viewport pill, and a **Selection** section at the top of Properties. Both
show the count and the same actions. The count is the layer's members:
"≥ 12,340 selected — refining 43 %" while the job runs, exact once it
ends.

- **Delete** (Delete / Backspace): commits the layer to a new deletion class
  named `Deleted — Lasso #N` (or `Plane #N`, `Selection #N` when shapes are
  mixed), hidden and not exported. The temporary Selection entry is renamed
  and restyled in place; no node reload is needed.
- **Assign to ▾** (Enter repeats the last class; before the first
  assignment Enter shows a hint instead): commits the layer with the
  chosen class as target, drops the temporary entry and reloads the
  layer's nodes.
- **New class from selection…**: opens the create-class form (6.4), then
  assigns.
- **Clear** (Esc): discards the pending layer.

A commit pushes the existing `AddLayer` undo step. Commit is allowed while
the job is still running; the layer is saved incomplete and resumes, as the
base spec already allows. Progress and Cancel stay in the status bar after
the tool changes.

### 6.3 Class tree

Lives in the left Scene panel under the cloud list, always visible, with or
without a selected cloud. The Classes section in Properties is removed.

```
CLASSES                         [+]
v (o) Classes                    E
    (o) ■  2  Ground
    (o) ■  6  Building
    (o) ■ 64  Facade
v (-) Deleted                    -
    ( ) ■     Lasso #5   12,340
    ( ) ■     Plane #7    3,021
```

- Two groups. **Classes**: every class with a LAS code, in code order.
  **Deleted**: one row per deleting edit, newest last.
- Row: eye (visible) | colour swatch | LAS code | name | point count
  (Deleted rows only) | export icon. Eye and export are icons with
  tooltips, matching the cloud rows' eye.
- Group rows carry a tri-state eye and a tri-state export toggle (QGIS
  group checkbox). They only set the member rows' flags, so the base
  spec's "no master switch" rule holds.
- Alt-click an eye: show only that class (Photoshop layers).
- Context menu: on a class, *Assign selection here*, *Rename*, *Recolour*,
  and *Remove* for a user-created class that no layer targets and no
  cloud's data contains; on a Deleted row, *Show only this* and *Restore*;
  on the Deleted group, *Restore all*.
- *Restore* is one undo step: it disables that edit (undo enables it
  again) and its row leaves the tree. A disabled edit is dropped on save,
  like an undone one. If its job is still running the job finishes, but
  the edit is not applied. A pending selection restarts, because the
  eligible points changed.
- Deleted row counts are the edit's members: what that edit removed. A
  tooltip notes that later edits may have reclassified some of them.
- Export: the Deleted group's export is off by default, so exporting
  skips deleted points with no clicks. The plan-04 export dialog reuses
  the same tree.

### 6.4 Classes on the fly

- The tree starts empty except for the classes found in the data: each
  code present in a cloud's classification histogram gets a row when the
  cloud opens (named from the LAS 1.4 R15 table, `Class N` otherwise).
  Code 0 gets its own row, "Never classified", when present; the current
  rule that draws code 0 with the Unclassified style goes away. A cloud
  with no classification attribute shows one row for code 0. A cloud that
  opens later only adds codes the table lacks; existing rows keep their
  name, colour and flags.
- **[+]** in the tree header and *New class from selection…* open one form:
  name, code, colour.
  - Typing a name that matches a LAS 1.4 standard name (case-insensitive,
    e.g. "ground", "High Vegetation") fills that standard code and its
    usual colour; any other name fills the lowest free code in 64–255.
  - The user may change the code to any free value 0–255; a code already
    in use is refused with a message naming the class that has it.
- This replaces section 5.1's "standard classes, always present". Saved
  scenes keep the entries they stored; files without a class table start
  empty and fill from the clouds' histograms.

### 6.5 Navigation and tools

- Right-drag orbits in every tool, so the left button can draw a lasso
  without losing orbit. Middle-drag keeps panning, wheel zooms.
- The rail's first tool is renamed **Navigate** (it was Select).
- Shortcuts: L Lasso, P Plane, Delete/Backspace delete the selection,
  Enter assign to the last class.
- Every silent no-op gets a status-line reason: no cloud selected, lasso
  with fewer than three vertices, plane points in a line, a click that hit
  no displayed point.

### 6.6 Renderer

The class palette entry's top byte today only hides (0) or shows (non-zero).
A second value marks a class that overrides the colour mode: points of that
class draw in the class colour in RGB, Intensity, Elevation and Uniform
modes too. The temporary Selection class uses it; nothing else does.

### 6.7 Files

- Layer file and scene format: `LayerSpec` gains `ops` in place of `kind`.
  The layer magic becomes `CIRLYR02`; scene version 3 never shipped and
  keeps its number. Files from the plan-02 development builds are not
  migrated: a layer file that cannot be read no longer fails the whole
  scene open; the scene opens without that edit and the status line says
  "Layer N could not be read: …".
- Pending layers are never saved. A scene saved with a selection pending
  saves without it.

## 7. Constraints

- Billion-point clouds: every shape change restarts a full-cloud job.
  Loaded nodes go first, so the visible highlight is quick; the count says
  "refining" until the job ends. Commit does not wait.
- Invert can select most of a cloud; members fall back to the bitmap
  encoding, about one bit per point per node.
- Restore from the tree removes a layer from the middle of the stack. Later
  layers keep the members they stored (base spec section 6); the processing
  report lists layers in order so the effect is documented.
- Plan 02 task 5's manual smoke is superseded by this design's smoke.

## 8. Calls made while writing (owner to check)

- Invert is an op in the ordered list (Photoshop's Select Inverse), not a
  final flag; a plain shape resets the list; Ctrl+Z pops ops one by one.
- Tool switches never clear the selection; only Esc / Clear, commit or a
  cloud change do.
- The selection job does loaded nodes at once and queues the rest behind
  earlier jobs: fast highlight and correct result.
- Restore is undoable and disables rather than deletes.
- Only user-created classes that nothing uses can be removed.
- Old development layer files are skipped with a status message, not
  migrated.

## 9. Left to the builder

- Highlight colour and the override flag's exact encoding.
- Floating action bar placement and styling, within the theme.
- How the selection job is restarted (cancel and resubmit, or a restart
  message), provided a restart never discards the pending layer.
- Whether Ctrl+Z on a pending selection pops the last shape or clears it
  when only one shape remains (either is fine; pop is preferred).
- Plan split: core shapes and invert, renderer override flag, selection
  state and actions, class tree, class creation form, navigation and
  shortcuts.
