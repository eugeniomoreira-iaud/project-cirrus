# Desktop Viewer Tools Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Manipulate whole clouds, inspect visible points, measure distances, and save/reopen scenes.

**Architecture:** Scene tools edit the existing CloudView; GPU picking reuses the
point pass and returns stable record references asynchronously. Persistence uses
explicit JSON records and the existing file-job infrastructure.

**Tech Stack:** Plan 01 pins, glam f64, wgpu 27.0.1, serde, tempfile 3.

**Spec:** `docs/superpowers/specs/round-02/desktop-viewer-design.md`

## Global Constraints

- Plans 01–02 and `00-overview.md` define all consumed renderer/scene interfaces.
- All point deletion and edited-cloud export remain Round 03.
- Cloud transforms and clipping are reversible scene changes; no octree writes.
- 512 MiB CPU/GPU cloud budgets include picking staging and retained resources.
- Camera/transform/measurement math is f64; source units are explicit.
- UI and render threads never perform filesystem work or blocking readback.
- `SourceIdentity.files` uses existing path/size/mtime fingerprints, not whole-file hashing.
- Full workspace tests and clippy are required at every task before commit.

## Task 1: Transform/clip controls, pivot overlay and Undo/Redo

**Files:** Create `crates/cirrus-app/src/undo.rs`; modify
`crates/cirrus-app/src/{lib.rs,scene.rs,app.rs,viewport.rs}`.
**Tests:** undo.rs and scene.rs unit tests.
**Consumes:** CloudState.view, Transform, ClipBox, camera and transformed_bounds
from earlier plans. **Produces:** typed edit history and validated scene mutations.

```rust
#[derive(Clone, Debug)]
pub enum EditCommand {
    Transform { key: CloudKey, before: Transform, after: Transform },
    Clip { key: CloudKey, before: Option<ClipBox>, after: Option<ClipBox> },
}
#[derive(Default)]
pub struct UndoStack { undo: Vec<EditCommand>, redo: Vec<EditCommand> }
impl UndoStack {
    pub fn push(&mut self, command: EditCommand);
    pub fn undo(&mut self) -> Option<EditCommand>;
    pub fn redo(&mut self) -> Option<EditCommand>;
    pub fn remove_cloud(&mut self, key: CloudKey);
}
impl Scene {
    pub fn set_transform(&mut self, key: CloudKey, value: Transform) -> Result<(), String>;
    pub fn set_clip(&mut self, key: CloudKey, value: Option<ClipBox>) -> Result<(), String>;
    pub fn reset_transform(&mut self, key: CloudKey) -> Result<(), String>;
    pub fn reset_clip(&mut self, key: CloudKey) -> Result<(), String>;
    pub fn undo(&mut self) -> bool;
    pub fn redo(&mut self) -> bool;
    pub fn is_dirty(&self) -> bool;
}
```

Add Scene fields `history: UndoStack`, `revision: u64`, `saved_revision: u64`;
CloudState gains `persistent_cloud_id: u64` assigned once per scene entity.
Do not add a second selected_cloud field. Runtime CloudKey generations are
never persisted. Persistent IDs are unique inside a scene; next ID is checked
max+1 and duplicate IDs are rejected on load.

- [ ] Write regression before UndoStack implementation:

```rust
#[test]
fn new_edit_clears_redo() {
    let mut history = UndoStack::default();
    let key = CloudKey { id: 1, generation: 1 };
    let before = Transform::identity(glam::DVec3::ZERO);
    let mut after = before;
    after.translation = glam::DVec3::X;
    history.push(EditCommand::Transform { key, before, after });
    assert!(history.undo().is_some());
    history.push(EditCommand::Clip { key, before: None, after: None });
    assert!(history.redo().is_none());
}
```

- [ ] Run `cargo test -p cirrus-app --lib new_edit_clears_redo`; expect missing history implementation.
- [ ] Implement 128-command history; remove oldest beyond that bound. Undo applies
  before, redo after, without pushing another command. New accepted edits clear
  redo. Drop commands for closed/replaced generations. One numeric edit/drag
  commits one command on release or Enter; intermediate previews do not fill
  history. Cancel restores the before snapshot. Only real state changes increase
  revision; display/camera/cloud-list/measurement changes also mark scene dirty.
