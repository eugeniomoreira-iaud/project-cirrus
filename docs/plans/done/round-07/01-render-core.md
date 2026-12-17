# Plan 01 — Render core

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** The live `ViewerEngine` renders a still PNG from the current view by
waiting until the requested detail is resident, then averaging jittered
samples in solid flat or see-through mode with EDL, edge lines, depth of
field, fog and image controls; a minimal Render still dialog and a
`--render` launch hook drive it.

**Architecture:** `cirrus-render` gains a `quality` module. The engine reports
`selection_status()` (Loading, Complete, BudgetLimited) and takes a detail
factor that scales only the viewport handed to the selection worker. Samples
never call `set_view`: the quality renderer writes its own per-cloud uniforms
(jittered, lens-shifted matrix and fixed point size) into its own uniform
buffer and draws the resident nodes through the existing vertex buffers, so
jitter never republishes the selection. Each sample folds into a running mean
held in two ping-pong `Rgba32Float` targets; a finish pass encodes sRGB and
reads back. `StillJob` is a per-frame state machine in `cirrus-render`, shared
by the app dialog, the launch hook and the GPU tests.

**Tech Stack:** Rust, wgpu 27.0.1, WGSL, glam 0.30.7, bytemuck, egui/eframe
0.33.3, clap 4.5, image 0.25 (png).

**Spec:** [render-and-camera-path.md](../../../specs/done/round-07/render-and-camera-path.md)
(sections 2, 4.1–4.3, 4.5, 5.1, 5.2, 8 and 10 item 1). The spike's shaders
([hq-spike.rs](../../../specs/done/round-07/spike/hq-spike.rs): `SHADER` ~132,
`SHADE` ~202, `RESOLVE` ~292, `TONE` ~303, `halton` ~317) are the starting
point for every WGSL pass here.

## Global Constraints

- The live view is unchanged when no job runs: no new per-frame work, no new
  allocation in `prepare_frame`, `points.wgsl` entry points untouched.
  Quality targets exist only between a job's first sample and its end
  (`release_quality`).
- During a job: draw cap off (`set_draw_cap(u64::MAX)`), adaptive point size
  off, detail `k` in 1..=4, point budget from the job.
- A still never captures before `selection_status()` is Complete or
  BudgetLimited, or the load timeout (default 120 s) has passed; the report
  records which.
- Look ranges (refuse outside, like `set_edl`): point size 0.25..=8 output px;
  opacity 0.005..=1; density 0.1..=4; EDL strength 0..=5, radius 1..=3; edge
  strength 0..=1, thickness 0.5..=4 px, sensitivity 0..=1; aperture ≥ 0 m;
  fog 0..=1; exposure −4..=4 EV; contrast and saturation 0..=2.
- Render settings: samples 1..=1024 (dialog default 64), detail 1..=4
  (dialog default 2), size presets 1920 × 1080 and 3840 × 2160 or custom;
  a side above `device.limits().max_texture_dimension_2d` is refused.
- The background colour is never tone-mapped or exposed.
- Accumulation must not band at 1024 samples.
- Copy, exactly: menu and palette `Render still…`; size refusal
  `Largest size on this GPU is {max} × {max}`; progress `Loading detail…` and
  `Sample {s} of {n}`; report suffixes `, detail limited by GPU memory` and
  `, timed out waiting for detail`.
- No new crate dependency anywhere. `cirrus-render` stays without `image`
  and `serde`.
- Windows and macOS: no platform-specific code.
- Another agent is changing `cirrus-app` clip and undo code (round 06 plan
  07). Tasks 6 and 7 touch `app.rs` only at the sites named; rebase on `main`
  before each and do not touch `clip_tool.rs`, `undo.rs` or the clip draft code.
- Each task commit updates `docs/plans/done/round-07/PROGRESS.md` (status, short SHA).
- Gate: `cargo fmt --all --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace`.
  Tasks 1, 3, 4 and 5 also run `cargo test -p cirrus-render -- --ignored`.

## Review Focus

- A view whose selection loses a node to eviction while the job waits: status
  must drop back to Loading, not stay Complete. Test in Task 1.
- An empty scene or every cloud hidden: the job finishes with a
  background-only image, no hang. Test in Task 5.
- Odd output sizes whose `width * 4` is not a multiple of 256: readback
  unpads rows; the PNG is not skewed. Test in Task 3 (1001 × 7 target).
