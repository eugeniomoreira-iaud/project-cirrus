# Plan 13: Align by pairs side by side

Spec: [pairs-side-by-side.md](../../../specs/done/round-06/pairs-side-by-side.md).

## Rendering choice (spec section 4)

One engine, one target. `CloudView` gets `pane: Option<Pane { camera, x, width }>`.
A cloud with a pane is selected, drawn and picked with that camera inside that
column of the target. The node cache and budget stay shared. A second engine
would have doubled the workers and the GPU memory.

## Tasks

1. **Two clouds only.** `cloud_choice` hides **To** for `Kind::Pairs`, the
   target follows the scene reference, and the manual's chain workflow moves to
   Fine align. Check: kittest, To absent in Align by pairs, present in Fine align.
2. **Renderer panes.** `Pane`, selection, uniforms, draw viewport and scissor,
   pick. Check: ignored GPU test, two panes draw two clouds into two halves and
   a pick in each returns that half's cloud.
3. **Split view.** `Show::Split` (default for pairs, Tab toggles with Overlay),
   per-half camera, navigation, marks, labels, Copy view, Fit. Check: unit and
   kittest; real-app screenshot.
