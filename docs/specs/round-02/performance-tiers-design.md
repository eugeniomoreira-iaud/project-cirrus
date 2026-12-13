# Round 02 amendment: performance tiers for machines with and without a GPU

Status: implemented by plan 05 (updated 2026-12-13; fixed limits later replaced by round 03 `adaptive-memory-design.md`); plan
[05-performance.md](../../plans/round-02/05-performance.md). Amends
[desktop-viewer-design.md](desktop-viewer-design.md) and the acceptance bar in
[../../round-02-acceptance.md](../../round-02-acceptance.md). Section 10 lists
calls for review.

## 1. Intent

Cirrus ships with one fixed set of render limits: 2 M points, 512 MiB CPU and
512 MiB GPU memory, eye-dome lighting (EDL) on. These were chosen for a
dedicated GPU. The development laptop has no GPU: wgpu falls back to WARP, the
Windows software rasterizer, where the same limits make orbiting sluggish.
The public release must run on three kinds of machine:

- Windows or Linux with a dedicated GPU.
- Laptops with an integrated GPU, including every Apple Silicon Mac.
- Machines with no usable GPU (WARP on Windows, llvmpipe on Linux), and
  virtual machines.

The viewer should pick sensible limits by itself, stay responsive while the
camera moves, and let the user override the choice.

## 2. Goals, non-goals, anti-goals

Goals:
- Pick a performance tier at startup from the wgpu adapter type.
- Draw fewer points while the camera moves; draw the full budget at rest.
- A "Performance" setting in the Display panel: Auto, High, Medium, Low.
- Build and test on macOS in CI.

Non-goals:
- Render-resolution scaling, Retina downscaling, or dynamic resolution.
- Benchmarking the machine at startup.
- Persisting the Performance setting between app runs.
- Fixing the pending-upload stall seen on the 30.7 M-point drone cloud. That
  is a separate bug; this work must not hide it (see section 8).

Anti-goals (failure even if it works):
- A dedicated-GPU machine renders fewer points at rest than today.
- Changing the motion or tier budget makes the streamer evict and reload nodes
  (thrash). Resident nodes must stay resident when only the draw cap changes.
- A scene saved on a GPU machine makes a no-GPU machine unusable on open.

## 3. Tiers

`RenderLimits::default()` stays as it is and equals the High tier, so existing
tests and the acceptance report are unchanged.

| Tier   | Adapter type (`wgpu::DeviceType`)  | Point budget | CPU bytes | GPU bytes | EDL default | Motion fraction |
| ------ | ---------------------------------- | ------------ | --------- | --------- | ----------- | --------------- |
| High   | `DiscreteGpu`                      | 2,000,000    | 512 MiB   | 512 MiB   | on          | 0.5             |
| Medium | `IntegratedGpu`                    | 1,000,000    | 256 MiB   | 256 MiB   | on          | 0.35            |
| Low    | `Cpu`, `VirtualGpu`, `Other`       | 250,000      | 256 MiB   | 128 MiB   | off         | 0.25            |

`VirtualGpu` and `Other` map to Low because they are usually remote desktops,
VMs, or unknown drivers. The user can raise the tier.

Apple Silicon reports `IntegratedGpu` through Metal and lands in Medium. Intel
Macs with an AMD GPU report `DiscreteGpu` and land in High.

Place the tier type and its mapping in `cirrus-app` (for example next to
`hardware_adapter` in `diagnostics.rs`, or in a small `performance.rs`).
`cirrus-render` keeps taking plain `RenderLimits`; it needs no knowledge of
tiers.

Detection happens once in `CirrusApp::new`, from
`cc.wgpu_render_state.adapter.get_info().device_type`. With no render state,
the app already shows a startup error; tier detection is skipped.

## 4. The two budgets

Today one number, `RenderLimits::point_budget`, drives both node selection in
the streamer (`ViewUpdate::point_budget`, `streaming.rs`) and, through
selection, how many points are drawn. This design separates them:

- **Selection budget**: how many points the streamer loads and keeps resident.
  This is the tier's point budget. It changes only when the tier changes.
- **Draw cap**: how many points the GPU draws this frame. It is at most the
  selection budget and changes every frame with camera motion.