- A device without `FLOAT32_FILTERABLE`: accumulation targets are read with
  `textureLoad` only, never sampled. Covered by construction in Task 3
  (no sampler bound to them); reviewers check the bind group layout.
- Cancel mid-job: quality targets are released and the live view's draw cap,
  adaptive size, budget and detail return. Test in Task 5 (engine side) and
  Task 6 (app re-sync).

---

### Task 1: Selection status and detail factor

**Files:**
- Modify: `crates/cirrus-render/src/engine.rs` (fields next to `draw_cap`,
  `publish_view` ~777, new methods next to `set_point_budget` ~224, unit tests
  using `engine_with_output` ~994)
- Modify: `crates/cirrus-render/src/gpu.rs` (`resident_count`, next to
  `resident_keys` ~1535)
- Modify: `crates/cirrus-render/src/lib.rs` (re-export `SelectionStatus`)
- Test: `crates/cirrus-render/tests/quality_gpu.rs` (new; uses `tests/common`)

**Interfaces:**
- Produces:
  ```rust
  // cirrus_render::engine, re-exported from lib.rs
  #[derive(Clone, Copy, Debug, PartialEq, Eq)]
  pub enum SelectionStatus { Loading, Complete, BudgetLimited }
  impl ViewerEngine {
      /// Complete: the published selection's revision equals the current
      /// view revision and every wanted node is resident with at least its
      /// wanted count. BudgetLimited: revision current, not complete, the
      /// wanted nodes' bytes (count × POINT_BYTES) exceed `limits.gpu_bytes`,
      /// and `stats().pending_loads == 0`. Otherwise Loading.
      pub fn selection_status(&self) -> SelectionStatus;
      /// 1..=4, clamped. Selection sees `viewport * k` (both sides, so the
      /// frustum aspect holds); GPU targets stay at `viewport`. Republishes
      /// the view when it changes.
      pub fn set_detail(&mut self, k: u32);
  }
  // gpu.rs
  impl GpuState { pub(crate) fn resident_count(&self, key: NodeKey) -> Option<u32>; }
  ```
- `wanted_counts` (~501) is the wanted set; the revision check reads
  `workers.selection`'s `revision` against `view_revision`. Without a GPU
  (`ViewerEngine::streaming`), residency is `resident_nodes` alone.

- [ ] **Step 1: Write the failing tests**
  - `selection_status_waits_for_the_current_revision` (engine.rs): an engine
    from `engine_with_output` whose selection holds `wanted = [draw(1, 0, 10)]`,
    node resident, `selection.revision` one behind `view_revision` → `Loading`;
    equal → `Complete`.
  - `selection_status_drops_back_when_a_wanted_node_leaves` (engine.rs): from
    `Complete`, `set_resident_nodes(vec![])` → `Loading`.
  - `detail_scales_the_selection_viewport` (engine.rs): `set_view(camera,
    [800, 600], clouds)`, `set_detail(3)` → `workers.latest_view` holds
    `viewport == [2400, 1800]`; `set_detail(9)` → `[3200, 2400]`; `set_detail(1)`
    → `[800, 600]`.
  - `real_adapter_selection_completes_on_a_small_octree` (quality_gpu.rs,
    `#[ignore = "requires a real graphics adapter"]`): `test_octree(1000,
    &[1000, 1000])`, `Camera::fit`, loop prepare/submit/`after_submit`/poll at
    most 600 frames → reaches `Complete`; `stats().visible_points == 3000`.
  - `real_adapter_reports_budget_limited_instead_of_hanging` (quality_gpu.rs,
    ignored): same octree, `RenderLimits { gpu_bytes: 1000 * 36 + 64 * 1024,
    ..Default::default() }` (36 = `POINT_BYTES`) → `BudgetLimited` within 600
    frames, never `Complete`.
- [ ] **Step 2: Run** `cargo test -p cirrus-render selection_status detail_scales` — expected FAIL (no `selection_status`).
- [ ] **Step 3: Implement** per Interfaces. `same_camera` and the `set_view`
  dedupe are untouched; `set_detail` stores `detail: u32` (default 1) and
  calls `publish_view` when it changes.
- [ ] **Step 4: Run** the gate, then `cargo test -p cirrus-render -- --ignored` — expected PASS.
- [ ] **Step 5: Commit** `feat: report selection completeness and take a detail factor`.

### Task 2: Look, sample offsets and the sample camera

