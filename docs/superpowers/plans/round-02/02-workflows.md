# Desktop Viewer Workflows Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Open multiple clouds without blocking navigation, control their display, and close or rebuild them safely.

**Architecture:** Scene owns UI records. OpenManager owns queued jobs and temporary reader results. ViewerEngine owns attached readers. A path gate coordinates their lifetimes before any cache replacement.

**Tech Stack:** Plan 01 dependency pins, existing cirrus-core conversion/cache APIs, bounded worker channels.

**Spec:** `docs/superpowers/specs/round-02/desktop-viewer-design.md`

## Global Constraints

- Consume `00-overview.md` and Plan 01 interfaces without duplicate renderer types.
- Existing octree directories/metadata.json open directly; LAS/LAZ/E57/PLY use the existing cache converter. Each selected input is a separate cloud.
- All filesystem access, native picker calls, conversion and reader creation run off the UI/render thread.
- Default global limits remain 2,000,000 points and 512 MiB each decoded CPU/cloud GPU memory, including in-flight work.
- Source-cache validation may replace stale output even with force=false. Acquire exclusive path ownership before every open_or_convert call.
- No CloudState retains Arc<Octree>. Rebuild waits for renderer and opening-worker references to disappear.
- Cancellation uses the existing core token and cleanup behavior; do not promise transactional cache replacement beyond the core's guarantees.
- Full workspace tests and clippy are required before every task commit.
- Plan 03 adds manipulation/persistence; point deletion and edited-cloud export remain Round 03.

## Task 1: Background opening and scene records

**Files:** Create `crates/cirrus-app/src/scene.rs` and `open_jobs.rs`; modify app `lib.rs`, `app.rs`, and `Cargo.toml` (tempfile dev dependency for file tests).
**Consumes:** `ViewerEngine::attach`, `CloudKey`, `CloudView`, `Camera`, `RenderLimits`; core `open_or_convert(&Path, Option<ConvertOptions>, ProgressFn, &CancelToken)`. ProgressFn is already a reference alias.
**Produces:** records below; signatures are boundary declarations, implemented by this task.

```rust
pub struct Scene {
    pub clouds: Vec<CloudState>, pub camera: Camera,
    pub limits: RenderLimits, pub selected_cloud: Option<CloudKey>,
}
pub struct CloudState {
    pub key: CloudKey, pub name: String,
    pub metadata: cirrus_core::format::metadata::Metadata,
    pub original_input: PathBuf, pub output_path: PathBuf,
    pub source_identity: SourceIdentity, pub view: CloudView,
}
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct SourceIdentity {
    pub files: Vec<cirrus_core::format::metadata::SourceFingerprint>,
}
impl SourceIdentity {
    pub fn of_paths(paths: &[PathBuf]) -> cirrus_core::Result<Self>;
    pub fn from_cache(output: &Path) -> cirrus_core::Result<Self>;
    pub fn matches_disk(&self) -> bool;
}
#[derive(Clone, Debug)]
pub enum OpenRequest {
    Existing(PathBuf), Source { input: PathBuf, output: Option<PathBuf> },
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OpenErrorKind {
    UnsupportedInput, MissingPath, DestinationDenied, CorruptCache,
    MemoryAdmission, BusyPath, Worker, Render,
}
#[derive(Clone, Debug)]
pub struct OpenError {
    pub cloud: Option<CloudKey>, pub kind: OpenErrorKind,
    pub message: String, pub retryable: bool,
}
pub struct OpenResult {
    pub key: CloudKey, pub metadata: cirrus_core::format::metadata::Metadata,
    pub original_input: PathBuf, pub output_path: PathBuf,
    pub source_identity: SourceIdentity, pub octree: Arc<cirrus_core::Octree>,
}
pub enum OpenJobEvent {
    Progress { job: u64, fraction: f32, message: String },
    Ready { job: u64, result: OpenResult },
    Failed { job: u64, error: OpenError }, Cancelled { job: u64 },
}
pub struct OpenManager { /* queued requests, worker handle, live keys, path leases */ }
impl OpenManager {
    pub fn new() -> Self;
    pub fn submit(&mut self, request: OpenRequest) -> Result<u64, OpenError>;
    pub fn poll(&mut self) -> Vec<OpenJobEvent>;
    pub fn cancel(&mut self, job: u64);
}
```