- [ ] Validate finite translation/pivot and quaternion length, reject zero
  quaternion, normalize within tolerance 1e-6, reject other non-unit values.
  UI conversion uses `DQuat::from_euler(EulerRot::XYZ, x.to_radians(),
  y.to_radians(), z.to_radians())`. Default/reset pivot is
  `DVec3::from_array(metadata.bounding_box.min) * 0.5 +
  DVec3::from_array(metadata.bounding_box.max) * 0.5 -
  DVec3::from_array(metadata.offset)`. Reset translation/rotation
  preserves that default pivot. Implement finite/inverted-bounds validation.
- [ ] Clip UI shows cloud-local bounds directly; initializing from global bounds
  subtracts metadata.offset exactly once. Inside uses inclusive min/max; Outside
  keeps the logical complement. Disabled and reset both set None. The box follows
  Transform. Add numeric min/max and inside/outside controls plus projected box
  outline; corner projection uses current camera-relative math.
- [ ] Pivot world position is `offset + pivot + translation`. Draw an overlay
  crosshair and clip wireframe using projected f64 positions, clipped to the
  viewport. Match color-pass clipping using the original local point, not world
  coordinates after rotation.
- [ ] Add tests for rotation around a nonzero pivot, translated/rotated clip box,
  invalid numeric edits leaving state unchanged, actual scene Undo/Redo state
  restoration, and coalesced preview commits. Manually verify numeric fields do
  not orbit camera. Run focused/full gates and commit named files:
  `git commit -m "feat: manipulate cloud transforms and clips"`.

## Task 2: Asynchronous visible-point picking and inspection

**Files:** Create `crates/cirrus-render/src/picking.rs` and
`crates/cirrus-render/tests/picking_gpu.rs`; modify render lib.rs, engine.rs,
gpu.rs and points.wgsl; modify app.rs and app viewport.rs.
**Consumes:** ViewerEngine::request_pick, RenderEvent::Pick, PointRef/PickHit,
GpuPoint.record_index, exact current draw packet and offscreen viewport.
**Produces:** asynchronous pick implementation behind the existing facade.

```rust
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PickId { pub draw_slot: u32, pub record_index: u32 }
pub fn decode_id(raw: [u32; 2], depth: f32) -> Option<PickId> {
    if raw[0] == u32::MAX || raw[1] == u32::MAX
        || !depth.is_finite() || !(0.0..1.0).contains(&depth) {
        return None;
    }
    Some(PickId { draw_slot: raw[0], record_index: raw[1] })
}
pub fn row_pitch(bytes: u32) -> Option<u32> {
    bytes.checked_add(255).map(|n| (n / 256) * 256)
}
```

- [ ] Write ID/alignment regressions:

```rust
#[test]
fn picking_preserves_record_zero_and_rejects_background() {
    assert_eq!(decode_id([7,0], 0.5), Some(PickId { draw_slot: 7, record_index: 0 }));
    assert_eq!(decode_id([u32::MAX,u32::MAX], 1.0), None);
    assert_eq!(decode_id([7,0], f32::NAN), None);
    assert_eq!(row_pitch(8), Some(256));
    assert_eq!(row_pitch(260), Some(512));
    assert_eq!(row_pitch(u32::MAX), None);
}
```

- [ ] Run `cargo test -p cirrus-render --lib picking`; expect missing functions.
- [ ] Define private `PickSnapshot` containing camera, physical viewport,
  cloud views, frozen DrawNodes and a draw-slot table mapping each slot to
  `(NodeKey, node_name)`. Retain the referenced GPU buffers until that pick
  submission finishes. Do not copy all decoded point attributes into the slot
  table. Keep at most two readbacks in flight and one queued replacement click.
  Draw-slot IDs are transient; PointRef retains node name and original record
  index. Map to CloudKey from the frozen slot table only.
- [ ] Render on click with same splat shader operations, transform uniforms,
  clipping, visible DrawNodes, depth/radius rules and viewport as that snapshot.
  Use `Rg32Uint` for `(draw_slot, record_index)`, `R32Float` color for fragment
  depth, and `Depth32Float` for occlusion. Integer ID target clears to UINT_MAX;
  depth value target clears to 1.0. The color and ID passes share vertex/mask
  functions in points.wgsl; never approximate picking with bounding boxes.
