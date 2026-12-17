# Plan 05 — Cloud tree: quick remove and folders

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** The Clouds panel removes clouds quickly behind one confirmation and
organises clouds in nested folders that are saved with the scene.

**Architecture:** A pure tree model (`cloud_tree.rs`) keyed by each cloud's
persistent id lives on `Scene` next to `Scene.clouds`, which keeps its order
and meaning. One `Scene::shown` rule (own eye and every enclosing folder eye)
replaces direct `view.visible` reads for drawing, picking and fitting. The
panel draws the tree; the scene file stores it with serde defaults.

**Tech Stack:** Rust, egui 0.33.3 (drag and drop via `dnd_drag_source` /
`dnd_release_payload`), egui_kittest, serde.

**Spec:** [cloud-tree.md](../../../specs/done/round-06/cloud-tree.md)

## Global Constraints

- Removal never touches files on disk and stays out of the undo history.
- Confirmation copy, exactly: title `Remove "<name>" from the scene?` (one
  cloud) or `Remove <n> clouds from the scene?`; body `The file on disk is
  kept. Its edits, measurements and undo history in this scene are lost.`
  (one) / `The files on disk are kept. Their edits, measurements and undo
  history in this scene are lost.` (several); buttons `Cancel` and `Remove`,
  Remove primary and destructive; Escape cancels.
- Delete and Backspace remove clouds only while the Clouds panel has focus;
  otherwise they keep deleting points.
- A cloud draws, picks and fits only when its own eye and every enclosing
  folder's eye are on. The row eye shows the cloud's own state.
- Clicking a folder selects all clouds inside it (subfolders included); Shift
  or Ctrl click adds or removes them as a group. No separate folder-selected
  state.
- Folder operations mark the scene dirty and are not undoable.
- Older scene files (no `tree`) open flat; no `SCENE_VERSION` bump.
- Windows and macOS: no platform-specific code in this plan.
- Each task commit updates `docs/plans/done/round-06/PROGRESS.md` (status, short SHA).
- Gate: `cargo fmt --all --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace`.

## Ruling against the spec

- Spec section 4 says tree nodes reference clouds by index into `clouds`.
  This plan references them by the cloud's persistent id (`CloudDto.id`,
  `CloudState.persistent_cloud_id`, already validated unique). Ids survive
  unresolved clouds and out-of-order reopen without remapping. Behaviour the
  spec describes is unchanged.

## Review Focus

- A cloud hidden only by its folder: not drawn, not pickable, not fitted by F
  or Fit all, not exported as visible; its row eye still reads "on". Tests in
  Task 3.
- Delete pressed in the viewport after clicking a cloud row, then clicking the
  viewport: deletes points, not clouds. Test in Task 2.
- Scene saved with a folder holding an unresolved cloud, reopened: the slot is
  kept; removing it from the banner removes the tree entry. Test in Task 4.
- Dragging a folder into its own subfolder: refused, tree unchanged. Test in
  Task 3 (model) and Task 6 (drop handling).
- Removing a folder whose clouds are selected: clouds move up a level and stay
  selected. Test in Task 3.

---

### Task 1: Remove confirmation dialog

**Files:**
- Modify: `crates/cirrus-app/src/app/dialogs.rs` (dialog, `Footer.destructive`)
- Modify: `crates/cirrus-app/src/theme.rs` (`danger_button`)
- Modify: `crates/cirrus-app/src/app.rs` (field `remove_prompt`, `modal_open()`,
  draw call next to `unsaved_dialog`)
- Modify: `crates/cirrus-app/src/app/panels.rs` (row trash button on hover,
  context-menu "Remove from scene" and banner "Remove from scene" open the
  prompt instead of acting)

**Interfaces:**
- Produces:
  ```rust
  #[derive(Clone, Debug, Default, PartialEq)]
  pub(crate) struct RemoveTarget { pub clouds: Vec<CloudKey>, pub unresolved: Vec<u64> }
  // CirrusApp field: remove_prompt: Option<RemoveTarget>
  impl CirrusApp {
      pub(super) fn ask_remove(&mut self, target: RemoveTarget); // no-op when empty
      fn remove_dialog(&mut self, ctx: &egui::Context);
      fn apply_remove(&mut self, target: RemoveTarget); // close_cloud per key; unresolved: existing banner retain logic
  }
  pub fn danger_button(label: &str) -> egui::Button<'_>; // theme.rs: ERROR fill, SURFACE text
  // Footer gains `destructive: bool` (false at every existing call site)
  ```