**Files:**
- Create: `crates/cirrus-render/src/quality/mod.rs` (module root, re-exports),
  `crates/cirrus-render/src/quality/look.rs`,
  `crates/cirrus-render/src/quality/sample.rs`
- Modify: `crates/cirrus-render/src/lib.rs` (`pub mod quality;`)

**Interfaces:**
- Produces:
  ```rust
  // cirrus_render::quality
  #[derive(Clone, Copy, Debug, PartialEq, Eq)] pub enum LookMode { Solid, SeeThrough }
  #[derive(Clone, Copy, Debug, PartialEq, Eq)] pub enum ToneMap { Filmic, None }
  #[derive(Clone, Debug, PartialEq)]
  pub struct Look {
      pub point_size: f32, pub mode: LookMode,
      pub opacity: f32, pub density: f32,
      pub edl_strength: f32, pub edl_radius: f32,
      pub edge_strength: f32, pub edge_thickness: f32,
      pub edge_colour: [f32; 3], pub edge_sensitivity: f32,
      /// Lens diameter in metres; 0 is off. Ignored in orthographic views.
      pub aperture: f32,
      /// None: the camera's target distance.
      pub focus_distance: Option<f32>,
      pub fog: f32, pub fog_colour: [f32; 3],
      pub exposure: f32, pub contrast: f32, pub saturation: f32,
      pub tone_map: ToneMap,
      /// Linear RGB, like `set_background`.
      pub background: [f32; 3],
  }
  impl Default for Look {} // Classic: size 1, Solid, opacity 0.05, density 1,
                           // EDL 1.0 / 1.4, edges 0 (black, 0.5, 1 px), aperture 0,
                           // focus None, fog 0 (black), exposure 0, contrast 1,
                           // saturation 1, ToneMap::None, background black
  impl Look { pub fn validate(&self) -> Result<(), String>; } // ranges in Global Constraints
  pub fn halton(index: u32, base: u32) -> f64;               // index ≥ 1, result in [0, 1)
  #[derive(Clone, Copy, Debug, PartialEq)]
  pub struct SampleOffsets { pub pixel: [f64; 2], pub lens: [f64; 2] }
  /// pixel: (halton(i+1, 2), halton(i+1, 3)) − 0.5; lens: concentric disk
  /// map of (halton(i+1, 5), halton(i+1, 7)), inside the unit disk.
  pub fn sample_offsets(index: u32) -> SampleOffsets;
  /// Camera-relative, like `Camera::view_projection`.
  pub fn sample_view_projection(camera: &Camera, viewport: [u32; 2],
      offsets: &SampleOffsets, aperture: f64, focus: f64) -> DMat4;
  ```
- The sample matrix is `J · P · S · V`: `V` and `P` as in
  `Camera::view_projection`; `S` (perspective only, aperture > 0) moves the
  eye by `t = lens · aperture / 2` in view x/y and shears so the focus plane
  stays put: `x' = x − t.x − (t.x / focus) · z`, same for y (view looks down −z);
  `J` adds `2 · pixel.x / w` and `−2 · pixel.y / h` times clip w to clip x
  and y.

- [ ] **Step 1: Write the failing tests** (unit tests in `sample.rs` and `look.rs`)
  - `halton_matches_known_values`: `halton(1, 2) == 0.5`, `halton(2, 2) == 0.25`,
    `halton(3, 2) == 0.75`, `halton(1, 3) == 1.0 / 3.0`.
  - `sample_offsets_stay_inside_pixel_and_disk`: for `i in 0..1024`, both
    pixel components in `[-0.5, 0.5)`, `lens` length ≤ 1.
  - `zero_offsets_reproduce_the_camera`: offsets all zero, aperture 0 →
    every element within 1e-12 of `camera.view_projection(viewport)`.
  - `pixel_offset_moves_ndc_by_one_pixel`: pixel `[0.5, 0.0]`, viewport
    `[800, 600]` → a projected point's NDC x shifts by `1.0 / 800.0` (±1e-9),
    NDC y unchanged.
  - `lens_offset_keeps_the_focus_plane`: perspective, focus 10, aperture 0.5,
    lens `[1, 0]` and `[-1, 0]` → a point on the view axis at distance 10
    projects to the same NDC (±1e-9) for both; a point at distance 20 does
    not (differs by > 1e-4). Orthographic with aperture 0.5 equals aperture 0.
  - `look_validate_rejects_out_of_range`: default is `Ok`; `point_size 0.2`,
    `opacity 0.0`, `edge_thickness 5.0`, `exposure 4.5`, `aperture -1.0` each
    `Err`.
