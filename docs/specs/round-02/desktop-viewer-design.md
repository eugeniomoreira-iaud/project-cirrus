# Round 02: Desktop point-cloud viewer

**Status:** Approved by the user. Point deletion and edited-cloud export belong
to Round 03. Implementation plans are in `docs/plans/round-02/`;
implemented by plans 01 to 04 (status updated 2026-12-13; real-GPU
acceptance evidence still pending, see `docs/round-02-acceptance.md`).

## 1. Outcome

Deliver a Windows desktop application in which the user can open their survey,
see it in 3D, navigate smoothly, inspect points, measure distances, clip the view,
and move or rotate whole clouds. Large datasets stay on disk; the application
loads the detail needed for the current view.

Round 01 supplies conversion, the octree format, lazy hierarchy access, and
per-node point decoding. Its conversion and reader benchmarks do not establish
GPU rendering performance; Round 02 must measure that separately.

## 2. Scope and user workflow

1. Launch `cirrus-app` into a window with Open, a cloud list on the left, a
   central 3D viewport, selected-cloud properties on the right, and a status bar.
2. Open an existing `.octree` directory or its `metadata.json`. Also accept
   LAS, LAZ, E57, and PLY through a file picker or drag and drop. Each selected
   input opens as a separate cloud; merging inputs is not implicit.
3. Source files require conversion before display. Show destination, conversion
   progress, and cancellation. Reuse matching caches through the core library;
   run validation and conversion in background jobs. Offer an output location
   when the source directory is not writable. Never replace a mapped octree:
   release its reader and pending loads before rebuilding that cache.
4. Fit the first cloud to the view. Orbit, pan, and zoom with the mouse. Provide
   Fit All, Fit Selected, Top, Front, Side, and perspective/orthographic modes.
   Camera controls act only when the viewport owns the input.
5. Toggle individual clouds, select a cloud, change point size, and choose RGB,
   intensity, elevation, or a uniform color. Disable modes absent from the
   selected cloud. Explain the fallback when RGB is unavailable.
6. Translate and rotate the selected whole cloud using numeric controls with a
   visible pivot. Default pivot is its bounding-box center. Provide Reset and
   Undo/Redo for transform and clipping changes. Transforms change the scene,
   not the source file. Automatic registration and coordinate-system conversion
   are outside this round; clouds must use compatible units and coordinates.
7. Clip the selected cloud with one editable box in cloud-local coordinates.
   Keep inside or outside, disable, or reset it. Clipping controls visibility;
   it does not delete points. The box follows the cloud's transform.
8. Click a displayed point to inspect its world coordinates and available
   attributes. Pick two displayed points to measure their 3D distance. Picks
   respect depth, visibility, and clipping. Explain that picking uses currently
   loaded detail; it is not a full-resolution nearest-neighbor search.
9. Save and reopen a scene containing cloud references, transforms, visibility,
   display settings, camera, clip boxes, and measurements. Missing clouds can
   be relinked. Show unsaved changes when closing. Scene files do not embed
   point data or rewrite octrees.

Default mouse controls: left drag orbits, middle drag pans, wheel zooms.
Explicit inspect/measure tools use left click; dragging remains navigation.
Escape cancels the active measurement. Numeric controls always show units;
until confirmed by the user, distances use source units rather than silently
assuming every imported coordinate system is metric.

## 3. Architecture choice

Use the existing workspace structure:

| Component | Responsibility |
|---|---|
| `cirrus-core` | Existing sources, conversion, octree access, decoded attributes |
| `cirrus-render` | Camera math, visibility/detail selection, bounded node loading, GPU resources, drawing and picking |
| `cirrus-app` | Native window, egui controls, scene state, file handling, jobs, transforms and measurement tools |

