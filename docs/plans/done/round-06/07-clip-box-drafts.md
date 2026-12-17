# Plan 07 — Clip box drafts and cloud box yaw

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Opening the Clip tool starts a draft of one box that ends only with
Save (one undo step, a saved row, outline hidden) or is thrown away by every
other exit; a cloud box turns like the scene box, and selections, filters and
registration respect its yaw.

**Architecture:** Approach B of the spec: the draft edits the real box. The
`UndoStack` keeps the draft's commands in their own list above the normal
history, so undo cannot cross the draft start, the 128 bound never drops a
draft step, and Save folds the list into one `Group`. The app holds the draft
(`ClipEdit.draft`) and opens or discards it in `set_tool`, the only writer of
`self.tool`. In `cirrus-core` the cloud box becomes `CloudClip` (bounds, keep
inside, yaw), whose serde shape reads the old `[min, max, keep_inside]` array
as an unturned box.

**Tech Stack:** Rust, egui 0.33.3, egui_kittest, serde / serde_json, glam.

**Spec:** [clip-box-drafts.md](../../../specs/done/round-06/clip-box-drafts.md)
(amends [clip-box.md](../../../specs/done/round-06/clip-box.md))

## Global Constraints

- Every exit other than Save (Cancel, Esc with no drag in progress, switching
  tool, closing the app window) restores the box to what it was when the tool
  opened; a box that did not exist disappears.
- Undo never crosses the draft start, including `App::undo`'s pending
  selection and handle-session paths.
- Save: one undo step (`EditCommand::Group`) pushed straight onto the history,
  box Active on and Shown off, tool back to Navigate. A draft with no steps
  pushes no undo step but still adds or overwrites its saved row.
- Saved boxes stay outside undo; undoing a Save removes the box and keeps its
  row.
- Copy, exactly: Box choice and blocked Edit hint `Save or cancel this box
  first`; refused scene save `Save or cancel the clip box first`; scene draft
  with no visible cloud `Show a cloud to fit a box`; default name `Box N`
  (lowest unused N ≥ 1); Boxes row for a box no row matches `Unsaved box`;
  Boxes panel caption `Click a row to apply or remove its box.`
- Layers and registration records saved before this plan load as unturned
  boxes. No `SCENE_VERSION` bump, no layer `MAGIC` bump. `cirrus-core` gains
  no dependency and no feature; its public `LayerSpec.clip`, `Region.clip`
  and `edits::eligible` change type.
- Windows and macOS: no platform-specific code.
- Each task commit updates `docs/plans/done/round-06/PROGRESS.md` (status, short SHA).
- Gate: `cargo fmt --all --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace`.
  Task 1 also runs `cargo test --workspace -- --ignored` (format and rendering).

## Rulings on the spec

- **Cloud box shape.** Spec 6 says layers store "the full box frame … as the
  scene box already is" (`ClipFrame` rows). This plan stores the box in the
  cloud frame, `CloudClip { min, max, keep_inside, yaw }`, and builds the
  `ClipFrame` for each test. Same test; the registration report and the Fine
  align overlap box need bounds, which rows do not give back; and serde reads
  the old tuple array into it with `yaw` defaulted (verified in
  serde_derive 1.0.230 `deserialize_seq`), so no compatibility code. Code
  finding the spec missed: registration's `Region.clip` uses the same tuple
  and is saved in scene files (`RegistrationRecord`), so it changes too.
- **Draft marker.** Spec 8 asks for a marker inside the stack. The draft's
  commands live in a separate list inside `UndoStack`: it survives the bound
  and cloud filtering as required, and needs no new `EditCommand` variant.
- **Clean state.** Every discard (not only closing) puts the scene's revision
  back to the draft start when nothing outside the draft changed the scene
  meanwhile; otherwise the scene stays dirty.
- **"Has changes"** means draft steps beyond the opening ones (Fit, an Edit's
  recall, showing a hidden outline) or a pending preview.
- **Name prompt.** The Clip window shows a name field prefilled `Box N` next to
  Save, rather than a second step after Save.
- **Edit on another box's row during a draft** is a target switch: allowed
  when the draft has no changes (the draft moves), disabled with the hint
  otherwise.
- **Draft's cloud removed, or scene replaced:** the draft is dropped without
  undoing and the tool returns to Navigate.