- [ ] Write identity regression in scene.rs before implementation:

```rust
#[test]
fn identity_detects_changed_file_length() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("octree.bin");
    std::fs::write(&path,[0_u8]).unwrap();
    let before = SourceIdentity::of_paths(&[path.clone()]).unwrap();
    std::fs::write(&path,[0_u8,1]).unwrap();
    assert_ne!(before,SourceIdentity::of_paths(&[path]).unwrap());
    assert!(!before.matches_disk());
}
```

- [ ] Run `cargo test -p cirrus-app --lib identity_detects_changed_file_length`; expect missing SourceIdentity.
- [ ] Implement of_paths using SourceFingerprint::of and deterministic path sorting. from_cache uses exactly metadata.json, hierarchy.bin and octree.bin. It must not require original source files still to exist. matches_disk delegates to all fingerprints. Document path/size/mtime limitations; do not hash multi-gigabyte data.
- [ ] Fold Plan 01's temporary open worker into OpenManager. Maintain one active open/conversion worker, up to 32 queued requests, bounded terminal-result channel capacity 1, and one coalesced progress slot. poll drains at most 16 events per frame. Overflow submit returns a contextual busy error. Do not spawn a thread for every selected file.
- [ ] Allocate monotonically increasing job IDs and CloudKeys inside submit. Live-key membership controls publication; cancellation removes membership before setting its AtomicBool. Worker checks cancellation before starting and publishing; poll drops late Ready readers before releasing path ownership. Never let a progress update block terminal completion.
- [ ] Existing metadata.json resolves to its parent; call Octree::open directly under a read lease. Source inputs choose an explicit output or core octree_path_for; obtain an exclusive lease before validation/conversion. Before Task 2's detach/rebuild orchestration exists, reject conflicting opens with BusyPath. Use this worker call with a local progress closure and token:

```rust
let options = cirrus_core::ConvertOptions {
    inputs: vec![input.clone()], output: output.clone(), spacing: None,
    memory_budget: Some(8 * 1024 * 1024 * 1024), threads: Some(4), force: false,
};
let octree = cirrus_core::convert::cache::open_or_convert(
    &input, Some(options), &progress, &cancel)?;
let metadata = octree.metadata().clone();
let source_identity = SourceIdentity::from_cache(&output)?;
```

  Expose conversion budget/thread fields using these defaults. Preserve core memory-admission errors. A denied destination produces DestinationDenied with a Choose destination action; cancellation is its own event. App converts Ready to CloudState, transfers the Arc to engine.attach, then releases its temporary reference. CloudView initially uses identity transform around the local bounds center, no clip, visible=true, size=2, RGB when available else elevation.
- [ ] Add worker tests using tiny converted fixtures: Existing still opens after original input removal; cancelled completion never attaches; ready result transfers ownership once. Adapt the existing core reader-test fixture writer into app test support with declared direct dev dependencies, rather than importing another crate's private tests. Hold completion with test channels to exercise cancellation deterministically.
- [ ] Run focused test, `cargo test --workspace`, and `cargo clippy --workspace --all-targets -- -D warnings`. Commit named files and Cargo.lock: `git commit -m "feat: add nonblocking cloud opening workflow"`.

## Task 2: Mapped paths, close and rebuild

**Files:** Modify app `open_jobs.rs`, `scene.rs`, `app.rs`; tests in open_jobs.rs.
**Consumes:** Task 1 ownership records and `RenderEvent::Detached(CloudKey)`.
**Produces:** lifecycle methods plus a pure path-conflict predicate used by the lease gate.

