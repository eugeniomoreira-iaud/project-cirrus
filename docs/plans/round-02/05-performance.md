# Plan 05 — Performance tiers and developer log

Spec: [performance-tiers-design.md](../../specs/round-02/performance-tiers-design.md),
including section 11 (developer log). Executed inline in one session.

## Task 1 — Draw cap in the engine (`cirrus-render`)

- `ViewerEngine::set_draw_cap(points)` truncates the frame's draw list after
  selection. Node ids grow from parent to child, so sorting by node id puts
  ancestors first; roots (node 0) are always kept. Untruncated lists keep
  their order.
- Every selected node, drawn or not, is marked used in the GPU LRU, so a lower
  cap never makes the uploader evict selected nodes (no thrash).
- `ViewerEngine::set_point_budget(points)` changes the selection budget through
  the view publish path, without a rebuild.
- `RenderStats::drawn_points` reports the points drawn after the cap.

Verify: unit tests for truncation (coarse first, sum at most the cap, roots
kept, cap at or above the total draws everything). Ignored GPU test: changing
the cap leaves selected points, CPU and GPU bytes and pending work unchanged.

## Task 2 — Tiers, motion cap and Performance setting (`cirrus-app`)

- `performance.rs`: `Tier` (High, Medium, Low) from `wgpu::DeviceType`, tier
  limits, EDL default and motion fraction; `Choice` (Auto or a fixed tier);
  `scene_limits` for scene open; `Motion` for the 250 ms coarse window.
- App: tier detection in `CirrusApp::new`, Performance combo in the Display
  panel, deferred memory-limit rebuild at the next empty scene, scene open
  limits, EDL default only while the user has not toggled EDL.
- `--tier high|medium|low` forces a tier; `--acceptance-report` forces High
  unless `--tier` is given. The report records the tier.

Verify: unit tests for tier mapping of every `DeviceType`, motion timing and
scene-open limits under Auto and an explicit tier.

## Task 3 — Developer log

- `--dev-log <PATH>` writes JSON Lines: a startup record (adapter, tier,
  limits), event records (performance change, engine rebuild, scene open,
  cloud ready, render error) and one record per frame (interval, update work,
  render submission time, interaction, budgets, cap, drawn and selected
  points, cache bytes, pending loads and uploads).
- The status bar shows "dev log" while recording.

Verify: unit test that a frame record and an event serialize as one JSON line
each.

## Task 4 — macOS CI

Add a `macos-latest` job with the same gate as `windows-latest`.

## Gate

`cargo fmt --all --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace`,
plus `cargo test --workspace -- --ignored` for the rendering change.

Manual (not done by this plan): the no-GPU orbit check and the section 8
evidence runs.
