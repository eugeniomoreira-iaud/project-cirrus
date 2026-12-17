# Clip box checkboxes Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Each row of the **Boxes** tab has a checkbox that switches its clipping on and off and an eye that shows its outline, and no box is ever dropped silently.

**Architecture:** No new state. A row is ticked when its box is the owner's live box (`applied()`) and that box is `active`; the existing `ClipBox.active` and `ClipBox.shown` values carry everything. All behaviour is in `clip_tool.rs`.

**Tech Stack:** Rust, egui 0.33, egui_kittest.

**Spec:** `docs/specs/round-12/split-clone-and-clip-switch.md`, section "Clip boxes". This is plan 1 of the round; parts and Merge get their own plans after this one is verified.

## Global Constraints

- The **checkbox** says whether the box clips. Only one box clips per owner (the scene, or one cloud).
- The **eye** shows or hides the outline, whether the box is ticked or not.
- **Edit** stays a row button. **Rename** and **Delete** move to the row's right-click menu. An unsaved box has **Save**, and **Remove** in its right-click menu.
- Ticking a saved box first saves an unsaved box it would replace, under the next free name (`Box 2`, …).
- **Save** in the Clip box window keeps the draft's **Active** value.
- No scene format change.
- Run cargo through the wrapper and check `new windows during run: 0`:
  `powershell -NoProfile -ExecutionPolicy Bypass -File .shots\handoff\hrun.ps1 C:\Users\eugenio\dev\project-cirrus\.shots\handoff\r12.log cargo '<args as one string>'`
- Commit only with the user's go-ahead, staging the listed paths only. `crates/cirrus-core/examples/` is never committed.
- **Before Task 1 is committed, the install-test fixes in the working tree (display popover, header, icon strip) must be committed.** Without the `dock.rs` fix, a right-click menu in icon-strip mode closes the popover, and this plan moves row actions into that menu.

## Review Focus

- A row whose cloud is not open: checkbox and eye disabled, tooltip "Its cloud is not open", right-click Delete still works.
- The owner being edited in the Clip box window: its checkboxes are disabled ("Save or cancel this box first").
- A cloud box whose cloud is not selected: its outline is not drawn, ticked or not (as today).
- Two saved rows with identical bounds, yaw and side: both show ticked; unticking either stops the clipping and both untick.
- Undo after a tick that auto-saved a box: the earlier live box returns, and it now matches the new row, so no "Unsaved box" row appears beside it.
- Opening an older scene: a saved row with `shown` true (saved from an unsaved box, or written before the field existed, which reads as true) now has its outline drawn although unticked. Accepted; one click on its eye hides it. Rows saved from now on store `shown: false`.

---

### Task 1: Checkbox rows

**Files:**
- Modify: `crates/cirrus-app/src/app/clip_tool.rs` (`boxes_section`, `SavedAction`, `begin_clip_draft`, `save_clip_draft`, tests)
- Modify: `docs/site/src/tools/clip.md` ("Shown and Active", "Saved boxes")

**Interfaces:**
- Consumes: `applied(&ClipBox, Option<ClipBox>) -> bool`, `next_box_name`, `saved_target`, `saved_cloud`, `Scene::set_box`.
- Produces: `fn keep_unsaved_box(&mut self, target: ClipTarget)`: if `target` has a live box that no saved row of that owner is `applied()` to, push it as a `SavedBox` named `next_box_name`, with `shown: false`, and mark the scene dirty. `SavedAction::SaveUnsaved` stores `shown: false` too.

Row layout (saved, then unsaved):

```
[x] <name>       <owner>    <eye "Outline">  <crop, EDIT>
[x] Unsaved box  <owner>    <eye "Outline">  <floppy "Save the box">
```

The checkbox is `ui.checkbox` with the row's name as its label. The intro line reads "Tick a box to clip with it. Right-click a row for more."

- [ ] **Step 1: Write the failing tests**

Replace `rows_toggle_their_box` and add the others, using the existing helpers `draft_harness`, `saved`, `open_boxes`, `click`, `unit_box`:

```rust
#[test]
fn rows_tick_their_box() {
    let mut harness = draft_harness();
    let (a, b) = (unit_box(0.0), unit_box(5.0));
    {
        let app = harness.state_mut();
        app.scene.saved_boxes = vec![saved(app, "A", None, a), saved(app, "B", None, b)];
        app.scene.scene_clip = Some(a);
    }
    open_boxes(&mut harness);
    click(&mut harness, "A");
    let live = harness.state().scene.scene_clip.unwrap();
    assert!(!live.active && live.bounds == a.bounds);
    // Switched off is still row A, not a second, unsaved box.
    assert!(harness.query_by_label("Unsaved box").is_none());
    click(&mut harness, "A");
    assert!(harness.state().scene.scene_clip.unwrap().active);
    click(&mut harness, "B");
    let live = harness.state().scene.scene_clip.unwrap();
    assert!(live.active && live.bounds == b.bounds);
    assert_eq!(harness.state().scene.saved_boxes.len(), 2);
}

#[test]
fn ticking_a_row_keeps_an_unsaved_box() {
    let mut harness = draft_harness();
    let (a, loose) = (unit_box(0.0), unit_box(9.0));
    {
        let app = harness.state_mut();
        app.scene.saved_boxes = vec![saved(app, "A", None, a)];
        app.scene.scene_clip = Some(loose);
    }
    open_boxes(&mut harness);
    click(&mut harness, "A");
    let app = harness.state();
    assert_eq!(app.scene.saved_boxes[1].name, "Box 1");
    assert_eq!(app.scene.saved_boxes[1].clip.bounds, loose.bounds);
    assert_eq!(app.scene.scene_clip.unwrap().bounds, a.bounds);
}

#[test]
fn an_unticked_unsaved_box_stays_listed() {
    let mut harness = draft_harness();
    harness.state_mut().scene.scene_clip = Some(unit_box(0.0));
    open_boxes(&mut harness);
    click(&mut harness, "Unsaved box");
    assert!(!harness.state().scene.scene_clip.unwrap().active);
    harness.get_by_label("Unsaved box");
}

#[test]
fn the_eye_shows_an_unticked_box() {
    let mut harness = draft_harness();
    let hidden = ClipBox { shown: false, ..unit_box(0.0) };
    {
        let app = harness.state_mut();
        app.scene.saved_boxes = vec![saved(app, "A", None, hidden)];
    }
    open_boxes(&mut harness);
    click(&mut harness, "Outline");
    assert!(harness.state().scene.saved_boxes[0].clip.shown);
    assert_eq!(harness.state().scene.scene_clip, None);
}

#[test]
fn save_keeps_the_drafts_active_value() {
    let mut harness = draft_harness();
    let app = harness.state_mut();
    app.set_tool(Tool::Clip);
    let clip = app.scene.scene_clip.unwrap();
    app.scene
        .set_box(ClipTarget::Scene, Some(ClipBox { active: false, ..clip }))
        .unwrap();
    app.save_clip_draft();
    assert!(!app.scene.scene_clip.unwrap().active);
    assert!(!app.scene.saved_boxes[0].clip.active);
}

#[test]
fn editing_a_row_keeps_an_unsaved_box() {
    let mut harness = draft_harness();
    let (a, loose) = (unit_box(0.0), unit_box(9.0));
    {
        let app = harness.state_mut();
        app.scene.saved_boxes = vec![saved(app, "A", None, a)];
        app.scene.scene_clip = Some(loose);
    }
    open_boxes(&mut harness);
    click(&mut harness, EDIT);
    let rows = &harness.state().scene.saved_boxes;
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[1].clip.bounds, loose.bounds);
}
```

Also:
- Keep `the_eye_toggles_the_applied_outline` as it is.
- Tests that click the old row buttons "Rename", "Delete" or "Remove the box" now open the menu first (`harness.get_by_label(name).click_secondary()`, `harness.run()`) and click "Rename", "Delete" or "Remove".
- Add `a_row_of_a_closed_cloud_can_only_be_deleted`: a row with `cloud: Some(999)`; its checkbox is disabled; right-click "Delete" removes it.
- Add `identical_rows_tick_together`: rows "A" and "A2" with the same box, live equals it; `click("A")`; both checkboxes read unticked.
- Add `undo_after_an_auto_save_leaves_no_unsaved_row`: the setup of `ticking_a_row_keeps_an_unsaved_box`, then `harness.state_mut().undo()`; live bounds are `loose.bounds` and `query_by_label("Unsaved box")` is `None`.

- [ ] **Step 2: Run the tests to verify they fail**

Run: wrapper with `'test -p cirrus-app clip_tool'`
Expected: the new tests FAIL.

- [ ] **Step 3: Implement**

In `boxes_section`:
- ticked: `applied(&saved.clip, live) && live.active`.
- Tick: `keep_unsaved_box(target)`, then `set_box(target, Some(ClipBox { active: true, ..saved.clip }))`. The outline setting comes from the row, so ticking no longer forces `shown: true`.
- Untick: `set_box(target, Some(ClipBox { active: false, ..live }))`.
- Eye: reads `live.shown` when applied, else `saved.clip.shown`; writes `saved.clip.shown` (mark dirty) and, when applied, the live box too. Enabled for any open owner not being edited.
- Unsaved rows list every live box that matches no row, **whatever its `active`**; checkbox toggles `active`; eye toggles `shown`. "Matches no row" keeps using `applied()` alone, never the ticked value, or a switched-off row would also show as an unsaved box.
- Rename, Delete and Remove go in `response.context_menu` on the checkbox. Delete stays disabled for the owner being edited.

