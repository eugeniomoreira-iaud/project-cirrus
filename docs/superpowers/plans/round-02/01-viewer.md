# First Usable Desktop Viewer Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Open an existing octree in a native window and navigate bounded, progressively loaded point detail.

**Architecture:** Build camera and budget logic as ordinary Rust modules, keep
disk access in workers, and integrate a depth-tested GPU viewport into eframe.
Expose the nonblocking `ViewerEngine` facade defined in `00-overview.md`.

**Tech Stack:** Rust, eframe 0.33.3, egui-wgpu 0.33.3, wgpu 27.0.1, glam 0.30.7.

**Spec:** `docs/superpowers/specs/round-02/desktop-viewer-design.md`

## Global Constraints

- All constraints and boundary types in `00-overview.md` apply.
- Windows acceptance; 2,000,000 drawn points; 512 MiB CPU and 512 MiB GPU cloud budgets.
- Additive parent/child detail; no I/O on the UI/render thread.
- f64 world/camera math; camera-relative f32 GPU values; source units unchanged.
- No deletion/export, advanced lighting, or custom window framework.
- End every task with focused checks, full workspace tests, clippy, and its own commit.
- This plan creates `cirrus-app` as both a library for tests and a thin executable.

## File ownership

| Path | Responsibility |
|---|---|
| `crates/cirrus-render/src/types.rs` | Shared identity, transform, clip and display types |
| `crates/cirrus-render/src/camera.rs` | f64 navigation and view/projection math |
| `crates/cirrus-render/src/budget.rs` | Admission reservations and decoded/upload byte estimates |
| `crates/cirrus-render/src/selection.rs` | Pure additive LOD selection over worker snapshots |
| `crates/cirrus-render/src/streaming.rs` | Bounded hierarchy and node workers |
| `crates/cirrus-render/src/gpu.rs` | Point buffers, upload retirement, depth-tested splats |
| `crates/cirrus-render/src/engine.rs` | App-facing state and event coordination |
| `crates/cirrus-app/src/app.rs` | eframe app and first one-cloud workflow |
| `crates/cirrus-app/src/viewport.rs` | egui texture display and viewport input routing |

## Task 1: Native window, shared types, and camera math

**Files:** Create both new crates' `Cargo.toml` and `src/lib.rs`; create
`crates/cirrus-app/src/{main.rs,app.rs,viewport.rs}` and
`crates/cirrus-render/src/{types.rs,camera.rs}`. Modify workspace `Cargo.toml`,
`Cargo.lock`, and README building instructions.
**Tests:** `crates/cirrus-render/tests/camera.rs`.
**Consumes:** `cirrus_core::Aabb` and the boundary declarations in the overview.
**Produces:** `Camera`, `Projection`, `Transform`, `CloudView`, `RenderLimits`,
identity/reference types, `CirrusApp`, and a runnable empty desktop window.

- [ ] Add the crate manifests and failing camera tests before camera code.

```rust
use cirrus_core::Aabb;
use cirrus_render::{Camera, Transform};
use glam::DVec3;

#[test]
fn fit_large_offset_uses_camera_relative_coordinates() {
    let bounds = Aabb::new([700_000.0, 9_500_000.0, 0.0],
                           [700_010.0, 9_500_010.0, 10.0]);
    let camera = Camera::fit(bounds, 16.0 / 9.0);
    let relative = DVec3::from_array(bounds.center()) - camera.origin();
    let ndc = camera.view_projection([1920, 1080]).project_point3(relative);
    assert!(ndc.x.abs() < 1e-8 && ndc.y.abs() < 1e-8);
    assert!((0.0..=1.0).contains(&ndc.z));
}

#[test]
fn transform_roundtrip_preserves_local_coordinates() {
    let t = Transform::identity(DVec3::splat(5.0));
    let offset = DVec3::new(700_000.0, 9_500_000.0, 0.0);
    let local = DVec3::new(0.125, 1.0, 2.0);
    assert!((t.world_to_local(t.local_to_world(local, offset), offset)-local)
        .length() < 1e-8);
}
```