```rust
pub fn paths_overlap(a: &Path, b: &Path) -> bool {
    a.starts_with(b) || b.starts_with(a)
}
impl OpenManager {
    pub fn request_rebuild(&mut self, key: CloudKey, source: PathBuf,
        output: PathBuf) -> Result<u64, OpenError>;
    pub fn close_cloud(&mut self, key: CloudKey);
    pub fn take_detach_requests(&mut self) -> Vec<CloudKey>;
    pub fn accept_render_event(&mut self, event: &RenderEvent);
}
```

- [ ] Write regression before path gate:

```rust
#[test]
fn ownership_conflicts_in_both_ancestor_directions() {
    let a = Path::new("cache/a.octree");
    assert!(paths_overlap(a,a));
    assert!(paths_overlap(a,Path::new("cache")));
    assert!(paths_overlap(a,Path::new("cache/a.octree/nested")));
    assert!(!paths_overlap(a,Path::new("cache/ab.octree")));
}
```

- [ ] Run `cargo test -p cirrus-app --lib ownership_conflicts`; expect missing predicate.
- [ ] Canonicalize existing paths off-thread; for new outputs canonicalize nearest existing parent and append normalized remaining components. Resolve junctions/symlinks, normalize extended prefixes and case for conservative Windows comparisons. paths_overlap operates on those normalized keys, never raw user strings. Reject output ancestors as well as descendants of mapped caches.
- [ ] Each lease stores a set of reader CloudKeys, opening jobs and an optional writer job. Multiple read-only opens may share a valid cache; a writer requires no overlapping readers, workers or writer. Acquire lease before Octree::open; transfer worker lease to attached cloud without a gap. Every open_or_convert is a writer even force=false. Downgrade only after it returns a reader successfully.
- [ ] Rebuild queues closure of every cloud sharing its output, not just the selected key. App drains take_detach_requests and calls engine.detach; manager never owns engine. Invalidate live keys before detach, drop pending Ready Arcs, and wait for worker exits plus every corresponding Detached event. Only then acquire writer lease and run force=true conversion with a fresh generation. A cancelled rebuild never restarts itself.
- [ ] Add deterministic integration regressions with real tiny octrees and a barrier-controlled conversion worker: two clouds sharing one output need both acknowledgments; stale Ready is dropped after cancellation; a live node worker delays detach; cancelled rebuild does not call converter. Add Windows junction/case alias tests using temporary directories; explicitly report an unavailable junction capability instead of silently claiming that gate passed.
- [ ] Run focused/full gates. Manually open two clouds, close one during loads, rebuild a shared cache, and navigate the remaining cloud. Commit named files: `git commit -m "feat: make cloud close and cache rebuild safe"`.

## Task 3: Cloud list and display controls

**Files:** Modify app `scene.rs`, `app.rs`; tests in scene.rs.
**Consumes:** CloudState, metadata attribute names/ranges, CloudView, Camera.
**Produces:** mutations and transformed bounds used by Plan 03.

```rust
pub fn color_supported(mode: ColorMode, has_rgb: bool, has_intensity: bool) -> bool {
    match mode { ColorMode::Rgb => has_rgb, ColorMode::Intensity => has_intensity,
        ColorMode::Elevation | ColorMode::Uniform(_) => true }
}
pub fn transformed_bounds(cloud: &CloudState) -> cirrus_core::Aabb;
impl Scene {
    pub fn selected(&self) -> Option<&CloudState>;
    pub fn set_visible(&mut self, key: CloudKey, visible: bool) -> Result<(), String>;
    pub fn set_color_mode(&mut self, mode: ColorMode) -> Result<(), String>;
    pub fn set_point_size(&mut self, key: CloudKey, pixels: f32) -> Result<(), String>;
    pub fn fit_all(&mut self, viewport: [u32;2]);
    pub fn fit_selected(&mut self, viewport: [u32;2]);
    pub fn top(&mut self);
    pub fn front(&mut self);
    pub fn side(&mut self);
}
```

- [ ] Write capability regression:

```rust
#[test]
fn display_modes_follow_available_attributes() {
    assert!(!color_supported(ColorMode::Rgb,false,true));
    assert!(color_supported(ColorMode::Intensity,false,true));
    assert!(color_supported(ColorMode::Elevation,false,false));
    assert!(color_supported(ColorMode::Uniform([0.5;3]),false,false));
}
```