- **Esc in the Clip tool** goes drag, align pick, draft; it no longer clears a
  pending point selection first.
- **Redo.** Opening on a target with no box pushes the opening Fit, which
  clears redo like any edit; the spec's "no draft edits keeps redo" holds for
  drafts on an existing box.
- **Fine align overlap box** is not cut by a turned clip box (sampling reads
  more nodes; `in_region` still applies the yaw).

## Review Focus

- Ctrl+Z during a draft with a pending lasso selection: the box steps back to
  the draft start and stops; the selection keeps its ops. Test in Task 3.
- Deleting a saved row above the row being edited, then Save: the edited row
  is overwritten, not its neighbour. Test in Task 5.
- A non-undoable change during a draft (cloud rename, folder change), then
  Cancel: the scene stays dirty, so closing still asks. Test in Task 2.
- More than 128 steps in one draft, then Cancel: the box returns exactly; the
  history before the draft is intact. Test in Task 2.
- The draft's cloud removed from the scene mid-draft: no panic, tool back to
  Navigate, no draft left in the history. Test in Task 3.

---

### Task 1: Cloud box yaw in selections, filters and registration

**Files:**
- Modify: `crates/cirrus-core/src/edits/layer.rs` (`CloudClip`, `LayerSpec.clip`),
  `crates/cirrus-core/src/edits/mod.rs` (re-export),
  `crates/cirrus-core/src/edits/select.rs` (`eligible`, `select_node`),
  `crates/cirrus-core/src/register/sample.rs` (`Region.clip`, `in_region`),
  `crates/cirrus-core/src/register/align.rs` (`overlap_box`)
- Modify: `crates/cirrus-render/src/types.rs` (`ClipBox::cloud_clip`)
- Modify: `crates/cirrus-app/src/scene.rs` (`refresh_selection` ~1009),
  `crates/cirrus-app/src/edits.rs` (`eligible_mask`, `FilterKey`, filter
  eligibility ~747), `crates/cirrus-app/src/register_tool.rs` (`clip_of`, drop
  the `Clip` alias, `RefineInput.clip`, `Eligibility.clips`),
  `crates/cirrus-app/src/registration.rs` (`region_text`)
- Test: `crates/cirrus-core/tests/edit_select.rs`,
  `crates/cirrus-render/tests/picking_gpu.rs`, unit tests in the files above

**Interfaces:**
- Produces:
  ```rust
  // cirrus_core::edits (layer.rs). Field order is load-bearing: the old
  // `[min, max, keep_inside]` array deserializes into it with yaw = 0.
  #[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
  pub struct CloudClip {
      pub min: [f64; 3],
      pub max: [f64; 3],
      pub keep_inside: bool,
      /// Radians about the cloud frame's Z through the box centre.
      #[serde(default)]
      pub yaw: f64,
  }
  impl CloudClip { pub fn frame(&self) -> ClipFrame; } // ClipFrame::new(min, max, yaw, IDENTITY_ROWS, keep_inside)
  // LayerSpec.clip: Option<CloudClip>; Region.clip: Option<CloudClip>
  pub fn eligible(visible: &HashSet<ClassIndex>, clip: Option<&ClipFrame>,
                  scene_clip: Option<&ClipFrame>, p: [f64; 3], class: ClassIndex) -> bool;
  // cirrus-render
  impl ClipBox { pub fn cloud_clip(&self) -> CloudClip; } // ignores active and shown
  // cirrus-app
  pub fn eligible_mask(stack: &EditStack, cloud: u64, visible: &HashSet<ClassIndex>,
                       clip: Option<CloudClip>, node: &str, data: &NodeData) -> Vec<bool>;
  // FilterKey's fourth element and RefineInput.clip: Option<CloudClip>
  ```
- Callers that test many points build `frame()` once per node or per call
  (`select_node`, the filter closure in `edits.rs`, `eligible_mask`);
  `in_region` builds it per point.
- `overlap_box` cuts only by `clip.filter(|c| c.keep_inside && c.yaw == 0.0)`,
  with a `ponytail:` comment naming the ceiling (turned boxes read the whole
  overlap).
- `region_text` adds `, turned {:.1}°` (degrees) after the max when
  `yaw != 0.0`; unturned output is unchanged.