- [ ] Run `cargo test -p cirrus-render --test camera`; expect missing camera/types
  before implementation. Also test finite single-point fits, portrait aspect,
  extreme wheel input, orthographic depth and corner visibility.
- [ ] Pin graphics dependencies in workspace dependencies; consume with
  `workspace = true` in both crates. Add only dependencies needed by this task.

```toml
[workspace.dependencies]
eframe = { version = "=0.33.3", default-features = false, features = ["default_fonts", "wgpu", "x11", "wayland"] }
egui-wgpu = "=0.33.3"
wgpu = "=27.0.1"
glam = "=0.30.7"
bytemuck = { version = "=1.24.0", features = ["derive"] }
rfd = "=0.15.4"
```

New crates use edition 2021, package version 0.1.0, and direct dependency floor
`rust-version = "1.88"`. Existing core stays at its declared 1.85. The entire
application's tested compiler is recorded from `rustc --version`; the local
compiler at planning time is 1.98.1. Do not claim a tested workspace MSRV until
the resolved lockfile actually builds on it. Reuse existing serde, serde_json,
thiserror, log, env_logger, tempfile and sysinfo version constraints when their
tasks need them. Commit the resolved lockfile; do not upgrade unrelated core
dependencies merely to use newer graphics crates.

Primary version evidence: [egui-wgpu 0.33.3 manifest](https://docs.rs/crate/egui-wgpu/0.33.3/source/Cargo.toml)
requires wgpu 27.0.1 and Rust 1.88; [wgpu 27.0.1 manifest](https://docs.rs/crate/wgpu/27.0.1/source/Cargo.toml)
also declares Rust 1.88. [glam 0.30.7](https://docs.rs/crate/glam/0.30.7)
declares Rust 1.68.2. [eframe's tagged manifest](https://raw.githubusercontent.com/emilk/egui/0.33.3/crates/eframe/Cargo.toml)
defines the selected features. rfd version evidence:
[0.15.4 manifest](https://docs.rs/crate/rfd/0.15.4/source/Cargo.toml).

- [ ] Implement `Transform` using the overview's explicit formula. Implement
  camera fit using a bounding sphere, horizontal/vertical FOV minimum, and a
  finite radius floor of 0.001 source units. Fit perspective distance is
  `radius / sin(min_half_fov)` with 10% margin. Orthographic height is
  `2*radius*max(1,1/aspect)*1.1`. Clamp pitch short of the poles for orbit.
  Use `DMat4::perspective_rh`/`orthographic_rh` and `look_at_rh` on relative
  coordinates; near/far planes follow the fitted distance/radius, remain
  positive, and update when zooming. Fit and zoom share the same validity rules.

```rust
pub fn zoom(&mut self, wheel: f64) {
    let factor = (-wheel.clamp(-100.0, 100.0) * 0.1).exp();
    self.distance = (self.distance * factor).clamp(1e-6, 1e15);
    self.ortho_height = (self.ortho_height * factor).clamp(1e-6, 1e15);
}
```

- [ ] Implement an eframe app with Open, cloud list, viewport, properties and
  status regions. `CirrusApp::new(&eframe::CreationContext<'_>) -> Self` creates
  initial camera state. Handle missing wgpu state with an explanatory startup
  error panel, not a panic. The executable is a thin launcher:

```rust
fn main() -> eframe::Result {
    env_logger::init();
    let options = eframe::NativeOptions {
        renderer: eframe::Renderer::Wgpu,
        ..Default::default()
    };
    eframe::run_native("Cirrus", options,
        Box::new(|cc| Ok(Box::new(cirrus_app::app::CirrusApp::new(cc)))))
}
```

`eframe::App::update` is the method for this pinned release, not a newer-version
`ui` method. See [the pinned trait](https://docs.rs/eframe/0.33.3/eframe/trait.App.html).

- [ ] Run camera tests, workspace tests/clippy, and `cargo run -p cirrus-app`.
  Expected: tests green; native window resizes without GPU validation errors.
- [ ] Commit task files: `git commit -m "feat: add desktop shell and camera math"`.

## Task 2: Fallible reader access and pre-decode admission

**Files:** Modify `crates/cirrus-core/src/reader/octree.rs` and
`crates/cirrus-core/tests/reader.rs`; create `crates/cirrus-render/src/budget.rs`
and `crates/cirrus-render/tests/budget.rs`; export budget module in render lib.
**Consumes:** existing `RecordLayout`, `NodeData`, `Octree`, `NodeId`.
**Produces:** `Octree::try_children(NodeId) -> Result<Vec<NodeId>>` and
`Budget::new(u64)`, `Budget::reserve(u64) -> Option<Reservation>`,
`Budget::used() -> u64`. A `Reservation` releases its charge on Drop.

- [ ] Extend existing corrupt-proxy tests to assert `try_children(root).is_err()`;
  retain a separate assertion for the legacy `children()` logging/empty behavior.
  Use the actual fixture writer already in `tests/reader.rs`, not a new format.
  Write the budget regression:

```rust
#[test]
fn in_flight_results_keep_their_charge_until_dropped() {
    let budget = Budget::new(100);
    let first = budget.reserve(60).unwrap();
    assert!(budget.reserve(41).is_none());
    assert_eq!(budget.used(), 60);
    drop(first);
    assert_eq!(budget.used(), 0);
    assert!(budget.reserve(100).is_some());
}
```

- [ ] Run `cargo test -p cirrus-core --test reader` and
  `cargo test -p cirrus-render --test budget`; expect missing symbols until added.
- [ ] Factor the existing `children` expansion/snapshot into `try_children`.
  Legacy `children` delegates and preserves warnings. Do not change record IDs,
  child order, or the existing tree representation.
- [ ] Implement a shared mutex-protected byte counter and RAII reservation using
  checked arithmetic. No waiting inside `reserve`; the scheduler retries after
  eviction/completion. Define
  `decoded_charge(layout: &RecordLayout, points: u32) -> Option<u64>` and
  `upload_charge(points: u32) -> Option<u64>`.

```rust
let per_point = 12u64
    + if layout.rgb.is_some() { 6 } else { 0 }
    + if layout.intensity.is_some() { 2 } else { 0 }
    + if layout.normal.is_some() { 12 } else { 0 }
    + 4u64.checked_mul(layout.extras.len() as u64)?;
let vectors = per_point.checked_mul(u64::from(points).max(4))?.checked_mul(2)?;
```

The factor two covers geometric Vec capacity growth in current `NodeData::decode`;
the four-element floor covers minimum nonempty allocations for tiny nodes.
Also charge vector headers, extra-name bytes and their cloned allocation
capacities, outer extras-vector capacity, result envelope, and fixed alignment.
Use checked sums; overflow rejects admission. Explicit upload staging allocates
32 bytes per point separately (Task 4). Keep both reservations while decoded
data and staging coexist; inspect actual capacities against reservations in
tests. File mappings and reader hierarchy overhead are reported separately.
Never release a result's reservation merely because it was sent to a channel.

- [ ] Add wide-extra-layout, zero-point, overflow, cancellation-drop and
  simultaneous-reservation tests. Avoid testing allocator RSS against exact
  arithmetic; assert charged capacities and absence of over-admission.
- [ ] Run focused and full gates. Commit:
  `git commit -m "feat: add fallible reads and viewer budgets"`.

## Task 3: Additive LOD and bounded background streaming

**Files:** Create `crates/cirrus-render/src/{selection.rs,streaming.rs,engine.rs}`,
`crates/cirrus-render/tests/{selection.rs,streaming.rs,common/mod.rs}`; update lib.
**Consumes:** `try_children`, `Budget`, shared camera/types.
**Produces:** immutable `NodeSnapshot`, `DrawNode`, `select_nodes` below;
background request/result handling behind the overview's `ViewerEngine` facade.
GPU-specific engine construction and drawing are completed in Task 4.

```rust
pub struct NodeSnapshot {
    pub key: NodeKey, pub bounds: cirrus_core::Aabb,
    pub offset: glam::DVec3,
    pub spacing: f64, pub points: u32, pub children: Vec<NodeKey>,
    pub resident: bool,
}
#[derive(Clone, Copy, Debug)]
pub struct DrawNode { pub key: NodeKey, pub count: u32 }
pub fn select_nodes(nodes: &[NodeSnapshot], views: &[CloudView],
    camera: &Camera, viewport: [u32; 2], budget: u64) -> Vec<DrawNode>;
```

- [ ] Write pure selector tests constructing a root of 3 points and its child
  of 4 points, both resident and intersecting the frustum. Their keys have the
  same CloudKey and different NodeIds. Budget 7 must return both and total 7.
  Budget 2 must return a two-record coarse draw, not an empty image.

```rust
let selected = select_nodes(&nodes, &views, &camera, [1920,1080], 7);
assert_eq!(selected.iter().map(|n| u64::from(n.count)).sum::<u64>(), 7);
assert!(selected.iter().any(|n| n.key == root_key));
assert!(selected.iter().any(|n| n.key == child_key));
let tiny = select_nodes(&nodes, &views, &camera, [1920,1080], 2);
assert_eq!(tiny.iter().map(|n| u64::from(n.count)).sum::<u64>(), 2);
```

Define test construction explicitly in `common/mod.rs`: `snapshot(cloud: u64,
node: u32, points: u32, children: Vec<NodeKey>) -> NodeSnapshot` uses generation
1, bounds `[-1,-1,-1]..[1,1,1]`, offset ZERO, spacing 1, resident true; `view(cloud: u64)`
uses identity transform, no clip, visible true, uniform white, point size 2.
Tests call `Camera::fit` on those bounds. Set child spacing to 0.5 in the
refinement case. Helpers stay in the test module, not production APIs.

- [ ] Run `cargo test -p cirrus-render --test selection`; expect failure.
- [ ] Implement a deterministic priority traversal over cached snapshots only:
  frustum cull transformed bounds (subtract NodeSnapshot.offset from global
  corners before local_to_world), compute projected spacing, and seed a coarse
  quota for each visible cloud weighted by projected box area. Distribute the
  remaining budget through a max-heap of screen-space error; ties use cloud id
  then node id, not insertion order. Keep ancestor records and account their
  point counts while adding descendants. Missing children create load requests
  while resident ancestors remain drawable. Clamp a draw to remaining budget.
  Do not retain the entire selected frontier if the camera generation changes.
  Test reversed cloud opening order gives the same allocation and that both
  visible clouds receive coarse points when the budget permits.
- [ ] Keep expensive selection on a worker with at most 4096 hierarchy candidates
  per iteration. One latest-view slot replaces mouse updates. Return at most the
  cached resident draw list to the UI; it never calls into `Octree`.
  Use two read workers, one hierarchy worker, request capacity 32 and decoded
  result capacity 8. On cache miss: reserve, read, send ownership of data and
  reservation, then release only on eviction/drop. Use `try_send` or
  cancellation-aware send loops so a full channel cannot deadlock shutdown.

```rust
pub enum StreamRequest { Read(NodeKey), Expand(NodeKey) }
pub struct DecodedNode {
    pub key: NodeKey, pub data: cirrus_core::NodeData,
    pub reservation: crate::budget::Reservation,
}
// Receiver side before admitting a completed read:
if current_generation != result.key.cloud.generation {
    drop(result); // Drops decoded allocation and its reservation together.
    return;
}
```

- [ ] Implement deduplication by NodeKey; separate cloud lifetime generation from
  view-request revision. Camera movement must not invalidate reusable node data.
  Dropping a cloud cancels requests, drops queued results, and acknowledges
  `Detached` only after all worker readers have been released. Continue polling
  nonblocking while cancellation is in progress. Report corrupt hierarchy and
  oversized decoded nodes once with cloud context; do not retry every frame.
- [ ] Write streaming tests with a deterministic barrier-controlled reader job:
  close before read completion, release barrier, assert no old-generation result
  is admitted and budget returns to zero. Test full result channel plus close,
  cached-node eviction, oversized admission rejection, and deduplication. Construct
  real small octrees by copying the fixture pattern from core `tests/reader.rs`
  into renderer `tests/common/mod.rs`; no dependency on ignored large files.
- [ ] Run `cargo test -p cirrus-render --test selection --test streaming`, full
  gates, then `git commit -m "feat: stream additive point cloud detail"`.

## Task 4: GPU splats, upload accounting, and texture viewport

**Files:** Create `crates/cirrus-render/src/{gpu.rs,points.wgsl}` and
`crates/cirrus-render/tests/gpu.rs`; modify engine/lib. Extend app `viewport.rs`.
**Consumes:** `DecodedNode`, camera-relative math, `DrawNode`, `CloudView`.
**Produces:** GPU-backed engine plus these exact integration methods:

```rust
impl ViewerEngine {
    pub fn prepare_frame(&mut self, device: &wgpu::Device,
        queue: &wgpu::Queue, encoder: &mut wgpu::CommandEncoder);
    pub fn color_view(&self) -> Option<&wgpu::TextureView>;
    pub fn viewport_revision(&self) -> u64;
    pub fn after_submit(&mut self, queue: &wgpu::Queue);
}
```

`prepare_frame` resizes its private color/depth targets, polls bounded completions,
uploads up to 8 MiB or 2 ms of staging work, then records the viewport render pass.
`color_view` returns the texture for egui registration. Revision changes only
when the texture is recreated. `after_submit` registers GPU-completion cleanup
for resources retired by this submission. No blocking device polls during frames.

- [ ] Write CPU packing and retirement tests first. Planned vertex shape:

```rust
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub struct GpuPoint {
    pub position: [f32; 3],
    pub record_index: u32,
    pub rgb_intensity: [f32; 4],
}
#[test]
fn gpu_record_has_exact_budgeted_size() {
    assert_eq!(std::mem::size_of::<GpuPoint>(), 32);
}
```

Test 65535 RGB maps to 1, missing RGB fallback is uniform, constant intensity
range returns mid-gray, and eviction bytes stay charged until a simulated
completion marker. Define `pack_node(&NodeData) -> Vec<GpuPoint>`; record indices
are the original node-local indices and survive partial draw selection.
- [ ] Run `cargo test -p cirrus-render --test gpu`; expect missing implementation.
- [ ] Use instanced vertex data: six vertices per point, one instance per record,
  triangle-list topology, no back-face culling. Positions are transformed relative
  to camera origin in vertex shader, then offsets in clip space produce
  pixel-sized quads. Fragment shader discards outside the unit circle and clipped
  cloud-local points. Depth write enabled; nearest visible point wins.

```wgsl
// center_clip is projected camera-relative point; corner is one of six quad corners.
let pixel_ndc = vec2<f32>(2.0 / viewport.x, 2.0 / viewport.y);
out.position = center_clip;
out.position.xy += corner * (point_size * 0.5) * pixel_ndc * center_clip.w;
out.circle = corner;
// In the fragment entry, shared with the later picking pass:
if dot(in.circle, in.circle) > 1.0 { discard; }
```

The snippets describe shader operations; define matching WGSL input/uniform
structures and Rust padded uniform layouts in this task. Use `Rgba8UnormSrgb`
offscreen color, `Depth32Float`, single sampling, and resize with viewport pixels.
Convert encoded RGB to linear before writing to the sRGB target; intensity and
uniform controls follow a documented consistent color convention. Validate with
a known gradient, including mid-values, not only black/white. No surface-format
assumption leaks into the point pipeline.
- [ ] Allocate private upload staging buffers with `COPY_SRC`, and resident
  buffers with `VERTEX | COPY_DST`. Charge staging CPU copies and GPU staging
  bytes until copying completes. Record copies in bounded chunks; a node larger
  than 8 MiB progresses across frames. Account overlap with resident data before
  scheduling uploads. Test an oversized GPU node returns an error rather than
  allocating past limits. Viewport targets have a separate reported fixed budget.
  Drop resident references only after their last submitted draw; schedule cleanup
  with `queue.on_submitted_work_done`. Do not count logical eviction as immediate
  GPU-memory release.
- [ ] In `viewport.rs`, create an encoder using the shared eframe device, call
  prepare, submit on the shared queue, and call after_submit. Register the
  engine's offscreen texture with `egui_wgpu::Renderer::register_native_texture`
  using a linear sampler. On revision change, free the old egui texture ID and
  register the new view; draw an egui Image occupying the viewport. Queue order
  ensures the viewport pass completes before egui samples it. Never create a
  second device or swapchain. The tagged
  [custom rendering example](https://raw.githubusercontent.com/emilk/egui/0.33.3/crates/egui_demo_app/src/apps/custom3d_wgpu.rs)
  demonstrates access to eframe's render state; this plan uses texture composition
  so viewport depth and later integer picking attachments stay independent of egui.
- [ ] Add ignored real-adapter tests rendering a 64x64 fixture into a texture:
  nearer splat occludes farther splat, circle corners are discarded, resize is
  valid, gradient is correct, and uploaded partial nodes never draw uninitialized
  data. Test helper creates an adapter with `pollster` (add dev dependency
  `pollster = "0.4"`), requests a device, renders, and maps readback only in the
  test. Missing adapter returns an explicit test error.
- [ ] Run regular tests/clippy plus
  `cargo test -p cirrus-render --test gpu -- --ignored` on the target GPU.
  Commit: `git commit -m "feat: render streamed point splats"`.

## Task 5: First usable octree viewer and navigation

**Files:** Modify `crates/cirrus-app/src/{app.rs,viewport.rs,lib.rs}`;
create `crates/cirrus-app/src/input.rs`, `crates/cirrus-app/tests/input.rs` and
`docs/desktop-viewer.md`. No full source conversion workflow until Plan 02.
**Consumes:** implemented `ViewerEngine`, camera/types, worker-safe `Octree::open`.
**Produces:** executable opening one octree, fitting it, displaying color controls
and bounded detail, and responding to navigation without blocking the window.

- [ ] Write input-routing tests using
  `ViewportInput { hovered: bool, dragging: bool, keyboard_owned: bool,
  pointer_delta: [f64;2], wheel: f64, middle_down: bool, left_down: bool }` and
  `apply_navigation(camera: &mut Camera, input: ViewportInput, viewport: [u32;2])`.
  Keyboard-owned prevents shortcuts; pointer drags started in the viewport
  continue outside it until release; wheel only affects a hovered viewport.

```rust
let original = camera.distance;
apply_navigation(&mut camera, ViewportInput {
    hovered: false, dragging: false, keyboard_owned: false,
    pointer_delta: [0.0; 2], wheel: 5.0,
    middle_down: false, left_down: false,
}, [1920,1080]);
assert_eq!(camera.distance, original);
```

- [ ] Run `cargo test -p cirrus-app --test input`; expect failure.
- [ ] Implement delta consumption once per frame (egui's total drag delta is not
  an incremental delta). Orbit left drag, pan middle drag, zoom wheel; avoid
  simultaneously routing a properties edit to the camera. Account for viewport
  origin and pixels-per-point when converting egui coordinates to physical pixels.
- [ ] Open file dialog on a worker; accept `.octree` directory or metadata.json.
  Open the reader off-thread and return metadata and Arc through a bounded result
  channel. On UI receipt, fit, attach, and drop the opening reference. Retain only
  metadata/view state in the app. Discard results after cancellation/close.
  Plan 02 folds this one-cloud job into its multi-cloud opening manager rather
  than leaving two opening implementations.
- [ ] Expose Fit, point size (1..20 physical pixels), uniform/RGB/intensity/
  elevation controls with actual schema availability. UI statuses: opening,
  loading detail, ready, or cloud-specific error. Continually repaint during
  interaction/jobs/streaming; sleep when idle. Add a Close action that polls
  Detached before releasing its state.
- [ ] Run all gates and the release application:

```powershell
cargo run --release -p cirrus-app
```

Open `.pointclouds/theatro-cirrus.octree/metadata.json` through the UI. Verify
correct position/scale, navigation, color fallback (this survey's RGB is zero),
and deeper detail without freezes. Open `.pointclouds/color-grid.octree` to
verify RGB gradient. Record actual observations in `docs/desktop-viewer.md`;
do not claim final performance acceptance from this smoke run.
- [ ] Commit: `git commit -m "feat: open and navigate survey octrees"`.
