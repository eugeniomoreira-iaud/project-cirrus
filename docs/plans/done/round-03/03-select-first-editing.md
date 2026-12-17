# Plan 03 — Select-first editing and the class tree

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Replace target-first editing with select-then-act (lasso and plane
build a highlighted selection that the user then deletes, assigns or clears)
and move classes into an always-visible tree with Classes and Deleted groups,
starting from only the classes the data contains.

**Architecture:** `cirrus-core` layers carry an ordered op list (add,
subtract, invert) instead of one shape, and `select` can be limited to a set
of nodes. The renderer gains a per-class colour-override flag for the
highlight. The app holds one Pending layer as the selection, restarts its job
on every change (loaded nodes at once, the rest queued behind earlier jobs),
and commits it to a deletion class or a chosen class. The class table loses
its preset list and gains on-the-fly creation with suggested LAS codes.

**Tech Stack:** Rust, rayon, glam, wgpu/WGSL, egui.

**Spec:** [editing-ux-design.md](../../../specs/done/round-03/editing-ux-design.md)
(amends [editing-classes-design.md](../../../specs/done/round-03/editing-classes-design.md)
sections 5.1 and 6). Plan numbering shifts: filters become plan 04, export
plan 05.

## Global Constraints

- One committed action is one edit layer and one `AddLayer` undo step.
- A Pending layer is never saved and never on the undo stack; nor is its
  temporary "Selection" class entry.
- Only eligible points are selectable: effective class visible and kept by
  the clip box. Inverting an empty selection selects every eligible point.
- Op semantics are Photoshop's: ops fold in order; `Invert` flips the set at
  that point; a plain (no modifier) shape replaces the whole list.
- The selection is cleared only by Esc / Clear, a commit, or a change of the
  selected cloud. Tool switches keep it.
- Deletion class names: `Deleted — Lasso #N`, `Deleted — Plane #N`,
  `Deleted — Selection #N` (mixed shapes or any `Invert`); N is the layer ID.
- Layer magic `CIRLYR02`; scene version stays 3.
- New-class code rule: a name matching a LAS 1.4 R15 standard name
  (case-insensitive) suggests that code and its default colour; otherwise
  the lowest free code in 64–255. Any free code 0–255 may be typed.
- Status copy (exact): `"≥ {n} selected — refining {p} %"` while the job
  runs, `"{n} selected"` when done; `"Layer {id} could not be read: {error}"`;
  `"Code {code} is already used by {name}."`;
  `"Select a cloud to edit."`; `"A lasso needs at least three points."`;
  `"The three points are in a line."`; `"No displayed point there."`;
  `"Assign a class once to use Enter."`.

## Review Focus

- Restarting the selection while its job runs must keep the Pending layer
  and its temporary class (Task 3 test `restart_keeps_the_pending_layer`).
- Saving with a selection pending writes neither the layer nor the
  "Selection" class (Task 3 test `pending_selection_is_not_saved`).
- Ctrl+I on an empty selection selects every eligible point and still skips
  hidden and deleted ones (Task 1 test `invert_of_nothing_selects_eligible`).
- A layer file from a development build (`CIRLYR01`) must not stop the scene
  from opening (Task 3 test `unreadable_layer_file_is_skipped`).
- Creating a class with a code already in use is refused naming the holder
  (Task 4 test `taken_code_is_refused`).

---

### Task 1: Selection ops and node-limited selection (`cirrus-core`)

**Files:**
- Modify: `crates/cirrus-core/src/edits/layer.rs` (`LayerSpec`, magic), `select.rs`, `mod.rs`
- Test: `crates/cirrus-core/tests/edit_select.rs`, `crates/cirrus-core/tests/edit_layers.rs`

**Interfaces:**
- Produces:
  - `pub enum SelectOp { Add(LayerKind), Subtract(LayerKind), Invert }` (serde, Clone, Debug, PartialEq), re-exported from `edits`
  - `LayerSpec { id, ops: Vec<SelectOp>, target, visible, clip }` — `kind` removed
  - `select(octree, spec, effective, nodes: &(dyn Fn(&str) -> bool + Sync), cancel, progress, publish)` — the `order: &[String]` parameter is replaced by `nodes`, a filter of which nodes to visit (all others are skipped and not published); `progress` totals count only visited nodes