- [ ] **Step 1: Write the failing tests**
  - `legacy_clip_tuples_load_unturned` (layer.rs):
    `serde_json::from_str::<CloudClip>("[[-1,-1,-1],[1,1,1],true]")` ==
    `CloudClip { min: [-1.0; 3], max: [1.0; 3], keep_inside: true, yaw: 0.0 }`;
    a `LayerSpec` from
    `{"id":1,"ops":[],"target":2,"visible":[2],"clip":[[0,0,0],[1,1,1],false]}`
    has `clip == Some(CloudClip { min: [0.0; 3], max: [1.0; 3], keep_inside: false, yaw: 0.0 })`
    and `scene_clip == None`; a `CloudClip` with `yaw: 0.5` round-trips
    through `to_string` / `from_str`.
  - `selection_respects_a_turned_clip_box` (edit_select.rs, `grid()`): clip
    `min [-0.75, -0.1, -1.0]`, `max [0.75, 0.1, 1.0]`, keep inside, yaw 0 →
    indices `[3, 4, 5]`; yaw `FRAC_PI_2` → `[1, 4, 7]`. Update
    `selection_respects_clip_box` to `CloudClip` (same expected indices).
  - `in_region_uses_the_clip_yaw` (sample.rs): the box above with yaw
    `FRAC_PI_2` → `in_region([0.0, 0.5, 0.0])` true, `in_region([0.5, 0.0, 0.0])`
    false; `Region` from `{"ops":[],"clip":[[0,0,0],[1,1,1],false]}` has yaw 0.
  - `eligible_mask_drops_hidden_classes_and_clipped_points` (app edits.rs):
    keep the existing case; add clip `min [-1.0, -0.1, -1.0]`, `max [1.0, 0.1, 1.0]`,
    keep inside, yaw `FRAC_PI_2`, class 2 visible → `[0.0, 0.5, 0.0]` true,
    `[0.5, 0.0, 0.0]` false.
  - `cache_misses_when_clip_or_lower_layers_change`: after the existing clip
    step, setting only `yaw: 0.5` on the layer's clip makes `run` return true.
  - `refresh_selection_captures_the_cloud_box_yaw` (scene.rs): pending
    selection on cloud 1, `set_clip(key, Some(ClipBox { yaw: 0.5, ..box }))`
    → `refresh_selection().unwrap().clip.unwrap().yaw == 0.5`; a second call
    returns `None`.
  - `region_takes_shapes_and_the_clip_box` (register_tool.rs): the box carries
    `yaw: 0.5`; the region's clip equals `Some(box.cloud_clip())`.
  - `region_text_names_a_turned_box` (registration.rs): yaw 0.5 → text
    contains `, turned 28.6°, keeping inside.`
  - `real_adapter_hides_points_in_a_turned_cloud_box` (picking_gpu.rs,
    `#[ignore = "requires a real graphics adapter"]`): copy of
    `real_adapter_hides_points_in_a_turned_scene_box` on `harness.cloud.clip`
    (the cloud has an identity transform, so the same expectations hold).
- [ ] **Step 2: Run** `cargo test --workspace -- legacy_clip selection_respects in_region_uses eligible_mask cache_misses refresh_selection_captures region_t` — expected FAIL (compile errors on `CloudClip`).
- [ ] **Step 3: Implement** per Interfaces.
- [ ] **Step 4: Run** the gate, then `cargo test --workspace -- --ignored`
  — expected PASS (the GPU test passes at once: `gpu.rs` ~1932 already turns
  the cloud box through `ClipBox::frame`; known ignored failures:
  `performance_popover`, two Potree tests needing
  `tests/fixtures/external/lion.octree`).
- [ ] **Step 5: Commit** `feat: respect a turned cloud box in selections, filters and registration`.

### Task 2: Draft steps in the undo history

**Files:**
- Modify: `crates/cirrus-app/src/undo.rs`
- Modify: `crates/cirrus-app/src/scene.rs` (draft methods next to `undo`/`redo`)

**Interfaces:**
- Produces:
  ```rust
  // undo.rs
  /// What a closed draft leaves.
  pub struct Draft {
      /// Commands recorded since the start, oldest first.
      pub commands: Vec<EditCommand>,
      /// Scene revision when the draft began.
      pub revision: u64,
      /// Pushes, undos and redos the draft saw.
      pub ops: u64,
  }
  impl UndoStack {
      pub fn begin_draft(&mut self, revision: u64); // no-op while one is open
      pub fn draft_len(&self) -> Option<usize>;      // None without a draft
      pub fn end_draft(&mut self) -> Option<Draft>;  // clears redo when ops > 0
  }
  // scene.rs
  impl Scene {
      pub fn begin_draft(&mut self);   // commit_preview, then history.begin_draft(self.revision)
      pub fn discard_draft(&mut self); // see below
      pub fn save_draft(&mut self);    // commit_preview, end_draft, push Group(commands) when non-empty
  }
  ```