- [ ] Copy exactly the clicked pixel from both color attachments to aligned
  readback slices (offsets 0 and 256; total buffer at least 512 bytes). `bytes_per_row`
  is 256 and copy extent is [1,1,1]. Use MAP_READ|COPY_DST buffers. Asynchronous
  map callback reports completion through a bounded channel. Poll device without
  waiting; never read an unmapped buffer. Release mappings and reservations after
  decoding, even on stale request, miss, GPU error or cloud close.
- [ ] Interpret egui click relative to viewport top-left and pixels-per-point;
  clamp only valid inside clicks, reject minimized zero dimensions. Capture
  snapshot at click time, not after later camera motion. Keep last request ID
  and tool epoch in app; Escape/tool switch/resize invalidates pending picks.
  Cloud closure/rebuild invalidates by generation. A camera move after submission
  may either retain the click's frozen geometry or discard it consistently;
  select discard on camera revision change to avoid surprising overlays.
- [ ] Resolve a hit's original local position and attributes on a read worker.
  If decoded data was evicted, reserve decoded memory and reread that node through
  the existing bounded path, index its original record, and return PickHit.
  If too large to admit, return a cloud-context error rather than bypass budget.
  Resolve stable node names through worker hierarchy traversal; validate indices.
  Inspect panel shows world coordinates, RGB/intensity, normals and all extras
  present in the hit, plus the loaded-detail picking limitation.
- [ ] Write ignored adapter tests using Plan 01's GPU fixture helper: two splats
  on the same pixel at different depths; one hidden/clipped foreground splat;
  nonzero viewport origin/DPI; partial node draw; record zero; background;
  completion after resize/close; and original-record identity after an eviction.
  The test file path above must actually exist. Missing GPU fails that gate.
- [ ] Run unit/full gates and
  `cargo test -p cirrus-render --test picking_gpu -- --ignored` on target GPU.
  Commit all named files: `git commit -m "feat: inspect visible points asynchronously"`.

## Task 3: Measurements with stable endpoints

**Files:** Create `crates/cirrus-app/src/measurements.rs`; modify app lib.rs,
scene.rs, app.rs and viewport.rs. Tests in measurements.rs.
**Consumes:** PickHit, CloudState.persistent_cloud_id/source_identity/view,
Transform and camera. **Produces:** endpoint records and two-click tool.

```rust
#[derive(Clone, Debug)]
pub struct MeasurementEndpoint {
    pub persistent_cloud_id: u64, pub source_identity: SourceIdentity,
    pub node_name: String, pub record_index: u32, pub local_position: glam::DVec3,
}
#[derive(Clone, Debug)]
pub struct Measurement { pub first: MeasurementEndpoint, pub second: MeasurementEndpoint }
#[derive(Default)]
pub struct MeasurementTool { pub pending: Option<MeasurementEndpoint> }
impl MeasurementTool {
    pub fn click(&mut self, endpoint: MeasurementEndpoint) -> Option<Measurement>;
    pub fn cancel(&mut self);
}
pub fn endpoint_distance(a: glam::DVec3, ta: &Transform, oa: glam::DVec3,
    b: glam::DVec3, tb: &Transform, ob: glam::DVec3) -> f64
{
    ta.local_to_world(a, oa).distance(tb.local_to_world(b, ob))
}
impl Measurement { pub fn world_distance(&self, scene: &Scene) -> Option<f64>; }
```

Scene gains `measurements: Vec<Measurement>`; the tool owns only an incomplete
first endpoint so persistence has one authoritative measurement collection.

- [ ] Write the precision test before implementation:

```rust
#[test]
fn unit_distance_survives_large_offset_and_transform() {
    let mut t = Transform::identity(glam::DVec3::ZERO);
    t.rotation = glam::DQuat::from_rotation_z(0.6);
    t.translation = glam::DVec3::new(10.0,20.0,30.0);
    let offset = glam::DVec3::new(700000.0,9500000.0,100.0);
    let d = endpoint_distance(glam::DVec3::ZERO,&t,offset,glam::DVec3::X,&t,offset);
    assert!((d-1.0).abs() < 0.01);
}
```