- [ ] **Step 1: Write failing tests** in `edit_select.rs`, reusing the 3×3 `grid()` fixture (update existing tests to `ops: vec![SelectOp::Add(kind)]` and `nodes: &|_| true`):
  - `subtract_removes_from_the_selection`: `[Add(WHOLE lasso), Subtract(CENTRE lasso)]` → `r` = `[0,1,2,3,5,6,7,8]`.
  - `invert_flips_the_set_so_far`: `[Add(CENTRE), Invert]` → 8 points without 4; `[Add(CENTRE), Invert, Add(CENTRE)]` → all 9.
  - `invert_of_nothing_selects_eligible`: `[Invert]` with effective class 300 for index 4, visible `[2]` → 8 points without 4.
  - `node_filter_limits_the_visit`: eight-children fixture, `nodes = |n| n == "r3"` → only `r3` published, `members.nodes() == ["r3"]`.
  - In `edit_layers.rs`: round trip with `ops`; a file starting `CIRLYR01` → `read_layer` errors.
- [ ] **Step 2: Run** `cargo test -p cirrus-core --test edit_select --test edit_layers` — Expected: compile FAIL (`SelectOp` missing).
- [ ] **Step 3: Implement.** Per point: eligible check first, then fold `ops` starting from `false` (`Add` → `in || hit`, `Subtract` → `in && !hit`, `Invert` → `!in`). Delete the loaded-first ordering from `select`; the caller splits passes with `nodes`. Magic `CIRLYR02`.
- [ ] **Step 4: Run** `cargo test -p cirrus-core` — Expected: PASS (potree fixture tests may need `scripts/fetch-potree-fixture.sh`; unrelated).
- [ ] **Step 5: Commit** `feat: add selection ops and node-limited selection` with the PROGRESS row.

### Task 2: Colour-override flag for the highlight (`cirrus-render`)

**Files:**
- Modify: `crates/cirrus-render/src/types.rs` (`ClassStyle`), `gpu.rs` (`pack_class_style`, `DEFAULT_CLASS_STYLE`), `points.wgsl`
- Test: `gpu.rs` unit test, `crates/cirrus-render/tests/gpu.rs` (ignored)