Use eframe with its wgpu backend for the native shell. Render the viewport
through egui-wgpu integration, sharing the device and queue. The official
[eframe documentation](https://docs.rs/eframe/latest/eframe/) describes native
application hosting; [egui-wgpu callbacks](https://docs.rs/egui-wgpu/latest/egui_wgpu/struct.Callback.html)
support custom GPU rendering within egui.

Alternative considered: embed the already-tested Potree viewer for an earlier
visual prototype. That would introduce a browser and a second application stack
for the native tools. A custom window/event-loop framework would give more
control but add shell work. The proposed eframe approach follows the Round 01
architecture and keeps the first release to two new crates.

Select and pin mutually compatible dependency versions in the implementation
plan. Verify their actual Rust requirements before changing the workspace
toolchain requirement. No separate plugin system, service, or Python API is
needed for this round.

## 4. Rendering and loading contract

- Draw depth-tested point splats using camera-facing quads with a circular mask,
  supporting adjustable screen-space point size. Start with a direct color pass;
  advanced lighting and eye-dome lighting are deferred.
- Select visible detail using frustum tests and projected sample spacing, with
  one global visible-point budget across clouds. Start at 2 million displayed
  points. Prioritize screen contribution so one cloud cannot consume all detail
  merely because it was opened first.
- Cirrus stores different points at parent and child levels. Refinement is
  additive: drawing children does not replace their ancestors' point records.
  Draw each selected record once and keep a coarse representation available
  while finer detail loads. A node larger than the draw budget must permit a
  bounded draw count rather than making the entire cloud disappear.
- Perform `Octree::open`, hierarchy expansion, cache validation, node reads,
  and decoding off the UI/render thread. In particular, `children()` can perform
  disk I/O; its lazy behavior does not make it safe to call during a frame.
- Use bounded requests, decoded-data queues, and GPU uploads. Reserve bytes
  before decoding; account for all decoded attributes, in-flight results, and
  upload staging. Evict unused data. Closing a cloud or changing a request
  generation must prevent stale completions from reintroducing it.
- Initial budgets: 512 MiB decoded CPU data and 512 MiB cloud GPU buffers,
  shared across clouds. These are cache budgets, not total-process guarantees.
  Charge GPU allocations awaiting safe retirement. Respect adapter limits,
  report an oversized node clearly, and keep the rest of the scene responsive.
  Conversion has its own explicit budget and runs one job at a time initially.
- Limit uploads and hierarchy selection work per frame. Smooth navigation must
  not depend on finishing an entire tree traversal or conversion.
- Keep scene positions, offsets, camera origin, and transforms in f64. Subtract
  a common camera-relative origin before sending values to the GPU as f32.
  `NodeData.positions` are already local f32 values; this design avoids adding
  global-coordinate rounding but cannot recover precision previously lost.
- Key resident resources by cloud identity and node identity. Retain stable
  node-name/record-index references for inspected points, not transient draw IDs.
  Capture measurement endpoints in cloud-local coordinates and transform them
  with their clouds. Invalidate references when source identity changes.
- Use asynchronous picking readback of the visible point identifier and depth.
  Fetch inspection attributes from the corresponding record through the worker
  path if they have been evicted. Picking must not stall every navigation frame.
- Render and streaming errors appear in the application with cloud context.
  The current `children()` API logs hierarchy errors and returns no children;
  add a small fallible access method if needed to distinguish corruption from a
  leaf, preserving the existing API for callers.

## 5. Scene storage and boundaries

Use a versioned JSON `.cirrus-scene` file. Store paths relative to the scene
where possible, source identity, transforms with explicit pivots, camera and
display state, local clip-box bounds, and measurement references/endpoints.
Validate finite numeric values on load. Write through a temporary file and
replace the destination only after successful serialization. Never bundle the
octree into the scene file. Undo history need not persist across application
launches.

Round 02 includes whole-cloud manipulation and visual clipping. Point deletion
and edited-cloud export, including cropped-cloud export, are deferred to Round 03
by user decision. Round 03 must specify selection and full-resolution output
semantics before implementation. Registration, mesh generation, normals
calculation, processing filters, and Python scripting remain outside this scope.

## 6. Delivery slices

1. **First usable window:** load one existing octree, render bounded detail,
   orbit/pan/zoom, fit, and change color/point size. Test immediately on the real
   `.pointclouds` survey.
2. **Daily opening workflow:** source conversion jobs, multiple clouds,
   cancellation, errors, and stable CPU/GPU resource limits.
3. **Inspection and manipulation:** picking, two-point measurements, transforms,
   clipping, Undo/Redo, and scene save/reopen.
4. **Acceptance:** large-dataset performance, precision and interaction checks,
   Windows release executable and short usage instructions.

Each slice must leave a runnable application. Detailed task files belong in
`docs/plans/round-02/` after design review.

## 7. Acceptance criteria

- Build and launch a release executable on the user's Windows laptop without
  requiring a terminal for ordinary file opening.
- Open the real 289M-point survey and synthetic 2B octree without preloading all
  points. Show first coarse points within 2 seconds of selecting an existing
  local octree with warm filesystem cache. Record cold-cache latency separately;
  exclude conversion time and do not equate reader-open time with first draw.
- At a 1920 x 1080 viewport and a 2M visible-point budget, target p95 frame time
  at or below 33.3 ms over a recorded 60-second orbit after initial loading.
  Record GPU/driver, power mode, RAM, cache budgets, visible points, and stalls.
  These are new targets to verify, not claims based on Round 01 benchmarks.
- Accounted CPU/GPU cache usage stays within the configured limits. During a
  10-minute navigation/close/reopen exercise, completed jobs and closed-cloud
  resources are released and memory does not grow with each cycle. Record
  process RSS separately from cache allocations and file mappings.
- Fixture checks cover additive parent/child detail, point-budget enforcement,
  stale loads after close, cache eviction, and oversized-node handling.
- A known scene verifies RGB/intensity modes, depth-correct picking, clipping,
  transformed measurements, and scene save/load equivalence.
- Test a known 1-unit segment near the origin and at a large survey offset;
  measurement error stays within 0.01 source units for that fixture. Document
  quantization/local-f32 limits rather than promising universal survey accuracy.
- Conversion cancellation, corrupt nodes, unsupported input, and missing scene
  files produce actionable messages while other open clouds remain usable.
- Existing core tests continue to pass. New camera/scene/selection math has
  focused tests; GPU rendering and interaction receive recorded visual checks.

## 8. Scope decision

Confirmed by the user: Round 02 covers viewing, navigation, whole-cloud
transforms, visual clipping, inspection, measurements, and scene persistence.
Point deletion and edited-cloud export belong to Round 03. Saving a scene in
Round 02 saves references and view state; it does not export modified point data.