- While a draft is open: `push` appends to the draft list (redo cleared, no
  bound); `undo` pops only from it (`None` when empty: the floor); `redo` moves
  onto it; each counts one op. `can_undo` reads the draft list.
  `remove_layer` and `remove_cloud` filter it too.
- `discard_draft`: `cancel_preview`; `end_draft`; `apply(command, true)` for
  each command newest first; then if `self.revision == draft.revision + draft.ops`
  set `self.revision = draft.revision`, else `mark_dirty()` when any command
  was undone. Dropping a draft without undoing is
  `scene.history.end_draft()` (no Scene method).

- [ ] **Step 1: Write the failing tests**
  - `draft_undo_stops_at_the_floor` (undo.rs): push A; `begin_draft(0)`; push
    B, C; `undo()` → C, `undo()` → B, `undo()` → `None`, `can_undo()` false;
    `end_draft()` → `commands` empty, `ops == 4`, `can_redo()` false; then
    `undo()` returns A.
  - `draft_survives_the_bound_and_cloud_removal`: 127 commands on cloud `old`;
    `begin_draft(0)`; 130 Scene commands → `draft_len() == Some(130)`,
    `undo.len() == 127`; `remove_cloud(old)` → `undo.len() == 0`,
    `draft_len() == Some(130)`.
  - `an_untouched_draft_keeps_redo`: push A, `undo()`, `begin_draft(0)`,
    `end_draft()` → `ops == 0`, `can_redo()` true.
  - `discard_draft_restores_the_box_and_the_clean_state` (scene.rs,
    `two_cloud_scene`): `saved_revision = revision`; `begin_draft`; `set_box`
    Scene to b1 then b2; `undo()`; `redo()`; `discard_draft()` →
    `scene_clip == None`, `!is_dirty()`, `!history.can_undo()`.
  - `outside_changes_keep_the_scene_dirty_after_a_discard`: clean; begin;
    `set_box` b1; `mark_dirty()` (stands for a rename); discard →
    `scene_clip == None`, `is_dirty()`.
  - `a_long_draft_discards_exactly`: `set_box` b0 before the draft; begin; 140
    `set_box` steps with distinct boxes; discard → `scene_clip == Some(b0)`,
    `undo_len() == 1`.
  - `save_draft_leaves_one_undo_step`: begin; three distinct `set_box`;
    `save_draft()` → `undo_len() == 1`; `undo()` → `scene_clip == None`;
    `redo()` → the third box.
  - `save_with_no_steps_pushes_nothing`: box b0 set before; begin; save →
    `undo_len() == 1` (only b0's step).
  - `discard_cancels_a_pending_preview`: begin; `preview_box(Scene, Some(b1))`
    uncommitted; discard → `scene_clip == None`, `undo_len() == 0`.
- [ ] **Step 2: Run** `cargo test -p cirrus-app draft` — expected FAIL.
- [ ] **Step 3: Implement** per Interfaces.
- [ ] **Step 4: Run** the gate — expected PASS.
- [ ] **Step 5: Commit** `feat: keep clip draft steps above an undo floor`.

### Task 3: Clip draft lifecycle

**Files:**
- Modify: `crates/cirrus-app/src/app/clip_tool.rs` (`ClipDraft`, draft
  methods, `next_box_name`, start of `clip_dialog` for the removed cloud)
- Modify: `crates/cirrus-app/src/app/panels.rs` (`set_tool` ~131)
- Modify: `crates/cirrus-app/src/app.rs` (`undo` ~1415, `undo_pops_selection`,
  `command_state` SaveScene arm, `escape_idle` ~2529 and the Esc branch
  ~2593, `continue_close` ~1581, `finish_scene_replace` ~2134)

**Interfaces:**
- Consumes: `Scene::begin_draft`, `discard_draft`, `save_draft`,
  `UndoStack::draft_len`, `end_draft` (Task 2).
- Produces:
  ```rust
  pub(crate) struct ClipDraft {
      /// The Boxes row an Edit opened, overwritten by Save.
      pub saved: Option<usize>,
      /// Draft steps the opening made (Fit, recall, showing the outline).
      opening: usize,
  }
  // ClipEdit gains `pub draft: Option<ClipDraft>` and
  // `pub(super) fn dragging(&self) -> bool`.
  pub(crate) fn next_box_name(saved: &[SavedBox]) -> String; // "Box N", lowest unused N >= 1
  impl CirrusApp {
      /// Opens a draft on `clip_edit.target`: begins the scene draft, then
      /// recalls row `saved` (Active and Shown on), or fits a box when the
      /// target has none, or shows a hidden outline; records `opening`; sets
      /// `save_name` to `next_box_name` when `saved` is None.
      pub(super) fn begin_clip_draft(&mut self, saved: Option<usize>);
      pub(super) fn clip_draft_changed(&self) -> bool; // draft_len > opening || scene.preview.is_some()
      /// Clears drag and align, then `scene.discard_draft()`. No-op without a draft.
      pub(super) fn discard_clip_draft(&mut self);
      /// `set_box` with Active on and Shown off, `scene.save_draft()`, then
      /// overwrite row `saved` or push a `SavedBox` named `save_name.trim()`;
      /// mark dirty; draft None; `set_tool(Tool::Navigate)`. No-op without a box.
      pub(super) fn save_clip_draft(&mut self);
      /// Refused (false) while the draft has changes; else discards it and
      /// opens one on `target`.
      pub(super) fn move_clip_draft(&mut self, target: ClipTarget, saved: Option<usize>) -> bool;
  }
  ```
- `set_tool`: when the old tool is Clip, `discard_clip_draft()` first; when
  the new tool is Clip, `clip_edit.target = scene.selected()` cloud or Scene,
  then `begin_clip_draft(None)`.
- `App::undo`: while `clip_edit.draft` is Some, only `scene.undo()` (+
  `refresh_pending`). `undo_pops_selection` is false during a draft, so the
  Undo command state follows the floor.
- `command_state`: `SaveScene | SaveSceneAs` → `Err("Save or cancel the clip box first")` during a draft.
- Esc: `escape_idle` also needs `!self.clip_edit.dragging()`; the idle-Esc
  branch, before ClearSelection, in the Clip tool takes `clip_edit.align` if
  set, else `set_tool(Tool::Navigate)`.
- Close: in `continue_close`'s first branch, `set_tool(Tool::Navigate)` when
  the tool is Clip, before `proceed`.
- Scene replace: `finish_scene_replace` sets `clip_edit.draft = None`, then
  `set_tool(Tool::Navigate)` if the tool is Clip.
- Removed cloud: at the top of `clip_dialog`, a draft whose target is a
  closed cloud → `scene.history.end_draft()`, draft None,
  `set_tool(Tool::Navigate)`.

- [ ] **Step 1: Write the failing tests** (clip_tool.rs tests;
  `two_cloud_scene`, `selected_clouds.clear()` for a scene draft; neither
  cloud has a box)
  - `next_box_name_takes_the_lowest_free_number`: rows `Box 1`, `Box 3`,
    `Nave` → `"Box 2"`; no rows → `"Box 1"`.
  - `opening_fits_a_scene_box_and_leaving_removes_it`: `set_tool(Clip)` →
    `scene_clip.is_some()`, target Scene, `save_name == "Box 1"`;
    `set_tool(Navigate)` → `scene_clip == None`, `undo_len() == 0`.
  - `one_selected_cloud_opens_its_box`: `select_only(k1)`; open → target
    `Cloud(k1)`, cloud 1 `view.clip.is_some()`.
  - `save_adds_one_row_and_one_undo_step`: open; `set_box` a moved box;
    `save_clip_draft()` → one row named `Box 1` whose bounds equal the live
    box; live `active && !shown`; tool Navigate; `undo_len() == 1`;
    `undo()` → `scene_clip == None`, still one row.
  - `every_exit_restores_the_earlier_box`: before opening, `set_box` b0 and
    keep `undo_len()` (1) and `can_redo()`; for each exit — `set_tool(Measure)`,
    Esc (`harness.key_press(Escape)`, `run`), close (push
    `egui::ViewportEvent::Close` into
    `harness.input_mut().viewports.entry(egui::ViewportId::ROOT).or_default().events`,
    `step`) — open, `set_box` b1, exit → `scene_clip == Some(b0)`,
    `undo_len() == 1`, tool not Clip. After the close exit on a scene that was
    clean at open: `unsaved_prompt.is_none()`.
  - `escape_cancels_the_align_pick_before_the_draft`: open;
    `clip_edit.align = Some(vec![])`; Esc → align `None`, tool Clip, box kept;
    Esc → tool Navigate, `scene_clip == None`.
  - `undo_stops_at_the_draft_start`: `select_only(k1)`; pending selection
    (`scene.select(k1, SelectOp::Add(LayerKind::Plane(PlaneGeometry { point: [0.0; 3], normal: [0.0, 0.0, 1.0], tolerance: 0.01 })), true)`);
    `set_box(Scene, Some(s0))`; open (target `Cloud(k1)`); one `set_box` on
    it; `undo()` ×3 → cloud 1 box `None` (the Fit undone), `scene_clip ==
    Some(s0)`, the selection's op count unchanged,
    `command_state(Command::Undo) == Err("Nothing to undo")`.
  - `switching_target_with_changes_is_refused`: open on the scene; `set_box`
    b1; `move_clip_draft(Cloud(k1), None)` → false, target Scene, box b1.
    Unchanged: open with k1 selected; `select_only(k2)`; `run` → target
    `Cloud(k2)`, cloud 1 box `None`, cloud 2 box `Some`.
  - `scene_save_is_refused_during_a_draft`: open →
    `command_state(Command::SaveScene) == Err("Save or cancel the clip box first")`.
  - `removing_the_drafts_cloud_drops_the_draft`: open on k1;
    `scene.remove_cloud(k1)`; `run` → tool Navigate, `clip_edit.draft.is_none()`,
    `history.draft_len() == None`.
  - `a_pending_typed_value_is_saved_or_cancelled`: open;
    `preview_box(Scene, Some(b1))` uncommitted; `save_clip_draft()` → row
    bounds `== b1.bounds`, `undo_len() == 1`. Again with `set_tool(Navigate)`
    instead → `scene_clip == None`.
- [ ] **Step 2: Run** `cargo test -p cirrus-app -- next_box_name opening_ one_selected save_adds every_exit escape_cancels undo_stops switching_target scene_save removing_the_drafts a_pending_typed` — expected FAIL.
- [ ] **Step 3: Implement** per Interfaces. Update
  `clip_window_creates_moves_and_undoes_the_scene_box`: the box exists on
  opening, so drop the Create click; `undo()` after `+X` returns the fitted
  box.
- [ ] **Step 4: Run** the gate — expected PASS.
- [ ] **Step 5: Commit** `feat: open clip box edits as drafts that Save keeps`.

### Task 4: Clip window — Save, Cancel and cloud box turning

**Files:**
- Modify: `crates/cirrus-app/src/app/clip_tool.rs` (`clip_dialog`,
  `clip_align_pick`, `grip_at` call)
- Modify: `crates/cirrus-app/src/clip_handles.rs` (`grip_at` loses
  `turnable`; tests updated)

**Interfaces:**
- Consumes: `ClipDraft`, `clip_draft_changed`, `save_clip_draft`,
  `discard_clip_draft`, `move_clip_draft` (Task 3).
- `clip_dialog`:
  - Box choice inside `add_enabled_ui(!changed)`, disabled hint `Save or
    cancel this box first`; the Cloud option shows the pinned cloud when the
    target is one. A choice change calls `move_clip_draft(target, None)`.
    Following the selection (target is a cloud, selection differs) also goes
    through `move_clip_draft`, so a changed draft stays pinned.
  - Yaw °, Turn and Align to wall show for both targets.
  - No box: `Show a cloud to fit a box` when the target is the scene and no
    cloud is shown, else today's `No box yet.` and `Create around the clouds`.
    The rest of the window still draws the bottom row.
  - Bottom row: when `draft.saved` is None, a name `TextEdit` on
    `clip_edit.save_name`; then `theme::primary_button("Save")` and
    `Cancel`. Save is disabled with no box (hover `Create a box first`) or an
    empty trimmed name (hover `Type a name first`). Save →
    `save_clip_draft()`; Cancel → `set_tool(Tool::Navigate)`.
- `clip_align_pick`: works on `clip_edit.target`; both picked world points go
  through `clip_frame(target)?.inverse()` before `wall_yaw`; sets that
  target's box.
- `grip_at(clip, frame_to_world, camera, viewport, pixel, back, radius)`:
  vertical edges always grab (every caller passed true for the scene box and
  the drag math already works in the box's frame).

- [ ] **Step 1: Write the failing tests** (clip_tool.rs, clip_handles.rs)
  - `save_and_cancel_buttons_end_the_draft`: open on the scene; click `Save`
    → one row `Box 1`, tool Navigate; open; click `+X` (first); click
    `Cancel` → box equals the saved row's box, tool Navigate.
  - `save_is_off_without_a_box`: open; click `Remove` → the `Save` button is
    disabled.
  - `a_scene_without_shown_clouds_cannot_fit`: both clouds
    `view.visible = false`; open → label `Show a cloud to fit a box`, `Save`
    disabled, `scene_clip == None`.
  - `the_box_choice_is_locked_while_the_draft_has_changes`: open on the
    scene; `set_box` b1; click `Cloud` → target still Scene.
  - `a_cloud_box_turns_from_the_window`: open on k1; labels `Yaw °` and
    `Align to wall` present; click the Turn `+` → cloud 1 box yaw
    `== 15f64.to_radians()` (±1e-12).
  - `align_to_wall_reads_points_in_the_cloud_frame`: cloud 1 rotation
    `DQuat::from_rotation_z(FRAC_PI_2)`; open on k1; `clip_edit.align =
    Some(vec![])`; `clip_align_pick` with hits at local `(0, 0, 0)` and
    `(0, 1, 0)` on k1 → cloud box yaw `== FRAC_PI_2` (±1e-9). (In world
    frame the wall runs along -X, which would give 0.)
  - `an_edge_of_a_moved_box_is_grabbed` (clip_handles.rs): frame
    `DMat4::from_translation(DVec3::new(10.0, 0.0, 0.0))`, pixel of world
    `(11, 1, 1)` from `top()` → `Some(Grip::Edge(3))`.
- [ ] **Step 2: Run** `cargo test -p cirrus-app -- save_and_cancel save_is_off a_scene_without the_box_choice a_cloud_box align_to_wall an_edge_of` — expected FAIL.
- [ ] **Step 3: Implement** per Interfaces; `snapshot_clip_dialog` drops its
  Create click (the PNG is refreshed in Task 6).
- [ ] **Step 4: Run** the gate — expected PASS.
- [ ] **Step 5: Commit** `feat: save or cancel in the Clip window and turn cloud boxes`.

### Task 5: Boxes panel — applied and unsaved boxes

**Files:**
- Modify: `crates/cirrus-app/src/app/clip_tool.rs` (`boxes_section`,
  `SavedAction`)

**Interfaces:**
- Consumes: `ClipDraft.saved`, `clip_draft_changed`, `move_clip_draft`,
  `next_box_name` (Task 3).
- Produces:
  ```rust
  /// Whether `saved` is the live box of its target: bounds, yaw and keep
  /// inside equal; Shown and Active ignored.
  fn applied(saved: &ClipBox, live: Option<ClipBox>) -> bool;
  enum SavedAction { Toggle(usize), Outline(usize), Edit(usize), Rename(usize, String),
                     Delete(usize), RemoveUnsaved(ClipTarget), SaveUnsaved(ClipTarget) }
  ```
- Removed: the name field, `Save current`, the Update button and
  `SavedAction::Update`/`Recall`. Caption `Click a row to apply or remove its box.`
- Row click (`Toggle`): applied → `set_box(target, None)`; else recall as
  today (Active and Shown on). Applied rows draw selected
  (`Button::selectable(true, ..)`).
- Eye (`icons::EYE` / `icons::EYE_SLASH`, hover `Outline`), enabled on applied
  rows: `set_box` with `shown` flipped.
- `Unsaved box` row for the scene and each open cloud whose live box is
  active and matched by no row, except the draft's target: owner label, a
  `TRASH` button (hover `Remove the box`) and a `FLOPPY_DISK` button (hover
  `Save the box`, pushes a row named `next_box_name`, box as it is).
- During a draft, rows of the draft's target disable Toggle, eye, Edit and
  Delete (Rename stays). Edit on other rows is disabled with `Save or cancel
  this box first` while `clip_draft_changed()`.
- Every icon button of the panel (eye, Edit, Rename, Delete, the two
  `Unsaved box` buttons) sets `widget_info` labelled with its hover text, as
  the Clouds row trash does (`panels.rs:927`), so tests find them by label.
- Edit: `set_tool(Tool::Navigate)` (discards an unchanged draft), select the
  row's cloud, `run_command(Command::Tool(Tool::Clip))`, then
  `move_clip_draft(target, Some(index))`.
- Delete of row `j` with `draft.saved == Some(s)` and `j < s` decrements `s`.

- [ ] **Step 1: Write the failing tests** (clip_tool.rs; replace
  `boxes_tab_saves_and_recalls_the_scene_box`)
  - `rows_toggle_their_box`: rows `A` (box a) and `B` (box b), both scene;
    `scene_clip = Some(ClipBox { shown: false, ..a })`; click `A` →
    `scene_clip == None`; click `B` → bounds `== b.bounds`, active.
  - `the_eye_toggles_the_applied_outline`: row `A` applied with shown false;
    click `Outline` → `scene_clip.unwrap().shown`.
  - `an_unsaved_box_can_be_saved_or_removed`: `scene_clip = Some(c)`, no rows
    → label `Unsaved box`; click `Save the box` → one row `Box 1`, no
    `Unsaved box`; set `scene_clip = Some(c2)`; click `Remove the box` →
    `scene_clip == None`.
  - `the_drafts_rows_are_disabled`: scene row `A`, cloud row `C` for k2; open
    on the scene → button `A` disabled, `C` enabled, no `Unsaved box` label.
  - `edit_then_save_overwrites_the_row`: row `Nave` (scene, box a); click
    `Edit: recall it in the Clip tool` → tool Clip, `draft.saved == Some(0)`;
    `set_box` moved box m; `save_clip_draft()` → one row named `Nave`, bounds
    `== m.bounds`. Again with Cancel instead → `scene_clip` back to what it
    was before Edit.
  - `deleting_a_row_above_keeps_the_edited_row`: rows `[C (k2), Nave (scene)]`;
    Edit `Nave`; delete `C`; `set_box` m; save → rows `[Nave]` with bounds
    `== m.bounds`.
  - `edit_is_refused_while_the_draft_has_changes`: open on the scene;
    `set_box` b1; cloud row `C`'s Edit is disabled.
- [ ] **Step 2: Run** `cargo test -p cirrus-app -- rows_toggle the_eye an_unsaved the_drafts_rows edit_then_save deleting_a_row edit_is_refused` — expected FAIL.
- [ ] **Step 3: Implement** per Interfaces.
- [ ] **Step 4: Run** the gate — expected PASS.
- [ ] **Step 5: Commit** `feat: show applied and unsaved boxes in the Boxes panel`.

### Task 6: Docs and snapshots

**Files:**
- Test: `crates/cirrus-app/tests/ui_snapshots.rs` (`clip_tool`),
  `crates/cirrus-app/src/app/clip_tool.rs` (`snapshot_clip_dialog`); PNGs in
  `crates/cirrus-app/tests/snapshots/`
- Modify: `docs/site/src/tools/clip.md` (editing as a draft with Save and
  Cancel, Esc order, cloud box Yaw/Turn/Align to wall/edge drag, Boxes panel
  rows, eye, `Unsaved box`; remove Save current and Update), copy
  `clip_tool.png` to `docs/site/src/images/`
- Modify: `docs/README.md` (clip-box-drafts spec `implemented`; plan 07 row),
  `docs/plans/done/round-06/PROGRESS.md`

- [ ] **Step 1: Refresh** `UPDATE_SNAPSHOTS=1 cargo test -p cirrus-app -- --ignored clip_tool snapshot_clip_dialog`
  and inspect both PNGs (Save, Cancel and the name field visible; the
  harness's empty scene shows `Show a cloud to fit a box`).
- [ ] **Step 2: Edit** the docs.
- [ ] **Step 3: Gate** — expected PASS; then `cargo test -p cirrus-app -- --ignored`
  (known failures as in Task 1).
- [ ] **Step 4: Commit** `docs: describe clip box drafts and cloud box yaw`.
- [ ] **Owner, real app:** draw a box, close the tool without saving, nothing
  remains; draw, Save, the box clips without an outline and its row toggles it.