- [ ] **Step 2: Run** `cargo test -p cirrus-render quality::` — expected FAIL (module missing).
- [ ] **Step 3: Implement** per Interfaces.
- [ ] **Step 4: Run** the gate — expected PASS.
- [ ] **Step 5: Commit** `feat: add looks, sample offsets and the jittered lens camera`.

### Task 3: Quality renderer — solid flat, EDL, fog, image controls, readback

**Files:**
- Create: `crates/cirrus-render/src/quality/renderer.rs` (`QualityState`:
  targets, pipelines, own uniform buffer and bind group),
  `crates/cirrus-render/src/quality.wgsl` (G-buffer fragment, shade, finish)
- Modify: `crates/cirrus-render/src/gpu.rs` (make `Uniforms` and
  `Uniforms::new` `pub(crate)`; extract the per-node draw loop of
  `draw_targets` ~1407 into `encode_points`; expose the uniform bind group
  layout, palette buffer and uniform stride `pub(crate)`)
- Modify: `crates/cirrus-render/src/engine.rs` (field `quality: Option<QualityState>`, methods below)
- Test: `crates/cirrus-render/tests/quality_gpu.rs`

**Interfaces:**
- Consumes: Task 1 `selection_status`; Task 2 `Look`, `sample_offsets`, `sample_view_projection`.
- Produces:
  ```rust
  // cirrus_render::quality
  #[derive(Clone, Debug, PartialEq)]
  pub struct RenderedImage { pub size: [u32; 2], /// sRGB, straight alpha, unpadded rows
                             pub rgba: Vec<u8> }
  impl ViewerEngine {
      /// Draws sample `index` of the current view (the last `set_view`) over
      /// `selected_nodes()` (no draw cap) and folds it into the running mean
      /// of `accumulated` earlier samples; `accumulated == 0` starts over.
      /// Creates the quality targets at the view's size on first use.
      pub fn render_sample(&mut self, device: &wgpu::Device, queue: &wgpu::Queue,
          encoder: &mut wgpu::CommandEncoder, look: &Look, index: u32,
          accumulated: u32) -> Result<(), String>;
      /// Encodes sRGB (alpha = coverage when `transparent`, else 1), copies
      /// out, waits for the map and returns the image.
      pub fn finish_image(&mut self, device: &wgpu::Device, queue: &wgpu::Queue,
          transparent: bool) -> Result<RenderedImage, String>;
      /// Drops the quality targets and buffers.
      pub fn release_quality(&mut self);
  }
  // gpu.rs
  impl GpuState { pub(crate) fn encode_points(&self, pass: &mut wgpu::RenderPass<'_>,
      bind_group: &wgpu::BindGroup, stride: u32, commands: &[(NodeKey, u32, usize)]); }
  ```
- Passes per solid sample: (1) G-buffer: points drawn with `points.wgsl`'s
  `vertex_main` (shader source is `points.wgsl` followed by `quality.wgsl`,
  one module) into colour `Rgba8Unorm`, normal `Rgba8Snorm` (camera-facing
  `(0, 0, 1)` until plan 03), linear depth `R32Float`, `Depth32Float` test;
  (2) shade, full screen: flat colour (lighting term kept as `mix(colour,
  lit, 0)` so plan 03 fills `lit`), EDL from the linear depth (spike `SHADE`,
  same strength/radius meaning as `edl.wgsl`), fog `mix(c, fog_colour,
  fog · t)` with `t` the depth's position in `Camera::depth_range()`, then
  exposure (`· 2^EV`), contrast about 0.18, saturation about luminance, tone
  map (Filmic = spike `aces`) — all on point pixels only; background pixels
  write `(background, 0)`, point pixels `(colour, 1)`; the result folds into
  `next = prev + (x − prev) / (accumulated + 1)` reading `prev` with
  `textureLoad` from the other `Rgba32Float` target, then the two swap.
- Finish: `Rgba8UnormSrgb` target; transparent → `rgb = acc.rgb / max(acc.a, 1e-6)`
  (background contributes 0 when transparent), `a = acc.a`; copy to a buffer
  with rows padded to 256 bytes, unpad on read.
