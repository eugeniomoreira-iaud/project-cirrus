# Clip box drafts and cloud yaw

Owner-agreed design, 14 December 2026. Amends [clip-box.md](clip-box.md)
sections 2, 4 and 5.

## 1. Why

Editing a clip box takes effect at once and stays after the Clip tool closes.
The owner closed the tool without saving and was left with two outlined boxes
clipping the scene and no control over them outside the tool. A box edit
should end with an explicit Save; anything else throws the edit away. Cloud
boxes should turn and align to walls like the scene box.

## 2. Goals

- Opening the Clip tool starts a **draft** of one box (the scene box or the
  selected cloud's box). One draft at a time.
- **Save** keeps the draft, stores it in the Boxes list and closes the tool.
- Every other way out (Cancel, Esc, switching tool, closing the window)
  discards the draft: the box returns to what it was when the tool opened. A
  box that did not exist before disappears and stops clipping.
- A cloud box gets Yaw, Rotate by, edge-drag turning and Align to wall, like
  the scene box.

Non-goals: tilted boxes (pitch, roll, alignment to non-vertical planes); a
change to how boxes combine (a point still shows only if every applied box
keeps it); depth-tested outlines.

Anti-goals: losing a saved box by accident; a box left clipping that the user
cannot find or switch off outside the Clip tool.

## 3. Approaches

- **A. Separate draft box** held by the Clip tool; the scene changes only on
  Save. Clean, but rendering, picking, outlines, handles and captured
  selections must all learn about the draft.
- **B. Live edit with rollback (chosen by the owner).** The draft edits the
  real box exactly as today. The tool records where the undo history stood
  when it opened. Cancel undoes every step since then; Save folds them into
  one undo step. Rendering, picking and handles are unchanged.

## 4. The draft (approach B)

- On opening the Clip tool the app records the **draft start**: the undo
  history length, the target (Scene or Cloud key) and, when opened through a
  saved box's Edit, that saved box's index.
- If the target has no box, the draft starts with **Fit** (today's Fit
  result). If it has one, the draft edits it.
- While the draft is open, edits work as today, each drag or typed change its
  own undo step, so Cmd/Ctrl Z steps back inside the draft. **Undo stops at the
  draft start**: it never undoes what came before the tool opened.
- **Save**:
  - Opened through a saved box's Edit: overwrites that saved box, no prompt.
  - Otherwise: asks for a name in the Clip window (default `Box N`, the lowest
    unused N), then adds a saved box.
  - The steps since the draft start become one undo step (one `Group`), the
    box is applied (active) with its outline hidden (`shown: false`), and the
    tool returns to Navigate.
  - A draft with no change since the start saves too (it still adds the
    saved box).
- **Discard** (Cancel button, Esc with no drag in progress, switching tool,
  closing the window): undo every step since the draft start, then drop those
  steps and the redo stack, so they cannot be redone. Esc during a drag keeps
  cancelling just the drag, as today.
- Switching Box (Scene / Cloud) or selecting another cloud while the draft has
  changes is refused: the Box choice is disabled with the hint "Save or cancel
  this box first". With no changes, switching moves the draft to the new
  target.
- Replacing or closing the scene, or removing the draft's cloud, drops the
  draft without undoing (the scene it belonged to is gone).

## 5. Clip window

- Adds **Save** (primary) and **Cancel** at the bottom.
- Yaw °, Rotate by and Align to wall show for both boxes.
- The "Shown" checkbox stays (outline while editing defaults to shown).

## 6. Cloud box yaw

- The yaw of a cloud box turns about the cloud frame's vertical (Z) axis
  through the box centre. The model already stores it; the renderer already
  applies it (verify in the plan).
- Align to wall on a cloud box: the two picked world points are converted into
  the cloud's frame before computing the yaw.
- Dragging a vertical edge turns a cloud box as it does the scene box.
- **Selections, filters and registration respect the yaw** (owner, 14
  December 2026). Edit layers today store a cloud box as min, max and keep
  inside (`cirrus-core` `LayerSpec.clip`); they store the full box frame
  instead, as the scene box already is, with a serde default so layers saved
  before this change still load as unturned boxes. Registration's "Use clip
  box" and filter keys use the same frame.

## 7. Boxes panel

- "Save current" and the per-row Update button go: Save in the Clip window
  replaces them.
- Each row shows whether its box is applied. Clicking an applied row removes
  the box (stops clipping); clicking any other row applies it, as Recall does
  today. Edit, Rename and Delete stay.
- An eye per row toggles the applied box's outline (`shown`).

## 8. Builder calls (agent, after the builder check)

- **Undo floor.** `UndoStack` gets a draft marker inside the stack (not a
  length: the stack drops its oldest entries past 128 and filters on cloud
  removal). `App::undo` honours the floor too, since it may pop selection or
  registration steps first. Save pushes the folded `Group` straight onto the
  history (a Clip group is not a preview).
- **Draft start.** Recorded in `set_tool` when the tool becomes Clip. A saved
  box's Edit records the start before recalling, so Cancel undoes the recall.
- **Target.** The tool opens on the selected cloud's box when exactly one
  cloud is selected, otherwise the scene box (today's rule). Selecting another
  cloud during a changed draft is allowed but the draft stays pinned to its
  cloud; the Box choice shows the pinned target.
- **Boxes panel during a draft.** Rows of the draft's target are disabled
  (recall, eye, Edit, Update-like actions, Delete); other rows work.
- **Applied rows.** A row is applied when its box equals the live box of its
  target (bounds, yaw, keep inside), ignoring Shown and Active. When a box
  clips and matches no row (Inspector edits, older scene files, an undone
  Save), the Boxes panel shows an **Unsaved box** row for it with remove and
  save buttons, so no box clips without a control outside the Clip tool. The
  Inspector's box values stay.
- **Leaving the app or saving the scene mid-draft.** Closing the app discards
  the draft first, restoring the scene's clean state if it was clean, then
  runs the usual unsaved-changes prompt. Saving the scene (Cmd/Ctrl S) during
  a draft is refused with "Save or cancel the clip box first".
- **Esc order.** Esc cancels, in order: a drag in progress, an Align-to-wall
  pick, then the draft.
- **Save edge states.** Save is disabled when the draft removed the box. Save
  forces Active on. A scene draft with no visible cloud cannot Fit: the window
  shows "Show a cloud to fit a box" and Save is off. Undoing a Save removes
  the box but keeps its saved row (saved boxes stay outside undo, as today).
- **Redo.** A discard with no draft edits keeps the redo stack; otherwise it
  is cleared (any edit already cleared it).

## 9. Checks

- Tests: Save adds one saved box and leaves exactly one undo step; Cancel,
  Esc, tool switch and window close each restore the earlier box (or none)
  and leave the undo history as it was; undo inside a draft stops at the
  draft start; Edit + Save overwrites the saved box; switching target with
  changes is refused; cloud box yaw clips correctly (GPU test, ignored);
  a lasso selection and a filter under a turned cloud box keep only the
  points the box shows; an old layer without yaw loads unturned;
  Align to wall on a turned cloud.
- Real-app check, owner-run: draw a box, close without saving, nothing
  remains; draw, Save, box clips without outline, row toggles it.