- [ ] Run `cargo test -p cirrus-app --lib measurements`; expect missing functions.
- [ ] First accepted pick stores an endpoint; second yields Measurement and
  clears pending. Add result to Scene, increment revision, render two markers,
  connecting line and f64 distance in source units. A drag must not count as a
  point click. Escape clears pending and increments tool epoch to reject late
  readbacks. A miss leaves pending unchanged and displays a short miss status.
- [ ] `world_distance` looks up both persistent IDs and verifies their current
  identity before using metadata offsets/transforms. Support endpoints on two
  different clouds. Recompute distance after transforms. Closed or changed
  sources invalidate endpoints. Missing/relinked sources retain unavailable
  entries; explicitly closing a cloud removes its measurements as a scene edit
  so saves contain no dangling cloud IDs. Do not substitute coordinates from a new source.
- [ ] Add tests for first/second click behavior, Escape plus late hit, two-cloud
  independent translations, same-cloud rigid transform preserving distance,
  identity mismatch and missing cloud. Test marker projection near large
  offsets. Run focused/full gates; manually measure known 1-unit fixture.
- [ ] Commit: `git commit -m "feat: measure transformed point distances"`.

## Task 4: Scene JSON, atomic save, relink and dirty close

**Files:** Create `crates/cirrus-app/src/scene_file.rs`; modify app Cargo.toml
(add tempfile as normal dependency), lib.rs, scene.rs, open_jobs.rs and app.rs.
**Tests:** scene_file.rs unit tests and
`crates/cirrus-app/tests/scene_roundtrip.rs` using tiny converted fixtures.
**Consumes:** existing scene/endpoint types and background opening manager.
**Produces:** explicitly versioned JSON records and file job APIs.

```rust
// Derive Serialize, Deserialize, Clone, Debug and PartialEq on all DTOs.
pub struct SceneFileV1 {
    pub version: u32, pub clouds: Vec<CloudDto>, pub camera: CameraDto,
    pub limits: LimitsDto, pub measurements: Vec<MeasurementDto>,
}
pub struct CloudDto {
    pub id: u64, pub name: String, pub original_input: String,
    pub output_path: String, pub source_identity: SourceIdentity,
    pub visible: bool, pub point_size: f32, pub color: ColorDto,
    pub transform: TransformDto, pub clip: Option<ClipDto>,
}
pub struct TransformDto {
    pub translation: [f64;3], pub pivot: [f64;3], pub rotation_xyzw: [f64;4],
}
pub struct ClipDto { pub min: [f64;3], pub max: [f64;3], pub keep_inside: bool }
pub enum ColorDto { Rgb, Intensity, Elevation, Uniform([f32;3]) }
pub enum ProjectionDto { Perspective, Orthographic }
pub struct CameraDto {
    pub target: [f64;3], pub yaw: f64, pub pitch: f64, pub distance: f64,
    pub vertical_fov: f64, pub ortho_height: f64, pub projection: ProjectionDto,
}
pub struct LimitsDto { pub point_budget: u64, pub cpu_bytes: u64, pub gpu_bytes: u64 }
pub struct EndpointDto {
    pub cloud: u64, pub source_identity: SourceIdentity,
    pub node_name: String, pub record_index: u32, pub local_position: [f64;3],
}
pub struct MeasurementDto { pub first: EndpointDto, pub second: EndpointDto }
pub fn validate(file: &SceneFileV1) -> Result<(), String>;
pub fn save_atomic(path: &std::path::Path, file: &SceneFileV1) -> Result<(), String>;
pub fn load(path: &std::path::Path) -> Result<SceneFileV1, String>;
```

Use a JSON representation with tagged enum variants (`#[serde(tag="mode",
content="value")]`) and exact version 1. No runtime keys/generations, GPU data,
UndoStack or source point records enter JSON. Do not require serde on core Aabb.

- [ ] Write `empty_scene_file() -> SceneFileV1` test helper: empty cloud/measurement
  vectors, version1, camera target [0;3], yaw/pitch0, distance1, FOV pi/3,
  ortho_height1, Perspective, and overview default limits. Use it for tests:

```rust
#[test]
fn rejected_save_preserves_previous_file() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("scene.cirrus-scene");
    std::fs::write(&path,b"original").unwrap();
    let mut bad = empty_scene_file();
    bad.version = 99;
    assert!(save_atomic(&path,&bad).is_err());
    assert_eq!(std::fs::read(&path).unwrap(),b"original");
}
```

- [ ] Run `cargo test -p cirrus-app --lib scene_file`; expect failure.
- [ ] Validate before serialization: known version, unique cloud IDs, finite
  vectors/colors/camera, positive limits/distances, 0<FOV<pi, point size1..20,
  ordered bounds, valid unit quaternions, nonempty cloud paths, legal node names
  (`r` followed by digits0..7), and endpoint cloud references. Reject malformed
  input with field context. Serialize in-memory snapshot without filesystem I/O;
  resolve paths and perform writes on file workers.
- [ ] Save with existing tempfile, not new custom Win32 bindings:

```rust
// Body of save_atomic after validate(file)? and parent path resolution:
let bytes = serde_json::to_vec_pretty(file).map_err(|e| e.to_string())?;
let mut temp = tempfile::NamedTempFile::new_in(parent).map_err(|e| e.to_string())?;
std::io::Write::write_all(&mut temp,&bytes).map_err(|e| e.to_string())?;
temp.as_file().sync_all().map_err(|e| e.to_string())?;
temp.persist(path).map_err(|e| e.error.to_string())?;
```

  `parent` is the destination's existing directory; bare filename uses current
  directory. Same-directory staging avoids cross-volume replacement.
  [NamedTempFile::persist documentation](https://docs.rs/tempfile/latest/tempfile/struct.NamedTempFile.html)
  specifies replacement of existing destination and returns the temporary file
  on failure. This is atomic replacement, not a power-loss durability promise
  for the parent directory. Test successful existing-file replacement and a
  real Windows sharing-denied replacement failure; original bytes must survive.
- [ ] Paths are relative to the scene directory where roots match, absolute on
  different drives. Implement lexical relative-path components after worker-side
  canonicalization; no guessed pathdiff dependency. Store identity file paths
  consistently with the scene path. On load/relink, compare file role/size/mtime
  after resolving paths so relocating an unchanged folder is not automatically
  a different dataset. Changed content with identical size/mtime remains the
  documented fingerprint limitation. A mismatching candidate must invalidate
  old measurement references rather than silently rebinding them.
- [ ] On scene open, parse/validate on worker, then queue Existing opens for its
  clouds. Before replacing the scene, apply the same dirty-scene decision flow
  as close, cancel old jobs and finish detaching its readers. Recreate the engine
  with validated saved limits before attaching the new scene's clouds, so loaded
  limits match actual budgets. Recreate CloudKeys with fresh generations while preserving DTO ids;
  apply saved camera once without auto-fit overwriting it on each completed open.
  Keep unresolved CloudDto records in `CirrusApp.unresolved_clouds: Vec<CloudDto>`
  so missing sources remain visible and survive later saves. Implement
  `snapshot(scene: &Scene, unresolved: &[CloudDto]) -> SceneFileV1` and retain
  invalid/missing measurements as unavailable entries until explicitly removed
  or successfully relinked to matching source identity. Relink passes through
  the same path-ownership and generation gate as normal opening.
- [ ] Save captures current revision; clear dirty state only if that revision
  still equals Scene.revision when the save completes. New edits during a save
  remain dirty. Save error retains dirty state and existing file. Native close
  shows Save/Discard/Cancel before starting Plan 02 shutdown; Cancel cancels
  close without touching jobs. Discard proceeds to shutdown. Save proceeds only
  after successful completion with no later unsaved revision.
- [ ] Add nonempty scene round-trip test comparing camera, limits, paths,
  visibility/colors, pivots/transforms, clips and measurements. Also test missing
  cloud preservation, relink match/mismatch, changed generation invalidation,
  duplicate IDs, wrong version, NaN/infinite in-memory save rejection, malformed
  JSON and dirty-close decision transitions. All file operations run in workers.
- [ ] Run focused/full gates, Windows replacement tests and manual scene reopen.
  Commit: `git commit -m "feat: save and restore viewer scenes"`.