- Names in the title come from `CloudState.name` or the unresolved
  `CloudDto.name`. Width `theme::DIALOG_NARROW`, icon `icons::TRASH`
  (egui-phosphor 0.11 has it).
- `apply_remove` moves the banner's removal logic (`panels.rs:866-870`:
  `unresolved_clouds.retain` plus the `measurements.retain` on persistent
  id) into one place; loaded keys go through `open_manager.close_cloud`.

- [ ] **Step 1: Write the failing tests** (in `dialogs.rs` tests, using a
  harness with `two_cloud_scene()` and no startup error)
  - `trash_button_asks_before_removing`: hover the first row, click the
    "Remove from scene" button → `remove_prompt == Some(RemoveTarget{clouds: [key 1], ..})`,
    cloud count still 2, label `Remove "<name1>" from the scene?` present.
  - `cancel_keeps_and_remove_closes`: Escape → prompt `None`, no detach
    request; ask again, click `Remove` → `open_manager` detach requested for
    key 1 (assert through `take_detach_requests()` or the scene after
    `drain_detach_requests()`).
  - `several_clouds_use_the_plural_copy`: target with both keys → title
    `Remove 2 clouds from the scene?` and the plural body.
  - `remove_dialog_blocks_shortcuts`: with the prompt open, `modal_open()` is
    true.
- [ ] **Step 2: Run** `cargo test -p cirrus-app remove` — expected FAIL.
- [ ] **Step 3: Implement** per Interfaces; the banner Remove builds
  `RemoveTarget{unresolved: vec![id], ..}`.
- [ ] **Step 4: Run** `cargo test -p cirrus-app` — expected PASS (existing
  dialog tests unchanged).
- [ ] **Step 5: Commit** `feat: confirm before removing a cloud from the scene`.

### Task 2: Clouds panel focus and the Delete key

**Files:**
- Modify: `crates/cirrus-app/src/app.rs` (field `clouds_focus: bool`,
  `clouds_rect: egui::Rect`; key handling before `handle_shortcuts`)
- Modify: `crates/cirrus-app/src/app/panels.rs` (`scene_panel` sets
  `clouds_focus = true` on any row click and stores its rect)

**Interfaces:**
- Consumes: `ask_remove`, `RemoveTarget` (Task 1).
- Rules, applied each frame before `handle_shortcuts`: a pointer press whose
  position is outside `clouds_rect` clears `clouds_focus`; Escape clears it;
  when `clouds_focus && !text_focus && !modal` and Delete or Backspace is
  pressed (no modifiers) with `scene.selected_clouds` non-empty, consume the
  key and `ask_remove(RemoveTarget{clouds: selected_clouds.clone(), ..})`.