Lowering only the draw cap leaves selection, residency, and eviction untouched,
so motion cannot cause reload thrash (section 2 anti-goal).

Add to `ViewerEngine` one method, for example
`set_draw_cap(&mut self, points: u64)`, that truncates the frame's draw list
to the first nodes whose point counts sum to at most `points`, coarsest first.
The implementer must confirm that the draw list is ordered coarse to fine (the
streamer's priority order). If it is not, sort by node level before
truncating. Always draw at least the root node of each visible cloud, so the
viewport never goes blank. Picking uses the drawn points only, which is
correct: the user can only pick what is visible.

## 5. Coarse while moving

The viewport already reports `ViewportFrame::interacting` (drag or wheel this
frame). The app sets the draw cap each frame:

- While interacting, and for 250 ms after the last interacting frame:
  `draw cap = selection budget × motion fraction` (section 3 table).
- Otherwise: `draw cap = selection budget`.

When the cap returns to full, the app requests a repaint so the refined frame
appears without further input. EDL stays as configured during motion; it is a
fixed per-pixel cost and does not depend on point count.

## 6. Performance setting

Add a "Performance" combo box to the Display panel, next to the EDL controls:
Auto (shows the detected tier, for example "Auto (Low: software renderer)"),
High, Medium, Low. Default is Auto.

Applying a change:
- The selection budget and the motion fraction apply at once. The selection
  budget goes through the existing view publish path; no engine rebuild.
- The EDL default applies only when the user has not toggled EDL in this run.
- CPU and GPU byte limits need a new `ViewerEngine`. Rebuild the engine
  immediately when no cloud is attached (same path as scene open in
  `app.rs`). Otherwise show "Memory limits apply after the scene is closed or
  reopened" under the combo and rebuild at the next empty-scene point.

The status bar counters (`render_counters`) keep showing the selection budget.

## 7. Scene files

Scene files keep their `limits` block; the file format does not change. On
scene open, while Performance is Auto, the applied limits are the per-field
minimum of the saved limits and the current tier's limits. With an explicit
High, Medium, or Low choice, the chosen tier's limits apply and the saved
limits are ignored. Saving writes the limits in effect.

This keeps a scene saved on a GPU workstation openable on a laptop with no GPU
(section 2 anti-goal).

## 8. Acceptance

- The round 02 performance bar (1920×1080, 2 M points, p95 frame interval at
  most 33.3 ms over a 60 s orbit, hardware adapter) applies to the High tier
  only. `--acceptance-report` forces High and keeps failing on a non-hardware
  adapter, as today.
- Medium and Low have no hard bar in round 02. Record evidence instead: run
  `--acceptance-report` with the tier forced, and record adapter, tier, p50
  and p95 frame interval, and points drawn in `docs/round-02-acceptance.md`.
  Target for Low on WARP at 1920×1080: p95 at most 100 ms during orbit with
  the TJA drone octree. Missing the target is recorded, not blocking.
- The pending-upload stall must be measured separately: with the draw cap at
  full, `pending_uploads` must drain to 0 at rest on the drone octree, or the
  stall is logged as an open bug. The draw cap must not be used to mask it.

## 9. Verification

Unit tests (no GPU, run in CI):
- Tier mapping for every `wgpu::DeviceType` variant.
- Draw-cap truncation: order kept, sum at most the cap, root always kept,
  cap at or above the total draws everything.
- Motion timing: cap drops while interacting and returns after 250 ms.
- Scene open under Auto applies per-field minimums; under an explicit tier
  applies the tier.

Ignored GPU test (run locally): a streaming engine on the available adapter,
draw cap changed between frames, asserts `resident_nodes` and pending loads
are unchanged by the cap change.

CI: add a `macos-latest` job running the same gate as `windows-latest`
(`cargo fmt --all --check`, `cargo clippy --workspace --all-targets --locked
-- -D warnings`, `cargo test --workspace --locked`). Platform-specific tests,
such as the Windows junction test, must be `cfg`-gated if they fail there.

Manual: on this no-GPU machine, open the TJA drone octree under Auto, confirm
the tier reads Low, orbit, and confirm the view coarsens while moving and
refines at rest.

## 10. Calls for review

1. Tier numbers are estimates, not measurements. Tune Low and Medium after the
   first WARP and Apple Silicon runs.
2. `VirtualGpu` and `Other` map to Low (conservative).
3. EDL is off by default on Low. On WARP its cost is a full-screen pass per
   frame; turn it on by default if measurement shows it is cheap.
4. An at-rest frame-rate governor (shrink the draw cap when the resting frame
   rate stays below 30 fps) is left out. Add it only if section 8 evidence
   shows Low still stutters at rest.
5. The Performance setting is not persisted between runs. Persist it if users
   keep overriding Auto.
6. Scene open under Auto silently lowers limits. A one-line notice may be
   needed if users are surprised.

## 11. Developer log

To find bottlenecks on real machines, `--dev-log <PATH>` records a JSON Lines
file while the app runs. Each line is one object with `t`, the seconds since
startup, and either `event` or `frame`:

- `startup`: adapter description, detected tier, choice, and limits.
- `performance`: a Performance change, the tier, limits, and whether the
  memory limits wait for an empty scene.
- `engine_rebuilt`: new limits.
- `scene_opened`: path and applied limits.
- `cloud_ready`: octree path and point count.
- `render_error`: the message.
- `frame`, one per rendered frame: `interval_ms` (begin to begin),
  `update_ms` (app update work), `render_ms` (engine prepare and queue
  submit), `interacting`, `tier`, `selection_budget`, `draw_cap`,
  `drawn_points`, `selected_points`, `cpu_bytes`, `gpu_bytes`,
  `retired_gpu_bytes`, `pending_loads`, `pending_uploads`, and `viewport`.

A slow `render_ms` with low `update_ms` points at encoding or uploads; a long
`interval_ms` with both low points at presentation or the GPU. Pending counts
that never reach 0 at rest show the upload stall in section 8.

The log is buffered and flushed about once a second and on exit. A write
error stops logging and shows once in the status bar. The file is never
rotated; it is meant for sessions of minutes.

## 12. Amendment after the first WARP test (2026-12-10)

Testing on WARP showed frames of about 380 ms, longer than the 250 ms settle
window, so a cap taken from the previous frame never engaged. Changes:

- The viewport applies the moving cap in the same frame it detects the drag.
- **Point budget control.** The Display panel has a "Point budget" slider
  under Performance. It sets the selection budget: the points loaded and
  drawn at rest. A tier change resets it to the tier's budget. Its maximum is
  the tier's GPU bytes divided by 128 (a 36-byte point, whole resident nodes
  behind the blended draw, LRU and staging; amended by
  [uniform-density-design.md](uniform-density-design.md)), so the budget never
  forces GPU eviction: Low 1 M, Medium 2 M, High 4.2 M.
  Raising it does not need an engine rebuild.