- Per sample, the quality uniform buffer is rewritten with `queue.write_buffer`:
  for each frame cloud, `Uniforms::new(camera, viewport, view, metadata, 0.0)`
  then `view_projection = sample_view_projection(...)` and point size
  `look.point_size` (no 1 px clamp, no adaptive spacing).
- Allocate only the mode's targets; total for solid at 4K about 52 B/px.

- [ ] **Step 1: Write the failing tests** (quality_gpu.rs, all ignored; a
  helper `settle(&mut engine, ...)` loops frames until `Complete`)
  - `real_adapter_flat_solid_keeps_point_colour`: a dense `point_octree` grid
    filling the view, `ColorMode::Uniform([0.5, 0.25, 0.75])`, `Look { edl_strength:
    0.0, point_size: 4.0, ..Default }`, 1 sample → centre pixel equals the sRGB
    encoding of the colour (±1); `exposure: 1.0` → linear values double (±2/255
    after decoding).
  - `real_adapter_background_is_not_tone_mapped`: one point in a 64 × 64
    view, `tone_map: Filmic`, `exposure: 2.0`, background `[0.2, 0.4, 0.6]` →
    a corner pixel is the sRGB of the background (±1).
  - `real_adapter_accumulation_equals_mean_of_single_samples`: 4 samples
    accumulated (`index 0..4`, `accumulated 0..4`) vs four one-sample images
    (`accumulated 0`) — every channel of the accumulated image within 2 of the
    sRGB-domain-correct mean (decode, average, encode) of the four.
  - `real_adapter_transparent_alpha_is_coverage`: transparent → corner alpha 0,
    centre of a 4 px point alpha 255; not transparent → corner alpha 255.
  - `real_adapter_readback_unpads_odd_widths`: view `[1001, 7]` →
    `rgba.len() == 1001 * 7 * 4` and the last pixel of row 0 is background.
  - `real_adapter_live_frame_unchanged_after_release`: a live
    `prepare_frame` image before a job equals one after `render_sample` +
    `finish_image` + `release_quality` (byte equal).
- [ ] **Step 2: Run** `cargo test -p cirrus-render --test quality_gpu -- --ignored` — expected FAIL (no `render_sample`).
- [ ] **Step 3: Implement** per Interfaces.
- [ ] **Step 4: Run** the gate, then `cargo test -p cirrus-render -- --ignored` — expected PASS.
- [ ] **Step 5: Commit** `feat: render accumulated solid samples to an image`.

### Task 4: See-through mode, edge lines and depth of field

**Files:**
- Modify: `crates/cirrus-render/src/quality/renderer.rs`, `crates/cirrus-render/src/quality.wgsl`
- Test: `crates/cirrus-render/tests/quality_gpu.rs`

**Interfaces:**
- Consumes: Task 3's passes and `render_sample`.
- See-through sample: points with no depth test, additive blend into one
  `Rgba16Float` target holding `(Σα·colour, Σα)` with `α = look.opacity`;
  resolve (spike `RESOLVE`) `c = colour/Σα · (1 − e^(−density·Σα)) +
  background · e^(−density·Σα)`, image controls on the point term before
  compositing, coverage `1 − e^(−density·Σα)` as alpha, folded into the same
  running mean.
- Edges, solid mode only: in the shade pass, 8 neighbours at
  `edge_thickness` px on a hole-closed depth (3 × 3 min of valid depths);
  a line where a neighbour is farther by more than a `log2` depth step
  derived from `edge_sensitivity` (spike `SHADE`), or where 5 or more of the 8
  are background; `mix(c, edge_colour, edge_strength)` after tone map.
- Depth of field is already in the matrix (Task 2); `render_sample` passes
  `look.aperture` and `focus_distance.unwrap_or(camera.distance)`.

- [ ] **Step 1: Write the failing tests** (quality_gpu.rs, ignored)
  - `real_adapter_see_through_brightens_with_overlap`: white points, black
    background, opacity 0.1, density 1: two coincident grids (z 0 and z −0.1
    under a top view) give a centre luminance strictly between one grid's
    and 255; a pixel off the grids stays 0.
  - `real_adapter_edges_skip_small_holes_and_draw_silhouettes`: a square grid
    plane, spacing `s`, every 7th point removed, point size larger than the
    hole on screen, edges strength 1, colour red, EDL 0, white points → no
    pixel more than 4 px inside the plane's border is red; pixels just
    outside the border at mid-edge are red.
  - `real_adapter_depth_of_field_blurs_off_focus_only`: two small white quads,
    one at the focus distance, one at twice it; 32 samples, aperture 0.2 →
    the focused quad's edge pixel is within 10 of the aperture-0 image, the
    far quad's edge differs by more than 30.
