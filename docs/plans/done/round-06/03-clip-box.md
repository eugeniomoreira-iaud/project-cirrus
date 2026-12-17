# Plan 03 — Clip boxes

Spec: [clip-box.md](../../../specs/done/round-06/clip-box.md). Inline execution.

## Tasks

1. **Clip math in core and the shader.** `cirrus_core::edits::ClipFrame`
   (affine rows from a frame to the unit box, keep inside) with `keeps`.
   `ClipBox` (render) gains `yaw`, `active`, `shown`; `CloudView` gains
   `scene_clip`. The shader tests two frames (cloud box, scene box).
   `LayerSpec` gains `scene_clip` (serde default); `eligible` takes both.
   Check: unit tests for `ClipFrame`, a GPU test where a yawed scene box hides
   a point, the gate.
2. **Scene box model.** `Scene::scene_clip`, set/preview/undo like the cloud
   box, pushed into every cloud view, saved in the scene file.
   Check: undo and round-trip tests.
3. **Viewport editing.** Face hover/drag, Shift for back faces, vertical-edge
   yaw, outlines for both boxes. Check: unit tests of the ray/face math.
4. **Clip window.** Box choice, states, typed absolute and relative values,
   align to plane, fit. Check: kittest snapshot and a typed-move test.
5. **Boxes tab.** Save, recall, edit, update, rename, delete; scene file.
   Check: round-trip test, snapshot.
6. **Docs and gate.** User guide page, design system, divergences.
