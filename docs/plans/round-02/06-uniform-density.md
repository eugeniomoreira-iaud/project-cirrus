# Plan 06 — Uniform on-screen density

Spec: [uniform-density-design.md](../../specs/round-02/uniform-density-design.md).
Executed inline in one session on branch `fix/uniform-screen-density`.

## Task 1 — Whole nodes, nearest-point distance, Apple Silicon tier

- `selection.rs`: stop at the first node that does not fit; error uses the
  distance to the node box's nearest point. `streaming.rs` `step` mirrors the stop.
- `performance.rs`: integrated GPU on macOS aarch64 detects as High.
- Tests: `tests/selection.rs` partial-draw and nearest-point cases; tier mapping.
- Verify: gate, `cargo test -p cirrus-render -- --ignored`.

## Task 2 — Smooth blend at the budget cut

- `selection.rs`: `blend_fraction` and `blend_counts` (bisected target spacing).
  `select_nodes` blends explored and queued nodes when the greedy pass stops
  with nodes queued; `IncrementalSelection::blend` does the same and demands
  the queued nodes it draws.
- Tests: equal-spacing tiles share the cut evenly; blend fits the budget and is
  monotone in error; fraction is whole at the target and empty at half.

## Task 3 — Even subsets in the packer

- `gpu.rs` `pack_node_range`: slot `i` holds record `(i * stride) mod n`,
  golden-ratio stride coprime with `n`; `record_index` keeps the true record.
- Tests: permutation is a bijection; a 10 % prefix touches every tenth of the
  record range.

## Task 4 — Splat size for partial nodes

- `engine.rs` `adaptive_spacing`: own spacing for a node drawn at fraction `f`
  is `own / sqrt(f)`, capped at `2 × own`.
- Test: `propagate_spacing` input for a half-drawn node.
- Verify: gate, ignored GPU tests, release build, manual roof view.

## Task 5 — Steady motion draw cap

- `engine.rs` `cap_draws`: thin every draw by the same share; roots keep one.
- `performance.rs` `record_frame`: smoothed interval, ±15 % dead band, ±10 %
  step.
- Tests: even thinning and order; cap steady under 8/50 ms jitter.
- Verify: gate, ignored GPU tests, `--dev-log` orbit shows a steady `draw_cap`.

## Task 6 — Uploads at a full GPU budget

- `gpu.rs` `make_room`: evict LRU residents until the upload's chunk and
  staging fit, counting retiring and staged bytes; called at upload start and
  once per frame in flight.
- `performance.rs`: `GPU_BYTES_PER_POINT` 44 → 128.
- Test: ignored GPU test `real_adapter_upload_at_a_full_gpu_budget_drains`
  (fails before: "node 9 starved").
- Verify: gate, ignored GPU tests, `--dev-log` at 5 M shows `pending_uploads`
  draining to 0.

## Task 7 — Evictions keep the cloud drawn

- `engine.rs`: `ancestors_resident`; `set_resident_nodes` skips the cloud-wide
  suppression when the octrees are loaded; `selected_nodes` and `stats` filter
  by resident ancestors.
- Test: `evicting_one_node_keeps_the_rest_of_its_cloud_drawn` (fails on the
  cloud-wide path).

## Task 8 — Upload only the drawn share

- `gpu.rs`: `upload_share`, `set_wanted`, share-sized uploads, partial
  residents keep their decoded node and re-queue when outgrown, completion
  replaces the old buffer; queued nodes the selection no longer wants are
  dropped.
- `streaming.rs`: `SelectionOutput::wanted` lists every drawn node, resident
  or not. `engine.rs`: pass those wanted counts each frame.
- Test: ignored GPU test `refinement_loads_past_the_roots_when_the_budget_holds_the_whole_tree`
  (stalled at 216 of 584 points before).
- Tests: `upload_share` rounding; ignored GPU test that a node wanted at 10 %
  is resident at its 1/8 share and grows whole when wanted at 60 %.
- Verify: gate, ignored GPU tests, `--dev-log` at 4.2 M drains uploads.
