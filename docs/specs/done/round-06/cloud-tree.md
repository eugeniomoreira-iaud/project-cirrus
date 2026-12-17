# Cloud tree: quick remove and folders

Owner-agreed design (December 2026). The Clouds panel gains a fast,
confirmed way to remove a cloud, and folders (with subfolders) to organise
clouds. Folders are part of the scene and are kept only when the scene is
saved.

## 1. Today

- The Clouds panel (`scene_panel`, `app/panels.rs`) draws a flat list, one row
  per cloud, in `Scene.clouds` order (the order clouds were opened).
- A row's context menu has "Remove from scene". It runs at once: no
  confirmation, no undo. The cloud's edits, measurements and undo history go
  with it (`Scene::remove_cloud`). The file on disk is never touched.
- Rows support click (select), Shift or Ctrl click (toggle) and double-click
  (fit).

## 2. Quick remove

- Hovering a cloud row shows a trash button at its right end, next to the eye.
- Delete or Backspace removes the selected clouds while the Clouds panel has
  keyboard focus (a row was the last thing clicked). Delete in the viewport
  still deletes selected points, as today.
- Both, and the existing context-menu item, open one confirmation:

  > **Remove "scan_01.las" from the scene?**
  > The file on disk is kept. Its edits, measurements and undo history in this
  > scene are lost.
  > [Cancel] [Remove]

  With several clouds selected the title reads "Remove 3 clouds from the
  scene?". Remove is the primary button styled as destructive; Escape cancels.
- The unresolved-cloud banner's "Remove from scene" uses the same dialog.
- Removal stays not undoable; the confirmation is the safeguard.

## 3. Folders

### Structure

- A folder has a name and holds clouds and other folders, nested to any depth.
- Every cloud sits at the top level or in exactly one folder.
- The panel shows a tree with a disclosure arrow per folder:

  ```
  Clouds                         [+ folder]
  ▾ Building A                    eye
     ▾ Floor 1                    eye
          scan_01.las             eye
          scan_02.las             eye
       scan_roof.las              eye
  ▸ Site survey                   eye
    drone.ply                     eye
  ```

### Behaviour (owner decisions)

- Hiding a folder hides every cloud inside it, subfolders included.
- Clicking a folder selects all clouds inside it (subfolders included).
  Shift or Ctrl click adds or removes them as a group.

### Behaviour (agent proposals, not objected to)

- A cloud keeps its own eye. A cloud draws only when its own eye and every
  enclosing folder's eye are on. Showing a folder restores each cloud's own
  state.
- **New folder**: the panel header's folder button creates "New folder" at the
  top level, or, when clouds are selected, a folder containing them, placed
  where the first of them was. The name is ready to edit.
- **Rename**: double-click the folder name, or its context menu's Rename.
  (Double-click on a cloud keeps meaning Fit.)
- **Move and reorder**: drag rows (clouds or folders) onto a folder to move
  them into it, or between rows to reorder. A folder cannot be dropped into
  itself or its descendants. The tree order is the saved order.
- **Remove folder**: context menu "Remove folder" deletes only the folder; its
  contents move up one level in its place. "Remove clouds in folder…" removes
  every cloud inside, through the confirmation of section 2.
- **Fit**: F, or double-click on the disclosure-free part of a folder row
  with the folder selected, fits the view to all its clouds.
- Folder open/closed and eye states are saved with the scene.
- Folder operations mark the scene dirty. They are not in the undo history
  (agent call: layout, not edits; revisit if the owner misses it).
- Clouds opened later land at the top level, at the end.

## 4. Scene file

- `SceneFileV1` gains `#[serde(default)] tree: Vec<TreeNodeDto>`, absent in
  older files. A node is either a folder `{ name, open, visible, children }`
  or a cloud reference by the cloud's index in `clouds`.
  Implementation note: the tree, in memory and in the file, references clouds
  by their persistent cloud ID (`id` in `clouds`), not by index or `CloudKey`.
- On read, clouds missing from `tree` are appended at the top level; a tree
  that references a missing index or the same cloud twice is invalid (same
  handling as other validation errors).
- An older reader ignores the field, so no version bump is required. The
  version moves to 5 only if the plan finds a reader that must reject it.
- On reopen, the tree decides display order, so clouds that finish opening in
  a different order still show where they were saved.

## 5. Out of scope

- Folder colours, icons, or per-folder colour modes.
- Transforming or registering a folder as a unit.
- Removing files from disk.

## 6. Checks

- Unit tests: tree visibility (folder off hides descendants; folder on
  restores own eyes); selection of a folder selects descendants; moving a
  folder into its own descendant is refused; removing a folder lifts its
  children in place; scene file round trip keeps tree, names, open and eye
  states; older file without `tree` opens flat.
- UI tests (kittest): trash button opens the dialog; Cancel keeps the cloud;
  Remove removes it; Delete in the panel versus in the viewport; New folder
  with a selection.
- Snapshot of the Clouds panel with nested folders.

## 7. Settled calls (agent, after the builder check)

- **Panel focus for Delete**: a flag set when a cloud or folder row is
  clicked, cleared by any click in the viewport or in another panel, and by
  Escape. While set, Delete and Backspace remove clouds; otherwise they keep
  their viewport meaning.
- **Data model**: the tree is a display structure keyed by `CloudKey`, held
  next to `Scene.clouds`. `Scene.clouds` keeps its order and meaning (render,
  picking). Display order, folder membership and the saved order come from
  the tree. In the file, tree nodes reference clouds by index into the saved
  `clouds` list.
- **Folder identity**: folders get a runtime id (counter) when created or
  loaded; the file stores folders positionally, without ids.
- **Folder selection**: there is no separate "folder selected" state.
  Clicking a folder selects its clouds; the folder row highlights while all of
  its clouds are selected. F fits the selected clouds as today. An empty
  folder highlights on click and F does nothing.
- **Remove clouds in folder** counts every descendant cloud, hidden or
  collapsed. The emptied folder stays; "Remove folder" removes it.
- **Unresolved clouds** keep their tree slot; removing one from the banner
  also removes its tree entry.
