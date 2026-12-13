# Round 02 amendment: uniform on-screen point density

Status: implemented by plan 06 (updated 2026-12-13); plan
[06-uniform-density.md](../../plans/round-02/06-uniform-density.md). Amends
[desktop-viewer-design.md](desktop-viewer-design.md) (LOD selection) and
[performance-tiers-design.md](performance-tiers-design.md) (tier detection).

## 1. Intent

Every part of the framed view should show the same point density on screen.
Today neighbouring octree nodes often differ by one level. One level halves the
point spacing, so on a surface the finer node holds about four times the points
and its rectangular outline is plainly visible (reported on a heritage roof scan
on an Apple Silicon Mac).

## 2. Cause

Selection is a greedy max-heap on projected spacing (pixels between points)
that stops when the point budget is spent. The budget is always the binding
limit, so the cut falls between nodes of almost equal error: some are refined,
their neighbours are not. Two earlier defects made this worse and are already
fixed on this branch: a node cut by the budget was drawn as a prefix of its
points (a patch, because node points are stored in spatial order), and
distance was measured to the node centre rather than its nearest point.

## 3. Design

### 3.1 Smooth blend at the budget cut

A node with projected spacing `e` draws the fraction
`g(e) = clamp(((2e / t)^2 - 1) / 3, 0, 1)` of its points for a target spacing
`t`. At `e >= t` it draws whole; at `e <= t/2` it draws nothing. On a surface a
level holds about four times its parent's points, so a whole parent plus its
child at `g` gives the target density, and density varies smoothly with
distance instead of stepping per tile. A child's error is at most half its
parent's (half the spacing, no nearer to the eye), so a node drawn in part
always has a whole parent.

The greedy whole-node pass runs first. If it stops with nodes still queued,
`blend_counts` bisects `t` for the smallest value whose blended total fits the
budget left after the coarse root quotas, over every node drawn whole and every
queued child. Those nodes cover everything within one level of the result.
`select_nodes` and the streaming `IncrementalSelection` both use it; the
streaming path then demands the queued nodes it drew.

A narrower first design gave one uniform fraction to the nodes near the cut.
It failed: nodes of equal error popped just before the cut stayed whole while
their neighbours were thinned.

### 3.2 Even subsets per node

A drawn prefix must be an even sample of the node. The GPU packer stores slot
`i` of a node of `n` points as record `(i * stride) mod n`, where `stride` is the
integer nearest `n * 0.618…` (golden ratio) that is coprime with `n`. The map is
a bijection, needs no state, works on any upload range, and spreads a prefix of
a spatially ordered list across the whole node. Each `GpuPoint` keeps its true
`record_index`, so picking, inspection and edits are unaffected.

Round 03 plan 02 must keep any per-point GPU data keyed by `record_index`, not
by buffer slot.

### 3.3 Splat size

With adaptive point size a node's splat covers its spacing. A node drawn at
fraction `f` has spacing about `spacing / sqrt(f)`, capped at its parent's
spacing (2 × its own). The engine's adaptive spacing uses that value for
partially drawn nodes.

### 3.4 Tier detection

Apple Silicon GPUs report as integrated but share unified memory, so on macOS
aarch64 an integrated GPU starts at the High tier (2 M points). Intel Macs and
other integrated GPUs stay Medium.

### 3.5 Motion draw cap

A `--dev-log` of the reported flicker (3.2 M budget, orbit and zoom on an Apple
M5) showed selection stable to under 1 % per frame while the moving draw cap
swung between 2.5 M and 6.5 M points frame to frame. The controller sized the
cap from raw frame intervals, which on macOS carry input-event timing (8 to
50 ms) while render work was about 1 ms; `cap_draws` then dropped whole nodes
coarse first, so each cap value showed a different set of tiles.

- `cap_draws` thins every draw by the same share (roots keep at least one
  point). With 3.2, the view stays uniform at a lower density.
- The controller smooths intervals (exponential average seeded at the 33 ms
  target), ignores ratios within ±15 %, and moves at most 10 % per frame.

### 3.6 Uploads at a full GPU budget

The same log showed `gpu_bytes` pinned at the 512 MiB limit and about 475
uploads never draining once the budget was raised to 9 M and back to 5 M.
Point staging is charged to the GPU budget, but eviction ran only when an
upload started, one victim per frame, and only until the destination buffer
fit. An upload in flight then had no room for its staging copies and stalled
the queue. `make_room` now retires least recent residents until the upload's
next chunk and staging fit, counting bytes already retiring or staged.

Selected nodes are resident whole and the LRU keeps recent nodes, so the log
measured 90 to 124 GPU bytes per selected point. The budget slider maximum
divides GPU memory by 128 bytes per point instead of 44 (High 4.2 M).

### 3.7 Evictions keep the cloud drawn

The log after 3.6 showed 602 blank frames at 2 M and 410 at 4.2 M. Any
eviction removed the evicted node's whole cloud from the published selection
and held it back until the worker republished. With the cloud's octree loaded,
`selected_nodes` now drops only nodes that are not resident or have an
evicted ancestor holding points; the rest of the cloud keeps drawing. Without
the octree (unit tests of the old path) the cloud-wide fallback stays.

### 3.8 Upload only the drawn share

At 4.2 M the GPU stayed full with about 1,000 uploads waiting. The blend draws
a small share of every node in the next band, but each node was uploaded whole;
the next level holds about four times the points, so memory reached several
times the drawn count.

- The worker publishes, besides the drawable nodes, every node the selection
  draws whether resident or not; the engine passes those wanted counts to the
  GPU state each frame. (Reading them from the drawable list alone left a
  node's first upload unsized and, with stale pruning, never uploaded it: the
  view stalled at its roots.)
- An upload stores the first `share` slots of the node, where `share` is the
  wanted count rounded up to 1/8, 1/4, 1/2 or all of the node (all from 3/4
  up). Slots are an even sample (3.2), so a prefix is a thinner copy of the
  node.
- A node uploaded in part keeps its decoded CPU copy. When the wanted count
  outgrows its share, the copy is queued again; the old buffer keeps drawing
  until the larger one completes and replaces it. Rounding to powers of two
  limits this to three re-uploads per node while zooming. Shares never shrink;
  the LRU evicts.
- A queued upload for a node the published selection no longer wants is
  dropped (its decoded copy released) instead of evicting drawn nodes. The
  log after 3.8 showed about 300 such stale uploads draining over a minute at
  a full GPU budget.

## 4. Out of scope

- Reordering points on disk in the converter: the packer permutation gives the
  same result without a format change.

## 5. Acceptance

- Unit tests: tiles of equal on-screen spacing draw the same share at the cut,
  the blend never exceeds the budget and never favours a finer node; the packer permutation is a bijection and a 10 % prefix covers every
  tenth of the record range.
- The moving cap holds steady under alternating 8 and 50 ms intervals; the
  draw cap thins every node by the same share.
- Gate and ignored GPU tests pass.
- Manual: the reported roof view shows no rectangular density steps, and
  orbiting and zooming at 3.2 M points with EDL does not flicker.
