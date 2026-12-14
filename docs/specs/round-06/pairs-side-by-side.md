# Align by pairs: two clouds, side by side

Owner-agreed direction (December 2026). Align by pairs (`Tool::AlignPairs`,
key R) becomes a two-cloud tool shown in two views side by side, so matching
points are easier to pick.

## 1. Today

- The Register panel's cloud choice (`cloud_choice`, `app/register_panel.rs`)
  has three combos: **Reference**, **Align** (the moving cloud) and **To** (the
  target, which may be any cloud other than the moving one, including an
  already aligned cloud). Align by pairs and Fine align share it.
- The session (`register_tool.rs`) already hides every cloud except target and
  moving, tints both, and offers Show modes Both / Target / Moving (Tab
  cycles), each with its own saved camera.
- A pick fills the pair slot of whichever cloud the picked point belongs to,
  in either order (`Session::pick`).
- The renderer draws one view: one camera, one render target
  (`viewport::show`, `ViewerEngine::set_view`).

## 2. Two clouds only (owner decision)

- In Align by pairs the cloud choice shows **Reference** and **Align** only.
  The target is always the scene reference; the To combo is not shown.
- Aligning to an already aligned non-reference cloud (chaining) is no longer
  offered in Align by pairs. Every cloud aligns straight to the reference.
- Fine align keeps its current three combos (out of scope; the owner asked
  about pick pairs only).
- Existing registration records with a non-reference target stay valid and
  keep reporting as today.

## 3. Side by side (owner decision)

While picking pairs, the viewport splits into two halves:

```
┌─────────────── viewport ───────────────┐
│ Reference: site.las │ Align: scan_07   │
│                     │                  │
│    (reference       │   (moving cloud  │
│     cloud only)     │    only)         │
│        ①  ②         │     ①  ②         │
│                     │                  │
│ [Copy view →]       │   [← Copy view]  │
└─────────────────────┴──────────────────┘
```

- Left half draws the reference cloud only; right half draws the moving cloud
  only. Every other cloud stays hidden, as today.
- Clicking a point in a half picks it for that cloud; the pair numbering and
  slot rules stay as they are (a pick goes to the awaiting pair).
- Pair marks and labels show in both halves, each half showing its own
  cloud's picks.
- Each half has its own camera (agent call: the clouds usually start far
  apart, so a shared camera would show one of them off-screen). Orbit, pan
  and zoom act on the half under the pointer. Fit (F) fits the half under the
  pointer, or both when the pointer is outside.
- A "Copy view" button in each half copies that half's view direction and
  zoom to the other half, centred on the other cloud, so the same corner can
  be framed quickly.
- A thin divider separates the halves; it is not draggable (equal halves).
- The Show modes become **Split** (default while picking) and **Overlay**
  (today's Both view: one camera, both clouds tinted, for checking the result
  after Solve). Tab toggles between them. Target-only and Moving-only modes
  are dropped: Split covers them.
- Each mode keeps its own cameras across toggles, as Show modes do today.
- After the session ends, the viewport returns to the single scene view.

## 4. Rendering

The engine draws one view per call today. The plan picks one of:

- **Two engines** on the same GPU device, one per half. Smallest change to the
  renderer; doubles the node cache and streaming work unless the memory
  budget is split between them for the session.
- **One engine, several views**: `set_view` and the colour target become per
  view, the node cache and uploads are shared. More renderer change; no
  duplicated memory.

Agent recommendation: one engine with per-view state, because a picked
dataset is often large and the memory budget is already tuned to the machine
(Windows and macOS, with and without a discrete GPU). The plan confirms after
reading `engine.rs` and `streaming.rs`.

Each half is a viewport rectangle with its own pixel size; picking
(`picking.rs`) reads from the half that was clicked.

## 5. Out of scope

- Split view outside Align by pairs.
- Draggable divider, vertical stacking, more than two views.
- Changes to Fine align's cloud choice.

## 6. Checks

- Unit tests: Align by pairs offers two combos and sets target to the
  reference; Split and Overlay keep separate cameras; Copy view sets direction
  and zoom and centres on the other cloud.
- GPU test (ignored, local): two views render the two clouds into separate
  halves; a pick in each half returns a point of that half's cloud.
- UI tests (kittest): Tab toggles Split and Overlay; the To combo is absent in
  Align by pairs and present in Fine align.
- Real-app check, owner-run: pick four pairs on two real scans side by side,
  solve, toggle Overlay to inspect.

## 7. Settled calls (agent, after the builder check)

- **Which slot a pick fills**: each half draws only its own cloud, so a click
  in the left half can only hit a reference point and a click in the right
  half only a moving point. `Session::pick` keeps filling the slot of the
  point's cloud; no wrong-half case exists.
- **Combos**: Align excludes the reference, as today. With fewer than two
  clouds the tool refuses to start, as today ("Align by pairs needs two
  clouds").
- **Reference changes mid-session**: the target is read live from the scene
  reference. Changing Reference or Align clears the session's pairs, the same
  as changing the moving cloud does today.
- **Cameras**: on the first Split, each half fits its own cloud. Overlay uses
  today's Both camera. The Target-only and Moving-only cameras go away with
  those modes.
- **Streaming with two views** (plan item): node selection takes the union of
  both views' needs and shares one memory budget; the plan sizes this after
  reading `engine.rs` and `streaming.rs`.