- [ ] **Step 2: Run** `cargo test -p cirrus-render --test quality_gpu -- --ignored see_through edges depth_of_field` — expected FAIL.
- [ ] **Step 3: Implement** per Interfaces.
- [ ] **Step 4: Run** the gate, then `cargo test -p cirrus-render -- --ignored` — expected PASS.
- [ ] **Step 5: Commit** `feat: add see-through mode, edge lines and depth of field`.

### Task 5: Still job

**Files:**
- Create: `crates/cirrus-render/src/quality/job.rs`
- Test: unit tests in `job.rs`; `crates/cirrus-render/tests/quality_gpu.rs`

**Interfaces:**
- Consumes: Tasks 1–4.
- Produces:
  ```rust
  // cirrus_render::quality
  #[derive(Clone, Debug, PartialEq)]
  pub struct StillSettings { pub size: [u32; 2], pub samples: u32, pub detail: u32,
      pub point_budget: u64, pub load_timeout: Duration, pub transparent: bool }
  #[derive(Clone, Debug, Default, PartialEq)]
  pub struct JobReport { pub load_wait: Duration, pub timed_out: bool,
      pub budget_limited: bool, pub samples: u32, pub total: Duration }
  #[derive(Debug)]
  pub enum JobStep { Loading, Sampled(u32), Done(RenderedImage) }
  pub struct StillJob { /* camera, clouds, look, settings, phase, report, started */ }
  impl StillJob {
      /// Validates look, samples 1..=1024, detail 1..=4 and size via
      /// `check_output_size`.
      pub fn new(camera: Camera, clouds: Vec<CloudView>, look: Look,
          settings: StillSettings, max_dimension: u32) -> Result<Self, String>;
      /// First call: set_detail, set_point_budget, set_draw_cap(u64::MAX),
      /// set_adaptive_points(false), set_view(camera, size, clouds). Loading:
      /// one prepare_frame + submit + after_submit per call until Complete,
      /// BudgetLimited or the timeout. Sampling: one render_sample + submit
      /// per call. After the last: finish_image, release_quality,
      /// set_detail(1), Done. Any error also releases.
      pub fn step(&mut self, engine: &mut ViewerEngine, device: &wgpu::Device,
          queue: &wgpu::Queue, now: Instant) -> Result<JobStep, String>;
      pub fn cancel(self, engine: &mut ViewerEngine); // release_quality, set_detail(1)
      pub fn report(&self) -> &JobReport;
      pub fn samples(&self) -> u32;
  }
  pub fn check_output_size(size: [u32; 2], max_dimension: u32) -> Result<(), String>;
  // Err("Largest size on this GPU is {max} × {max}") when a side > max; Err on 0.
  ```
- The caller restores the live draw cap, adaptive size and budget after Done
  or cancel; the job does not remember them.

- [ ] **Step 1: Write the failing tests**
  - `check_output_size_names_the_limit` (job.rs): `([8193, 100], 8192)` →
    `Err("Largest size on this GPU is 8192 × 8192")`; `([8192, 8192], 8192)` →
    `Ok`; `([0, 10], 8192)` → `Err`.
  - `still_job_rejects_bad_settings` (job.rs): samples 0 and 1025, detail 5,
    and a look with `opacity 0.0` each make `new` return `Err`.
  - `real_adapter_still_job_waits_then_samples` (quality_gpu.rs, ignored):
    `test_octree(1000, &[1000, 1000])`, 8 samples, detail 2, `[320, 200]` →
    every `Sampled` step comes after `engine.selection_status() == Complete`;
    `Done` image size `[320, 200]`; report `samples == 8`, `!timed_out`,
    `!budget_limited`; afterwards `stats().viewport_bytes` equals its value
    before the job's first sample (quality released).
  - `real_adapter_still_job_finishes_budget_limited` (ignored): the Task 1
    tiny-budget engine → `Done` within 1000 steps, `report.budget_limited`.
  - `real_adapter_still_job_on_hidden_clouds_is_background` (ignored): every
    `CloudView.visible = false` → `Done` within 100 steps, all pixels equal
    the background.
  - `real_adapter_cancel_releases_quality` (ignored): cancel after 2 samples →
    `viewport_bytes` back to the pre-job value.
