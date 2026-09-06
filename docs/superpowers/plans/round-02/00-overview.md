# Round 02 Desktop Viewer Implementation Plan: Shared Contract

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Deliver the approved desktop viewer in usable, independently verified slices.

**Architecture:** `cirrus-core` owns disk access and conversion, `cirrus-render`
owns streaming and rendering, and `cirrus-app` owns the window and scene tools.
The main agent owns contracts, coordination, review, and final verification.

**Tech Stack:** Rust, eframe/egui-wgpu/wgpu, glam, serde, native file dialogs.

**Spec:** `docs/superpowers/specs/round-02/desktop-viewer-design.md` (approved).

## Global Constraints

- Windows desktop is the acceptance platform. Source units remain source units.
- Default draw budget: 2,000,000 points across all clouds.
- Default decoded CPU budget: 512 MiB. Default cloud GPU budget: 512 MiB.
- These budgets include in-flight work and are not total-process RSS promises.
- First coarse points: within 2 seconds for a warm existing local octree.
- 1920 x 1080 viewport, 60-second orbit, p95 frame time <= 33.3 ms after loading.
- Run a 10-minute navigation/close/reopen lifecycle acceptance exercise.
- Scene/camera/offset/transform math uses f64; camera-relative GPU data uses f32.
- Point deletion and edited-cloud export belong to Round 03.
- No octree access or filesystem jobs on the UI/render thread.
- All visible detail is additive: child records never replace parent records.
- Keep the original core API compatible and its existing tests passing.
- Implement only this round. No plugin framework, service, Python bindings,
  registration, mesh tools, or advanced lighting.

## Execution and ownership

Execute `01-viewer.md`, `02-workflows.md`, `03-tools.md`, then `04-acceptance.md`.
Each plan consumes the preceding runnable application. Tasks are sequential
unless the orchestrator explicitly isolates file ownership and dependencies.
Write normal prose in files and commits; use caveman for user communication.

User authorized lower-tier subagents. Default small, bounded implementation and
test tasks to `gpt-5.6-luna`; use `gpt-5.6-sol` for larger bounded tasks. The
orchestrator retains GPU lifetime design, memory accounting, numerical correctness,
cross-task integration, and acceptance decisions. Never accept a subagent report
as verification without inspecting its diff and running the relevant checks.
Do not silently upgrade a model or expand scope to finish a task.

At execution start use the existing main checkout or an isolated worktree under
the repository instructions; record its exact location in `PROGRESS.md`.
At each task: failing regression or focused baseline, minimal implementation,
passing focused checks, `cargo test --workspace`, and
`cargo clippy --workspace --all-targets -- -D warnings`, then commit only task
files. Record that SHA and its commit timestamp in the round tracker, synchronize
any active worktree copy, and commit the tracker. GPU-dependent tests are explicit
ignored/manual gates with recorded adapter evidence; absence of a GPU is not a pass.

## Spec coverage and delivery gates

| Approved requirement | Implementation tasks | Required proof |
|---|---|---|
| Native window, first-cloud navigation and display | 01 Tasks 1, 4–5 | Camera tests, real-survey smoke run |
| Additive detail, bounded memory/work and stale loads | 01 Tasks 2–4 | Admission/selection/streaming tests, GPU retirement checks |
| Source conversion, multiple clouds, cancellation and errors | 02 Tasks 1–4 | Worker lifecycle tests, shared-cache detach exercise |
| Fit/presets, visibility and available color modes | 02 Task 3 | Scene math tests and two-cloud controls |
| Whole-cloud transforms, pivot, clipping and Undo/Redo | 03 Task 1 | State restoration and transformed clip tests |
| Visible-point inspection and precise measurements | 03 Tasks 2–3 | Real-adapter picking tests, known-unit fixture |
| Versioned scenes, relink, atomic save and dirty close | 03 Task 4 | Nonempty round trip, failure preservation, close decisions |
| Large datasets, 60-second orbit and ten-minute lifecycle | 04 Tasks 1–2 | Raw samples, measured thresholds and interaction evidence |
| Windows executable and user instructions | 04 Task 3 | Release launch, executable hash and documented controls |

Total: 16 implementation tasks (5 + 4 + 4 + 3). Planning completion is not
implementation completion. Record each task separately in `PROGRESS.md`.

## Boundary types

The following are planned public interfaces, not existing code. Define them in
Plan 01 at the named files; later plans must consume these names. Internal helper
names are local to their task. Re-export boundary types from `cirrus-render`.

`crates/cirrus-render/src/types.rs`:

```rust
use cirrus_core::{Aabb, NodeId};
use glam::{DQuat, DVec3};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct CloudKey { pub id: u64, pub generation: u64 }
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct NodeKey { pub cloud: CloudKey, pub node: NodeId }
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Transform {
    pub translation: DVec3,
    pub rotation: DQuat,
    pub pivot: DVec3, // cloud-local, relative to metadata.offset
}
impl Transform {
    pub fn identity(pivot: DVec3) -> Self;
    pub fn local_to_world(&self, local: DVec3, offset: DVec3) -> DVec3;
    pub fn world_to_local(&self, world: DVec3, offset: DVec3) -> DVec3;
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ClipBox { pub bounds: Aabb, pub keep_inside: bool }
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ColorMode { Rgb, Intensity, Elevation, Uniform([f32; 3]) }
#[derive(Clone, Debug)]
pub struct CloudView {
    pub key: CloudKey,
    pub visible: bool,
    pub transform: Transform,
    pub clip: Option<ClipBox>,
    pub color: ColorMode,
    pub point_size: f32, // physical pixels
}
#[derive(Clone, Copy, Debug)]
pub struct RenderLimits { pub point_budget: u64, pub cpu_bytes: u64, pub gpu_bytes: u64 }
impl Default for RenderLimits {
    fn default() -> Self {
        Self { point_budget: 2_000_000, cpu_bytes: 512*1024*1024,
            gpu_bytes: 512*1024*1024 }
    }
}
#[derive(Clone, Debug)]
pub struct PointRef {
    pub cloud: CloudKey,
    pub node_name: String,
    pub record_index: u32,
    pub local_position: DVec3,
}
#[derive(Clone, Debug)]
pub struct PickHit { pub point: PointRef, pub rgb: Option<[u16; 3]>,
    pub intensity: Option<u16>, pub normal: Option<[f32; 3]>,
    pub extras: Vec<(String, f32)> }
```