- **Adaptive moving cap.** The cap while moving starts at budget × motion
  fraction and then adapts between two consecutive interacting frames: it is
  multiplied by 33 ms / measured interval, clamped to ×0.7 to ×1.2 per frame,
  and kept between 20,000 points and the budget. The learned value persists
  for the session, so each drag starts at what this machine managed last.
  The panel shows the current value.
- Scene open keeps the saved point budget up to the tier maximum. Memory
  limits follow section 7.

This replaces the fixed motion fraction in section 5 and the scene-open point
budget rule in section 7.

## 13. Progressive loading (2026-12-10)

The point count rose while loading but the image barely changed: points had a
fixed pixel size, so once the view was covered, finer points landed on pixels
already drawn. Changes, modelled on Potree's adaptive point size:

- **Adaptive point size** (Display panel, on by default, engine-wide, not
  saved in scenes). Each drawn node's splats cover its point spacing on
  screen: octree spacing / 2^level, projected at the point's depth, at least
  the cloud's point size and at most 64 px. A node with drawn children uses
  the largest spacing among them, so parents shrink as children load instead
  of hiding the finer data. Picking uses the same sizes.
- **Coarse-first uploads.** Decoded nodes wait for upload in ascending node id
  (parents before children), so the whole view fills before any region
  refines.
- **Uploads scale with frame time.** The per-frame upload allowance (2 ms,
  8 MiB) and completion cleanup are multiplied by the previous frame interval
  / 20 ms, from 1 to 25. Fast adapters keep today's allowance; on WARP, 2 M
  points now load in about 6 s instead of over 30 s.