- [ ] **Step 2: Run** `cargo test -p cirrus-render check_output_size still_job` — expected FAIL.
- [ ] **Step 3: Implement** per Interfaces.
- [ ] **Step 4: Run** the gate, then `cargo test -p cirrus-render -- --ignored` — expected PASS.
- [ ] **Step 5: Commit** `feat: add the still render job`.

### Task 6: `--render` launch hook and the app job driver

**Files:**
- Modify: `crates/cirrus-app/src/diagnostics.rs` (`LaunchOptions` ~42),
  `crates/cirrus-app/src/main.rs` (window size check ~10 and ~30)
- Create: `crates/cirrus-app/src/app/render_job.rs` (`impl CirrusApp` methods
  below; module declared in `app.rs` next to `mod export_dialog;` ~37)
- Modify: `crates/cirrus-app/src/app.rs` (fields; `launch` ~560; `update`
  ~2495 calls `self.poll_render(ctx)` after `poll_engine_events`; the
  `viewport::show` call ~2769 passes `None` for the engine while a job runs;
  `status_text` ~2384 shows the job before the jobs map)
- Test: unit tests in `diagnostics.rs` and `render_job.rs`

**Interfaces:**
- Consumes: Task 5 `StillJob`, `StillSettings`, `JobStep`, `JobReport`.
- Produces:
  ```rust
  // LaunchOptions
  /// Scene file to open at startup.
  #[arg(long)] pub open_scene: Option<PathBuf>,
  /// Render a still of the opened scene or octrees to this PNG, then quit.
  #[arg(long)] pub render: Option<PathBuf>,
  // CirrusApp fields
  render_job: Option<RenderRun>,           // struct RenderRun { job: StillJob, path: PathBuf, exit: bool, started: Instant }
  render_hook: Option<(PathBuf, Instant)>, // --render target and launch time
  render_message: Option<String>,          // last job's report line for the status line
  // render_job.rs
  impl CirrusApp {
      pub(super) fn start_render(&mut self, path: PathBuf, look: Look, settings: StillSettings, exit: bool);
      pub(super) fn poll_render(&mut self, ctx: &egui::Context);
      pub(super) fn cancel_render(&mut self);
  }
  pub(super) fn report_line(path: &Path, report: &JobReport) -> String;
  // "Saved {file name} in {total:.1} s" + ", detail limited by GPU memory"
  // when budget_limited + ", timed out waiting for detail" when timed_out
  ```
- `--render` requires `--open-scene` or `--open` (clap `requires_ifs` or a
  check in `main.rs` that prints the error and exits 1). `--open-scene` runs
  `start_scene_load(ctx, path)` on the first `update`.
- The hook starts when no scene load, replace or open job is running and every
  visible `scene.cloud_views()` key is attached; settings 1920 × 1080, 16
  samples, detail 1, transparent false, timeout 120 s, budget
  `self.performance.tier().max_budget(self.performance.memory)`; look
  `Look { background, ..Look::default() }` with `background` = `theme::viewport_clear()` converted to `[f32; 3]`.
  Not ready 120 s after launch → exit 2, like the screenshot hook.
- `poll_render`: one `job.step` per frame with `render_state.device/queue`,
  `ctx.request_repaint()`; on `Done` write `image::save_buffer(path, &rgba,
  w, h, ExtendedColorType::Rgba8)`, set `render_message`, re-apply live
  settings (`sync_budget()`, and the draw cap, adaptive size and background
  lines at ~2763–2767), then `std::process::exit(0)` when `exit`. A step or
  write error goes to `transient_error`, or stderr and exit 1 for the hook.
- The window keeps its normal size for `--render` (the job renders off screen).

- [ ] **Step 1: Write the failing tests**
  - `render_hook_needs_a_scene_or_octree` (diagnostics.rs): parsing
    `["cirrus-app", "--render", "x.png"]` fails or the `main.rs` check rejects
    it (test the check function `render_options_error(&LaunchOptions) ->
    Option<String>`); `["cirrus-app", "--open-scene", "a.json", "--render",
    "x.png"]` and `["cirrus-app", "--open", "a.octree", "--render", "x.png"]` pass.
  - `report_line_names_limits` (render_job.rs): a report with `total 12.34 s`,
    `budget_limited` → `"Saved r.png in 12.3 s, detail limited by GPU memory"`;
    with `timed_out` as well → also ends `, timed out waiting for detail`;
    neither → `"Saved r.png in 12.3 s"`.