**Interfaces:**
- Produces: `ClassStyle { color: [u8; 3], visible: bool, highlight: bool }`. Packing: top byte `0` hidden, `1` visible, `2` visible and drawn in its class colour in every colour mode. `highlight` is ignored when `visible` is false.
- [ ] **Step 1: Write failing tests:** unit `pack_class_style_marks_highlight` (`highlight: true` → top byte 2; `visible: false, highlight: true` → 0). Extend the ignored `class_palette_colours_and_hides_points`: in `ColorMode::Rgb`, set `styles[6].highlight = true` with colour `[0, 255, 0]` → RIGHT pixel `[0, 255, 0]`, LEFT pixel unchanged from the Rgb frame.
- [ ] **Step 2: Run** `cargo test -p cirrus-render pack_class_style` — Expected: FAIL.
- [ ] **Step 3: Implement** the field (update every `ClassStyle` literal; app's `ClassTable::styles` sets `highlight: false` until Task 3), packing, and in the shader take the class colour when `flags.x == 4u || (class_style >> 24u) == 2u`.
- [ ] **Step 4: Run** the gate and `cargo test -p cirrus-render -- --ignored` — Expected: PASS.
- [ ] **Step 5: Commit** `feat: add a class colour override for highlights` with the PROGRESS row.

### Task 3: Pending selection, commit, restore and files (`cirrus-app` state)

**Files:**
- Modify: `crates/cirrus-app/src/edits.rs`, `scene.rs`, `undo.rs`, `classes.rs` (`ClassEntry.highlight`), `scene_file.rs`, `app.rs` (`start_cloud_edits`, `poll_edit_jobs`, `apply_edit` callers)
- Test: `edits.rs` unit tests, `crates/cirrus-app/tests/scene_roundtrip.rs`

**Interfaces:**
- Consumes: Task 1 `SelectOp`, `select(.., nodes, ..)`; Task 2 `ClassStyle.highlight`.
- Produces:
  - `LayerState::Pending`; `ClassEntry.highlight: bool` (`#[serde(skip)]`, default false; `styles()` passes it through)
  - `EditJobs::submit(&mut self, stack: &EditStack, cloud: u64, octree: Arc<Octree>, spec: LayerSpec, loaded: Vec<String>) -> u64` — runs a first pass over `loaded` on its own thread at once, then queues a pass over every other node in the FIFO behind earlier jobs; `Finished` only after both. `EditJobs::restart(&mut self, ...same args)` cancels the layer's passes and submits again **without** emitting `Cancelled` (emits nothing for the cancelled passes)
  - `Scene::selection: Option<u64>` (the Pending layer ID)
  - `Scene::select(&mut self, key: CloudKey, op: SelectOp, replace: bool) -> Result<LayerSpec, String>` — creates the Pending layer and its temp class (`"Selection"`, index from `add_deletion`, `visible: true`, `highlight: true`, colour `theme::ACCENT` RGB) on first use, else appends `op` (clearing first when `replace`); re-reads visible classes and clip; returns the spec to (re)submit
  - `Scene::pop_selection_op(&mut self) -> Option<LayerSpec>` — `None` when the list empties (selection cleared)
  - `Scene::commit_selection(&mut self, target: Option<u32>) -> Option<u64>` — `None` = Delete: temp entry renamed per Global Constraints, `visible: false`, `highlight: false`, `export: false`; `Some(c)` sets `spec.target = c`, removes the temp entry, queues the layer's nodes in `pending_reloads`. Pushes `AddLayer`, sets state Active, clears `selection`
  - `Scene::clear_selection(&mut self)` — removes Pending layer and temp entry, queues reloads, no undo step
  - `EditCommand::Restore { key, layer_id }`; `Scene::restore_edit(&mut self, layer_id: u64)` sets `Undone`, pushes `Restore`; undo of `Restore` sets `Active`; both queue reloads
  - `Scene::add_edit` and `discard_edit` are removed (callers move to the API above)
- [ ] **Step 1: Write failing tests** (in `edits.rs` unless noted; replace the three plan-02 tests):
  - `select_then_delete_is_one_undo_step`: `select(Add plane)`, fill members via `update`, `commit_selection(None)` → class 256 named `Deleted — Plane #1`, hidden; `undo()` → layer `Undone`; `redo()` → `Active`; second `undo()` then `undo()` returns false.
  - `assign_drops_the_temporary_class`: commit with `Some(6)` → no entry ≥ 256, `effective(1, "r", &[2,2,2])` == `[2,6,2]` with member 1, `pending_reloads` non-empty.
  - `restart_keeps_the_pending_layer`: real 1-point octree; `submit`, then `restart` with an extra op before polling; poll to `Finished` → no `Cancelled` event, layer still `Pending`, temp class present.
  - `pop_and_clear`: two ops, `pop_selection_op` → Some, again → None and `selection == None`, temp class gone.
  - `restore_is_undoable`: committed layer, `restore_edit` → `Undone`; `undo()` → `Active`.
  - `loaded_pass_runs_while_an_earlier_job_is_queued`: first job running (big plane on an eight-children octree), second submit with `loaded = ["r3"]` → a `Node { name: "r3" }` event for the second arrives before the first's `Finished`.
  - In `scene_roundtrip.rs`: `pending_selection_is_not_saved` (snapshot with a pending selection has no layer and no class named "Selection"); `unreadable_layer_file_is_skipped` (overwrite a saved `.layer` with `CIRLYR01…` bytes → `open_from` Ok, layer absent, `file.layer_errors == ["Layer 2 could not be read: …"]`, a new `#[serde(skip)] pub layer_errors: Vec<String>` on `SceneFileV1`).
- [ ] **Step 2: Run** `cargo test -p cirrus-app` — Expected: compile FAIL.
- [ ] **Step 3: Implement.** Snapshot skips `Pending` layers and `highlight` entries. `poll_edit_jobs` maps `Failed`/`Cancelled` of a Pending layer to `clear_selection`, of a committed one to the existing discard path (keep it private). The app restarts the selection job when the visible class set or the clip of the selected cloud differs from the Pending spec, and clears the selection when `selected_cloud` changes.
- [ ] **Step 4: Run** gate — Expected: PASS.
- [ ] **Step 5: Commit** `feat: add pending selections with commit and restore` with the PROGRESS row.

### Task 4: Classes on the fly (`cirrus-app` table)

**Files:**
- Modify: `crates/cirrus-app/src/classes.rs`, `scene.rs` (`register_classes`), `scene_file.rs` (validation allows index 0), `app.rs` and test scene literals (`ClassTable::standard()` → `ClassTable::default()`)
- Test: `classes.rs` unit tests, `scene_roundtrip.rs`

**Interfaces:**
- Produces:
  - `ClassTable::default()` empty; `standard()` removed; `from_entries` no longer lays entries over a preset
  - `register_histogram` registers code 0 as `"Never classified"` when its bin > 0; `Scene::register_classes` registers code 0 for a cloud with no classification attribute; existing entries are never changed
  - `pub fn suggest_class(name: &str, table: &ClassTable) -> Option<(u8, [u8; 3])>` — standard match (codes 0–22 by `las_class_name`, case-insensitive, trimmed) if that code is free, else lowest free in 64–255, else `None`
  - `ClassTable::add_class(&mut self, name: &str, code: u8, color: [u8; 3]) -> Result<(), String>` — `user: true`; error `"Code {code} is already used by {name}."`
  - `ClassTable::removable(&self, index: u32, targeted: &[u32], in_data: &[u32]) -> bool` (user entry, not targeted, not in any histogram) and `remove` as today
  - `styles()` drops the `styles[0] = styles[1]` rule
- [ ] **Step 1: Write failing tests:** `table_starts_empty_and_fills_from_data` (histogram with codes 0, 2 → entries `[0, 2]`, names `"Never classified"`, `"Ground"`); `suggests_standard_codes` (`"ground"` → 2, `" High Vegetation "` → 5, `"Facade"` → 64, `"ground"` when 2 is taken → 64); `taken_code_is_refused` (`add_class("X", 2, ..)` after Ground → `Err("Code 2 is already used by Ground.")`); `saved_flags_survive_a_second_cloud` (hide 2, register a histogram with 2 and 6 → 2 still hidden, 6 added). Update scene_roundtrip's v1 case: no class table → `ClassTable::default()`.
- [ ] **Step 2: Run** `cargo test -p cirrus-app classes` — Expected: FAIL.
- [ ] **Step 3: Implement** per Interfaces.
- [ ] **Step 4: Run** gate — Expected: PASS.
- [ ] **Step 5: Commit** `feat: create classes on the fly with suggested codes` with the PROGRESS row.

### Task 5: Class tree (`cirrus-app` UI)

**Files:**
- Create: `crates/cirrus-app/src/app/class_tree.rs`
- Modify: `crates/cirrus-app/src/app/panels.rs` (scene panel calls the tree; remove Properties > Classes and `classes_controls`), `app.rs` (`mod class_tree`)
- Test: unit tests in `class_tree.rs` for the pure helpers

**Interfaces:**
- Consumes: Task 3 `restore_edit`, `commit_selection`; Task 4 `suggest_class`, `add_class`, `removable`.
- Produces:
  - `pub(super) fn group_state(flags: impl Iterator<Item = bool>) -> Option<bool>` — `Some(true)` all on, `Some(false)` all off, `None` mixed (tri-state)
  - `pub(super) fn solo(classes: &mut ClassTable, index: u32)` — that entry visible, every other entry in its group hidden
  - `CirrusApp::class_tree(&mut self, ui: &mut egui::Ui)` — under the cloud list, always shown
- [ ] **Step 1: Write failing tests:** `group_state_is_tri_state` (`[true,true]` → Some(true), `[true,false]` → None, `[]` → Some(false)); `solo_hides_the_rest_of_its_group_only` (solo 2 among Classes {2, 6} and Deleted {256} → 6 hidden, 256 unchanged).
- [ ] **Step 2: Run** — Expected: FAIL.
- [ ] **Step 3: Implement** the tree per spec 6.3: groups **Classes** (index < 256, code order) and **Deleted** (Active layers' deletion entries, newest last); row = eye | swatch | code | name | count (Deleted only, `members.point_count()`) | export icon, using phosphor `EYE`/`EYE_SLASH` and `EXPORT` icons with tooltips; group rows set member flags; Alt-click eye → `solo`; context menus (Assign selection here, Rename, Recolour, Remove when `removable`; Show only this, Restore; Restore all); `[+]` opens the create form (name, code `DragValue` 0–255, colour) prefilled live from `suggest_class`, errors shown inline. The "Selection" temp entry is never listed.
- [ ] **Step 4: Run** gate — Expected: PASS.
- [ ] **Step 5: Commit** `feat: add the class tree` with the PROGRESS row.

### Task 6: Select-first tools, navigation and shortcuts (`cirrus-app` UI)

**Files:**
- Modify: `crates/cirrus-app/src/app.rs` (`EditTool`, `apply_lasso`, `apply_plane`, `plane_pick`, `status_text`, Escape handling), `app/panels.rs` (`TOOLS`, `edit_section` → Selection section, `handle_shortcuts`, `viewport_pill` action bar), `viewport.rs` (modifier capture), `input.rs` (right-drag orbit)
- Test: `crates/cirrus-app/tests/input.rs`, unit tests in `app.rs`

**Interfaces:**
- Consumes: Task 3 selection API.
- Produces: `ViewportInput.right_down: bool` (right-drag orbits in every tool); `ViewportFrame.lasso_modifiers: egui::Modifiers` read at drag start; `pub(crate) fn op_for(kind: LayerKind, modifiers: egui::Modifiers) -> (SelectOp, bool /*replace*/)` (Shift → Add, Alt → Subtract, none → Add + replace).
- [ ] **Step 1: Write failing tests:** `right_drag_orbits` in `tests/input.rs` (`right_down: true, dragging: true` changes yaw); `op_for_maps_modifiers` (none → `(Add, true)`, Shift → `(Add, false)`, Alt → `(Subtract, false)`).
- [ ] **Step 2: Run** — Expected: FAIL.
- [ ] **Step 3: Implement:** rail tool `Select` renamed **Navigate** (tooltip "Navigate: orbit, pan and zoom (Esc)"); lasso release and plane third click call `Scene::select` + `EditJobs::submit`/`restart` with `engine.loaded_nodes(key)`; tolerance field release replaces the last op when it is a plane; remove the Assign-to combo and Apply button; Selection section (top of Properties) and floating action bar show count copy and **Delete**, **Assign to ▾**, **New class from selection…** (opens Task 5's form, then assigns), **Clear**; shortcuts L, P, Delete/Backspace, Enter (last assigned class, else the hint copy), Ctrl+I (append `Invert`), Esc (clear selection first, then leave tool), Ctrl+Z pops the last op while a selection is pending; every no-op reason from Global Constraints goes to the status line; job progress and Cancel live in the status bar.
- [ ] **Step 4: Run** gate and `cargo test -p cirrus-render -- --ignored` — Expected: PASS.
- [ ] **Step 5: Manual smoke** (owner): lasso a tree → highlight; Shift-lasso adds, Alt-lasso subtracts, Ctrl+I inverts; orbit with right-drag keeps it; Delete → gone, `Deleted — Lasso #N` row with count; Restore → back, Ctrl+Z → gone; plane on a wall, tolerance 0.02, Assign to a new class "Building" (code 6 suggested) → wall in its colour in Classification mode; save, reopen → intact; export toggles on Deleted group off.
- [ ] **Step 6: Commit** `feat: make editing select-first` with the PROGRESS row (`smoke pending` until Step 5 passes).