`Transform::local_to_world` is `offset + pivot + rotation*(local-pivot) +
translation`. The inverse uses the conjugate of a validated unit quaternion.
Rotation UI uses degrees in XYZ order; persistent rotation is a unit quaternion
in xyzw order. No scale transform in this round. Evaluate transformed box corners
in f64. In GPU uniforms, subtract camera origin from `offset + pivot + translation`
in f64 before narrowing. Shader rotates `(local-pivot)`; clip tests use original
cloud-local coordinates. Elevation uses transformed world Z with a stable range
computed from transformed bounds. RGB u16 normalizes by 65535, intensity uses
metadata range with a defined constant-range fallback.

`crates/cirrus-render/src/camera.rs`:

```rust
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Projection { Perspective, Orthographic }
#[derive(Clone, Debug)]
pub struct Camera {
    pub target: glam::DVec3, pub yaw: f64, pub pitch: f64,
    pub distance: f64, pub vertical_fov: f64, pub ortho_height: f64,
    pub projection: Projection,
}
impl Camera {
    pub fn fit(bounds: cirrus_core::Aabb, aspect: f64) -> Self;
    pub fn orbit(&mut self, delta: [f64; 2]);
    pub fn pan(&mut self, delta: [f64; 2], viewport: [u32; 2]);
    pub fn zoom(&mut self, wheel: f64);
    pub fn origin(&self) -> glam::DVec3;
    pub fn view_projection(&self, viewport: [u32; 2]) -> glam::DMat4;
}
```

Use Z-up world coordinates, right-handed camera, WebGPU depth [0,1]. The camera
matrix operates on coordinates relative to `origin()`, never global f32 values.
Fit uses the transformed visible bounds, honors aspect, and handles a single
point with a finite minimum view distance. Canonical views must avoid singular
up/direction combinations.

`crates/cirrus-render/src/engine.rs` is the nonblocking app facade:

```rust
pub struct ViewerEngine { /* concrete private worker/cache/GPU state */ }
pub enum RenderEvent {
    Detached(CloudKey),
    Error { cloud: CloudKey, message: String },
    Pick { request: u64, hit: Option<PickHit> },
}
impl ViewerEngine {
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue,
        format: wgpu::TextureFormat, limits: RenderLimits) -> Self;
    pub fn attach(&mut self, key: CloudKey, octree: std::sync::Arc<cirrus_core::Octree>);
    pub fn detach(&mut self, key: CloudKey);
    pub fn set_view(&mut self, camera: Camera, viewport: [u32; 2], clouds: Vec<CloudView>);
    pub fn request_pick(&mut self, request: u64, pixel: [u32; 2]);
    pub fn drain_events(&mut self) -> Vec<RenderEvent>;
    pub fn stats(&self) -> RenderStats;
}
#[derive(Clone, Copy, Debug, Default)]
pub struct RenderStats {
    pub visible_points: u64, pub cpu_bytes: u64, pub gpu_bytes: u64,
    pub pending_loads: u32, pub pending_uploads: u32, pub retired_gpu_bytes: u64,
}
```

`Detached` acknowledges that renderer workers and queued inspection/load work no
longer hold the reader. Application code must also drop its own references before
conversion replaces that path. Memory fields include reservations, not merely
resident buffers. GPU bytes include retired buffers until completion. Default
queues: 32 node requests, 8 decoded results, two read workers, one hierarchy
worker, all bounded. Poll completion without blocking. `drain_events` has a
bounded event backlog; coalesce errors and latest statistics. `set_view` replaces
the pending view snapshot rather than enqueuing every mouse move.

Plan 01 defines renderer integration method details in `gpu.rs` and `viewport.rs`.
Plan 03 implements asynchronous picking behind the already declared facade;
until then `request_pick` is not exposed by the UI. Explicit unsupported errors
are preferable to fake successful picks while that task is incomplete.

## Repository facts to preserve

- `Octree::children` expands hierarchy and swallows errors into logs. Add
  `try_children(NodeId) -> cirrus_core::Result<Vec<NodeId>>` while preserving
  the old behavior. Both remain worker-only from the viewer.
- `NodeData` allocates positions, optional RGB/intensity/normals and all extras.
  Budget before calling `read_node`; record stride alone is not decoded size.
- Hierarchy snapshots use cloud-global bounding boxes; normalize local clip
  coordinates by subtracting metadata offset. Hierarchy tables grow inside the
  existing reader; report their overhead separately, release on close.
- `open_or_convert` validates the entire cache before reuse and can replace a
  stale output. Run it only on the opening worker after a path-ownership gate.
- No caller may assume the original 19 GiB conversion budget is a hard process
  RSS limit. Preserve core memory-admission errors and report them in the UI.

## Sources and dependency lock

The exact dependency matrix and primary-source verification are recorded in
Plan 01 Task 1. Use those pins throughout the round; do not mix egui/wgpu versions
between the renderer and the application. Commit Cargo.lock with the first
runnable slice and use `--locked` in release acceptance.