- [ ] **Step 2: Run** `cargo test -p cirrus-app render_hook report_line` — expected FAIL.
- [ ] **Step 3: Implement** per Interfaces.
- [ ] **Step 4: Run** the gate — expected PASS. Real-app check:
  `cargo run -p cirrus-app --release -- --open <octree> --render .shots/r01.png`
  exits 0 and writes a 1920 × 1080 PNG; if a scene file is at hand, repeat
  with `--open-scene`. Record the time in PROGRESS.md.
- [ ] **Step 5: Commit** `feat: add the --render launch hook and the app render driver`.

### Task 7: Render still dialog and progress

**Files:**
- Create: `crates/cirrus-app/src/app/render_dialog.rs` (pattern of
  `export_dialog.rs`: `RenderDialog` with `open`, and `impl CirrusApp {
  fn render_dialog_ui(&mut self, ctx) }`)
- Modify: `crates/cirrus-app/src/commands.rs` (`Command::RenderStill` in
  `label`, `icon`, `member_id` `"render_still"`, the ordinal table, `MENUS`
  File after `ExportReport` with a separator; update the adjacency test ~826)
- Modify: `crates/cirrus-app/src/app.rs` (`mod render_dialog;`, field, command
  match ~1741, `modal_open` guard ~1921, `DialogKind::RenderStill` save picker
  for `*.png` ~835 and its result ~915, `self.render_dialog_ui(ctx)` next to
  `export_dialog_ui` ~2591)
- Test: unit tests in `commands.rs` and `render_dialog.rs`

**Interfaces:**
- Consumes: Task 6 `start_render`, `cancel_render`; Task 5 `check_output_size`.
- Produces:
  ```rust
  pub(super) struct RenderDialog { pub open: bool, pub size: [u32; 2],
      pub samples: u32, pub detail: u32, pub mode: LookMode, pub point_size: f32,
      pub transparent: bool }
  // Default: 1920 × 1080, 64, 2, Solid, 1.0, false
  impl RenderDialog { pub fn settings(&self, point_budget: u64) -> StillSettings;
                      pub fn look(&self, background: [f32; 3]) -> Look; }
  ```
- Settings dialog via `dialogs::modal` (title `Render still`, icon from
  `Command::RenderStill.icon()`): size combo `1920 × 1080`, `3840 × 2160`,
  `Custom` with two drag values; samples, detail, mode, point size, transparent
  background. Primary `Render…` is disabled with the `check_output_size` error
  as its hint, using `render_state.device.limits().max_texture_dimension_2d`.
  Render opens the PNG save picker; its result calls `start_render(path,
  dialog.look(bg), dialog.settings(budget), false)`.
- Progress modal while `render_job` is set: `Loading detail…` or
  `Sample {s} of {n}` with a progress bar, footer Cancel only → `cancel_render`.
  Esc does the same.
- `Render still…` is enabled when the engine exists and a cloud is visible;
  disabled hint `Show a cloud to render`.

- [ ] **Step 1: Write the failing tests**
  - `render_still_is_in_the_file_menu` (commands.rs):
    `Command::RenderStill.label() == "Render still…"`; it sits in `MENUS`'s
    File menu after `ExportReport`; palette entries (built from `MENUS`)
    include it.
  - `render_dialog_builds_settings_and_look` (render_dialog.rs): default dialog
    → `settings(5_000_000)` equals `StillSettings { size: [1920, 1080],
    samples: 64, detail: 2, point_budget: 5_000_000, load_timeout:
    120 s, transparent: false }`; `look([1.0; 3])` has `mode Solid`,
    `point_size 1.0`, `background [1.0; 3]`, the rest `Look::default()`.
- [ ] **Step 2: Run** `cargo test -p cirrus-app render_still render_dialog` — expected FAIL.
- [ ] **Step 3: Implement** per Interfaces; follow `docs/design/design-system.md`.
- [ ] **Step 4: Run** the gate — expected PASS. Real-app check: open an
  octree, File > Render still…, 3840 × 2160, See-through, point size 0.5 →
  the PNG is written and the status line shows the report.
- [ ] **Step 5: Commit** `feat: add the Render still dialog`.