- [ ] Run `cargo test -p cirrus-app --lib display_modes`; expect failure.
- [ ] Build left cloud list with selection/visibility/close and center viewport, right properties, bottom job/status bar. Picker and dropped files enqueue the same requests. Display metadata, conversion progress and contextual failures without modal blocking. Point size is finite physical pixels 1..20; unsupported color changes return an error and preserve old value. Disable unavailable RGB/intensity UI controls and explain why.
- [ ] transformed_bounds subtracts metadata.offset from each of eight global box corners, applies view.transform.local_to_world, and unions results in f64. Fit all uses visible clouds; fit selected uses only a visible selected cloud; empty/hidden selection leaves camera unchanged. Define tests with one cloud [-1,1]^3 and a second [1,3]^3: selecting second fits target [2,2,2], hiding it preserves previous camera.
- [ ] Camera presets use Z-up and finite yaw/pitch bases: Front eye along -Y, Side along +X, Top along +Z with +Y screen-up. Derive right/up from yaw/pitch analytically so Top does not cross parallel up/direction vectors. Preserve target/distance; expose Perspective/Orthographic. Only viewport-owned drag/wheel input changes camera.
- [ ] Send current camera/CloudViews through engine.set_view. Display actual global render counters. Keep limits at configured defaults until scene loading applies explicit saved limits in Plan 03. Add state tests for rejected edits, transformed fitting and finite presets; manually toggle two clouds and compare all four color modes. Run focused/full gates. Commit named files: `git commit -m "feat: add cloud list and display controls"`.

## Task 4: Recovery and orderly shutdown

**Files:** Modify app `open_jobs.rs`, `app.rs`; tests in open_jobs.rs.
**Consumes:** OpenError, cancellation, worker completion and renderer detach.
**Produces:** retry and nonblocking shutdown status.

```rust
#[derive(Clone, Copy, Debug, Default)]
pub struct ShutdownReport { pub running_jobs: u32, pub awaiting_detach: u32 }
impl ShutdownReport {
    pub fn complete(self) -> bool { self.running_jobs == 0 && self.awaiting_detach == 0 }
}
impl OpenManager {
    pub fn retry(&mut self, job: u64, destination: PathBuf) -> Result<u64, OpenError>;
    pub fn shutdown(&mut self) -> ShutdownReport;
}
```

- [ ] Write completion regression:

```rust
#[test]
fn shutdown_requires_workers_and_readers_to_finish() {
    assert!(!ShutdownReport { running_jobs: 1, awaiting_detach: 0 }.complete());
    assert!(!ShutdownReport { running_jobs: 0, awaiting_detach: 1 }.complete());
    assert!(ShutdownReport::default().complete());
}
```

- [ ] Run `cargo test -p cirrus-app --lib shutdown_requires`; expect failure.
- [ ] Classify core errors with source/output context; missing/unsupported, denied destination, corrupt metadata/hierarchy/node, memory admission and worker/render failure have distinct messages. Preserve other ready clouds and camera. Retry clones original request with chosen destination, allocates fresh job/key, and respects the same lease gate. Do not retry corruption or destructive rebuild silently.
- [ ] shutdown is idempotent: stop submissions, cancel queued/active opens, request detach for live clouds, and report unjoined workers plus unacknowledged detaches. App keeps polling/repainting while native close is cancelled with egui's CancelClose command. Join only handles whose is_finished is true; never block an ordinary frame waiting on a worker. Finish native close after report.complete and renderer GPU retirement settles. Plan 03 later places its dirty-scene dialog before starting this protocol.
- [ ] Test with actual barrier-controlled jobs: close remains pending until worker exit and renderer acknowledgment; repeated shutdown issues no duplicate detaches; failure of one opening job preserves another attached cloud; cancelled jobs cannot be retried implicitly. Manually cancel conversion and close while loading. Run focused/full gates and commit named files: `git commit -m "feat: handle viewer open errors and shutdown"`.