- [ ] **Step 1: Write the failing tests** (panels.rs tests)
  - `delete_after_a_row_click_asks_to_remove_clouds`: click a cloud row, press
    Delete → `remove_prompt` holds that cloud; points untouched.
  - `backspace_works_like_delete_in_the_panel`.
  - `a_viewport_click_returns_delete_to_points`: click a row, then press the
    pointer at a viewport position (outside `clouds_rect`), press Delete →
    `remove_prompt` is `None` (DeleteSelection path ran or reported "Select
    points first").
  - `escape_clears_panel_focus`.
- [ ] **Step 2: Run** `cargo test -p cirrus-app delete_after backspace_works a_viewport_click escape_clears` — expected FAIL.
- [ ] **Step 3: Implement** the fields and rules.
- [ ] **Step 4: Run** `cargo test -p cirrus-app` — expected PASS.
- [ ] **Step 5: Commit** `feat: remove clouds with Delete from the Clouds panel`.

### Task 3: Tree model and effective visibility

**Files:**
- Create: `crates/cirrus-app/src/cloud_tree.rs` (+ `pub mod cloud_tree;` in `lib.rs`)
- Modify: `crates/cirrus-app/src/scene.rs` (`Scene.tree`, `Scene::shown`,
  `Scene::select_clouds`, keep the tree in step in `add_cloud`/`remove_cloud`)
- Modify every `Scene { .. }` literal: `scene_file.rs:784`, `scene.rs:1527`,
  `app.rs:432`, `view_cube.rs:372`, `tests/scene_roundtrip.rs:84` and `:117`
- Modify the visibility reads to use `scene.shown(cloud)`: `scene.rs:287`
  (`visible_union`), `app.rs:2644`, `app.rs:2691`, `app.rs:2867` (all in
  `update`: cloud views, picking, fitting), `app/clip_tool.rs:271`, `app/export_dialog.rs:53`,
  `app/transform_handles.rs:37`, `app/panels.rs:1481`. Leave the row eye
  (`panels.rs:653`) and `register_tool.rs` (the session sets its own
  visibility) on `view.visible`; so do `Scene::set_visible` (`scene.rs:494`) and the scene
  file's save/restore of the own eye (`scene_file.rs:658`, `:882`).

**Interfaces:**
- Produces:
  ```rust
  #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)] pub struct FolderId(pub u64);
  #[derive(Clone, Debug, PartialEq)]
  pub enum TreeNode { Cloud(u64), Folder(Folder) }      // u64 = persistent cloud id
  #[derive(Clone, Debug, PartialEq)]
  pub struct Folder { pub id: FolderId, pub name: String, pub open: bool,
                      pub visible: bool, pub children: Vec<TreeNode> }
  #[derive(Clone, Copy, Debug, PartialEq, Eq)]
  pub enum NodeRef { Cloud(u64), Folder(FolderId) }
  #[derive(Clone, Copy, Debug, PartialEq, Eq)]
  pub enum Drop { Before(NodeRef), After(NodeRef), Into(FolderId), End }
  #[derive(Clone, Debug, Default, PartialEq)]
  pub struct CloudTree { pub roots: Vec<TreeNode>, next_id: u64 }
  impl CloudTree {
      pub fn from_roots(roots: Vec<TreeNode>) -> Self;        // assigns fresh FolderIds
      pub fn insert(&mut self, cloud: u64);                    // top level, end; no-op if present
      pub fn remove_cloud(&mut self, cloud: u64);
      pub fn order(&self) -> Vec<u64>;                         // depth-first display order
      pub fn hidden_by_folder(&self, cloud: u64) -> bool;      // some ancestor folder has visible == false
      pub fn clouds_in(&self, folder: FolderId) -> Vec<u64>;   // all descendants
      pub fn folder(&self, id: FolderId) -> Option<&Folder>;
      pub fn folder_mut(&mut self, id: FolderId) -> Option<&mut Folder>;
      pub fn new_folder(&mut self, name: &str, containing: &[u64]) -> FolderId; // placed where the first listed cloud was, else top level end
      pub fn remove_folder(&mut self, id: FolderId);           // children lifted into its slot
      pub fn move_node(&mut self, node: NodeRef, to: Drop) -> Result<(), &'static str>; // Err("A folder cannot go inside itself") for self/descendant targets
  }
  impl Scene {
      pub fn shown(&self, cloud: &CloudState) -> bool;   // view.visible && !tree.hidden_by_folder(id)
      pub fn select_clouds(&mut self, keys: &[CloudKey], toggle: bool); // replace, or toggle as a group (all in → remove all; else add missing)
  }
  ```
- `Scene.tree: CloudTree` (`#[derive(Default)]`-friendly). `add_cloud` calls
  `tree.insert(persistent_cloud_id)`; `remove_cloud` calls
  `tree.remove_cloud(..)`. `add_cloud` assigns the persistent id first, then
  inserts. `scene_file::restore_cloud` (`scene_file.rs:857`) does not call
  `add_cloud`; it keeps `saved.id`, so it calls `tree.insert(saved.id)`
  itself, a no-op when the loaded tree already holds the id.

- [ ] **Step 1: Write the failing tests** (`cloud_tree.rs` unit tests and
  `scene.rs` tests)
  - `folder_off_hides_descendants_and_on_restores_own_eyes`: cloud a hidden by
    own eye, b visible, both in folder F inside G; G off → both
    `hidden_by_folder`; G on → `shown(a) == false`, `shown(b) == true`.
  - `new_folder_takes_the_first_clouds_place`: roots [1,2,3], new folder with
    [2,3] → roots [1, Folder{children:[2,3]}].
  - `a_folder_cannot_go_inside_itself`: G contains F; `move_node(Folder(G),
    Into(F))` → `Err`, roots unchanged.
  - `removing_a_folder_lifts_children_in_place`: [1, F{[2, G{[3]}]}, 4] →
    remove F → [1, 2, G{[3]}, 4].
  - `move_reorders_and_nests`: `After`, `Before`, `Into`, `End` each place the
    node as named.
  - `select_folder_selects_descendants_and_toggles_as_a_group`.
  - `folder_hidden_cloud_is_not_fitted_or_drawn`: `fit_selected` ignores it;
    the app's cloud views carry `visible == false` for it (app test).
  - `remove_folder_keeps_selection`.
- [ ] **Step 2: Run** `cargo test -p cirrus-app cloud_tree` and the scene
  tests — expected FAIL.
- [ ] **Step 3: Implement** the module, the Scene field and methods, and the
  listed visibility reads.
- [ ] **Step 4: Run** `cargo test --workspace` — expected PASS.
- [ ] **Step 5: Commit** `feat: add the cloud tree model and folder visibility`.

### Task 4: Scene file

**Files:**
- Modify: `crates/cirrus-app/src/scene_file.rs` (`SceneFileV1.tree`,
  `TreeNodeDto`, snapshot, `scene_from_file`, validation)
- Modify: `crates/cirrus-app/src/app/panels.rs` (banner remove prunes the tree,
  via `apply_remove`)
- Test: `crates/cirrus-app/src/scene_file.rs` tests,
  `crates/cirrus-app/tests/scene_roundtrip.rs`

**Interfaces:**
- Consumes: `CloudTree`, `TreeNode`, `Folder` (Task 3).
- Produces:
  ```rust
  #[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
  #[serde(rename_all = "snake_case")]
  pub enum TreeNodeDto { Cloud(u64), Folder { name: String, open: bool, visible: bool, children: Vec<TreeNodeDto> } }
  // SceneFileV1: #[serde(default)] pub tree: Vec<TreeNodeDto>  (absent in older files)
  ```
- Snapshot writes `scene.tree` as DTOs (unresolved clouds keep their nodes).
  `scene_from_file` builds `CloudTree::from_roots`, then `insert`s every
  `clouds[i].id` missing from the tree (older files open flat).
- Validation (`validate`), messages in the existing field-path style:
  `tree: cloud {id} is not in clouds`, `tree: cloud {id} appears twice`,
  `tree: folder name must not be empty`.

- [ ] **Step 1: Write the failing tests**
  - `tree_round_trips_names_open_and_eyes` (scene_file unit test).
  - `older_scene_without_tree_opens_flat`.
  - Extend `validation_rejects_bad_records_with_field_context` with the three
    tree corruptions (array `[(&str, Corrupt); 19]` becomes `22`).
  - `unresolved_cloud_keeps_its_folder_slot` (scene_roundtrip.rs): save a
    scene with a cloud in a folder, move its octree away, reopen → the node is
    still in the folder; `apply_remove` of the unresolved id removes it.
- [ ] **Step 2: Run** `cargo test -p cirrus-app tree_ older_scene unresolved_cloud_keeps validation_rejects` — expected FAIL.
- [ ] **Step 3: Implement** the DTO, snapshot, load path and validation.
- [ ] **Step 4: Run** `cargo test --workspace` — expected PASS.
- [ ] **Step 5: Commit** `feat: save folders with the scene`.

### Task 5: Folders in the Clouds panel

**Files:**
- Modify: `crates/cirrus-app/src/app/panels.rs` (`scene_panel` draws
  `scene.tree` recursively: disclosure arrow, eye, name, indentation 14 px per
  level; folder rows and their context menus; rename)
- Modify: `crates/cirrus-app/src/app/dock.rs` (`panel_ui`, `Panel::Scene` arm
  `dock.rs:228-240`: an `icons::FOLDER_PLUS` `icon_button` "New folder" next
  to the existing plus at `:236`)

**Interfaces:**
- Consumes: `CloudTree` API, `Scene::select_clouds`, `ask_remove` (Tasks 1, 3).
- Behaviour (spec section 3):
  - Folder click → `select_clouds(keys of clouds_in(folder) that are loaded,
    toggle = Shift or Ctrl)`; row highlighted when all its loaded clouds are
    selected, or when it is an empty folder clicked last (field
    `last_folder: Option<FolderId>`, cleared by any cloud row click).
  - Folder eye toggles `Folder.visible`; arrow toggles `open`; both mark dirty.
  - "New folder" → `new_folder("New folder", selected persistent ids in tree
    order)`, then rename mode on it.
  - Rename: double-click the folder name or context menu "Rename" → inline
    `TextEdit` like `clip_tool.rs:640-652` (state `renaming_folder:
    Option<(FolderId, String)>`); Enter or focus loss commits a non-empty
    trimmed name; Escape cancels.
  - Folder context menu: "Rename", "Remove folder", separator, "Remove clouds
    in folder…" (red, `theme::ERROR`) → `ask_remove` with all loaded keys and
    unresolved ids inside.
  - Cloud rows render where the tree places them; unresolved clouds render in
    their tree slot with the existing banner content.

- [ ] **Step 1: Write the failing tests** (panels.rs tests)
  - `new_folder_wraps_the_selected_clouds`.
  - `clicking_a_folder_selects_its_clouds` (incl. Shift toggle).
  - `folder_eye_hides_its_clouds_but_not_their_eyes`.
  - `rename_commits_on_enter_and_escape_cancels`.
  - `remove_clouds_in_folder_asks_for_all_of_them`.
- [ ] **Step 2: Run** the five tests — expected FAIL.
- [ ] **Step 3: Implement** the rendering and interactions.
- [ ] **Step 4: Run** `cargo test --workspace` — expected PASS.
- [ ] **Step 5: Commit** `feat: show folders in the Clouds panel`.

### Task 6: Drag and drop

**Files:**
- Modify: `crates/cirrus-app/src/app/panels.rs`

**Interfaces:**
- Consumes: `NodeRef`, `Drop`, `CloudTree::move_node` (Task 3).
- Each row (cloud or folder) is a `ui.dnd_drag_source(id, NodeRef, ..)`.
  While a payload is hovering a row: upper third → `Drop::Before(row)`, lower
  third → `Drop::After(row)`, middle of a folder row → `Drop::Into(folder)`
  (middle of a cloud row → `After`); empty space below the last row →
  `Drop::End`. Paint a 2 px `theme::ACCENT` line for Before/After and an
  accent outline for Into. On release call `move_node`; on `Err` set
  `transient_error` to the message. Mark dirty on success.
- Dragging a selected cloud moves only that row (no multi-row drag).

- [ ] **Step 1: Write the failing tests** — kittest drag:
  `harness.drag_at(...)` is not available everywhere; drive the drop through
  a helper `fn drop_rows(&mut self, node: NodeRef, to: Drop)` that the UI
  calls on release, and test it plus one kittest press-move-release on a
  folder row (`get_by_label`, `.hover()`, pointer events) if the harness
  supports it:
  - `dropping_into_a_folder_moves_the_cloud`.
  - `dropping_a_folder_into_its_child_is_refused_with_a_message`.
- [ ] **Step 2: Run** — expected FAIL.
- [ ] **Step 3: Implement** drag sources, drop zones, indicators and
  `drop_rows`.
- [ ] **Step 4: Run** `cargo test --workspace` — expected PASS.
- [ ] **Step 5: Commit** `feat: drag clouds and folders in the Clouds panel`.

### Task 7: Snapshot and docs

**Files:**
- Test: `crates/cirrus-app/src/app/panels.rs` (in-crate ignored snapshot
  `snapshot_clouds_panel_with_folders`, because `two_cloud_scene` is
  `pub(crate)`), PNG `crates/cirrus-app/tests/snapshots/clouds_folders.png`
- Modify: `docs/site/src/interface.md` (Clouds panel: folders, eyes, drag,
  remove and Delete), copy the PNG to `docs/site/src/images/`
- Modify: `docs/README.md` (spec implemented, plan row),
  `docs/plans/done/round-06/PROGRESS.md`

- [ ] **Step 1: Add** the snapshot test with a folder, a subfolder, a hidden
  folder and a top-level cloud; run
  `UPDATE_SNAPSHOTS=1 cargo test -p cirrus-app snapshot_clouds_panel_with_folders -- --ignored`
  and inspect the PNG.
- [ ] **Step 2: Edit** the docs.
- [ ] **Step 3: Gate** — expected PASS; then
  `cargo test -p cirrus-app -- --ignored` (known failures: `performance_popover`,
  two Potree tests needing `tests/fixtures/external/lion.octree`).
- [ ] **Step 4: Commit** `docs: describe folders and quick remove`.