In `begin_clip_draft` with `saved = Some(_)`, call `keep_unsaved_box(target)` first. In `save_clip_draft`, drop `active: true` so the draft's value is kept; `shown: false` stays.

- [ ] **Step 4: Run the tests to verify they pass**

Run: wrapper with `'test -p cirrus-app clip_tool'`
Expected: `0 failed`.

- [ ] **Step 5: Update `clip.md`**

"Saved boxes" describes the checkbox, the eye, the right-click menu and the automatic save of an unsaved box, and says that the eye of an unticked box is not an undo step. Remove "Click a row to apply that box" and "applying a row shows it". "Shown and Active" says the checkbox and **Active** are the same setting.

- [ ] **Step 6: Commit (with the user's go-ahead)**

```bash
git add crates/cirrus-app/src/app/clip_tool.rs docs/site/src/tools/clip.md docs/specs/round-12 docs/plans/round-12
git commit -m "feat: clip box rows with a checkbox and an eye"
```

### Task 2: Outlines of unticked boxes

**Files:**
- Modify: `crates/cirrus-app/src/app/clip_tool.rs` (`update_clip_handles`, tests)
- Modify: `docs/site/src/tools/clip.md` ("Saved boxes")

**Interfaces:**
- Consumes: Task 1's meaning of a row; `clip_frame`, `saved_target`, `edges`, `Scene::selected`.
- Produces: `fn saved_outlines(&self) -> Vec<[DVec3; 2]>`: world edges of every saved box with `shown` that is **not** its owner's live box. A scene box always counts; a cloud box only when its cloud is the selected one **and** shown; a closed cloud never.

- [ ] **Step 1: Write the failing test**

```rust
#[test]
fn unticked_boxes_are_outlined() {
    let mut harness = draft_harness();
    let a = unit_box(0.0);
    let app = harness.state_mut();
    app.scene.saved_boxes = vec![saved(app, "A", None, a)];
    assert_eq!(app.saved_outlines().len(), 12);
    app.scene.saved_boxes[0].clip.shown = false;
    assert!(app.saved_outlines().is_empty());
    app.scene.saved_boxes[0].clip.shown = true;
    app.scene.scene_clip = Some(a);
    assert!(app.saved_outlines().is_empty());

    app.scene.saved_boxes = vec![saved(app, "B", Some(1), a)];
    assert!(app.saved_outlines().is_empty());
    let key = app.scene.clouds[1].key;
    app.scene.select_only(key);
    assert_eq!(app.saved_outlines().len(), 12);

    // Drawn outside the Clip tool too.
    app.scene.saved_boxes = vec![saved(app, "A", None, a)];
    app.scene.scene_clip = None;
    app.set_tool(Tool::Navigate);
    let ctx = egui::Context::default();
    let view = app.update_clip_handles(&ctx, egui::Rect::ZERO);
    assert_eq!(view.edges.len(), 12);
}
```

- [ ] **Step 2: Run it to verify it fails**

Run: wrapper with `'test -p cirrus-app unticked_boxes_are_outlined'`
Expected: compile error, `saved_outlines` not found.

- [ ] **Step 3: Implement `saved_outlines` and append it to `ClipView::edges` in `update_clip_handles`**

Extend `edges` where `view` is built, **before** the `let (Some(..), Tool::Clip) = … else { return view; }`; anything added after it shows only in the Clip tool. The live boxes keep drawing as they do today.

- [ ] **Step 4: Run the full gate and the ignored app tests**

Run: `powershell -NoProfile -ExecutionPolicy Bypass -File .shots\handoff\gfinal.ps1`
Expected: `TOTAL passed=<n> failed=0`, fmt and clippy `exit=0`.

Run: wrapper with `'test -p cirrus-app -- --ignored --test-threads=1'` (in parallel this binary has crashed with an access violation)
Expected: `0 failed`. If a snapshot changed, look at the new image before accepting it.

- [ ] **Step 5: Check in the real app**

`cargo build --release -p cirrus-app` through the wrapper, open a cloud, save two boxes, then: tick and untick each, show the outline of the unticked one, right-click Rename and Delete. Then **Window > panel icons**, open Boxes from the strip and right-click a row: the menu must open and the popover stay. Take a full-window screenshot with two rows, one ticked and one not.

- [ ] **Step 6: Add one sentence to `clip.md`, update `PROGRESS.md`, commit (with the user's go-ahead)**

```bash
git add crates/cirrus-app/src/app/clip_tool.rs docs/site/src/tools/clip.md docs/plans/round-12/PROGRESS.md
git commit -m "feat: outlines of unticked clip boxes"
```
