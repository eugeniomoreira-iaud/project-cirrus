# Plan 03 — Normals and light

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** The converter estimates a PCA normal per point (`--normals`, and
"Estimate normals" on by default in the app), the renderer uploads normals
and lights points with a sun, soft sun shadows, sky light and ambient
occlusion, and the Daylight, Illustration, Studio white, Cinematic and X-ray
presets become complete.

**Architecture:** A new converter pass, `Pass::Normals`, runs between
chunking and indexing. For each chunk it reads the chunk file plus a halo of
points from the 26 neighbouring chunk files, finds 16 nearest neighbours on a
hash grid (the k-nearest search of `edits/filter.rs`, generalised), takes the
smallest-eigenvalue vector of `register/linalg.rs`'s `sym_eigen`, and writes
the unoriented normal into the record's existing Potree `normal` slot (float
× 3) in place. Indexing then samples records as today, so every level carries
its points' own normals. In `cirrus-render`, `GpuPoint` gains a 4-byte
octahedral normal; the G-buffer pass writes it flipped towards the camera;
a shadow pass draws points from the sun into a depth map; the shade pass adds
sun, sky, shadows and occlusion as a `lighting` mix over the plan 01 flat
colour. `cirrus-app` adds the light parameters to `LookDto` with Auto sun,
shadow area and occlusion radius, completes the presets, and names clouds
without normals in the Look panel.

**Tech Stack:** Rust, rayon, wgpu 27.0.1, WGSL, egui/eframe 0.33.3,
serde/serde_json, clap, egui_kittest 0.33.

**Spec:** [render-and-camera-path.md](../../../specs/done/round-07/render-and-camera-path.md)
(sections 4.3, 4.4, 5.1 light rows, 5.2 shadow map size, 5.3, 6.1, 6.2, 10
item 3 and 11). Reference shaders and defaults: the spike,
[spike/hq-spike.rs](../../../specs/done/round-07/spike/hq-spike.rs) (shade pass
~200-300, defaults ~326-335, sun jitter ~505-530). Round 08 consumes the
stored normals: [analyse.md §3](../../../specs/done/round-08/analyse.md).

## Global Constraints

- Normals are stored **unoriented**, exactly as PCA gives them (round 08
  compares `|n · m|` and orients itself). Never flip or orient in the
  converter. "No normal" is stored as `[0, 0, 0]`.
- PCA over the 16 nearest points, the point itself included (R68), at full
  resolution, before sampling into levels.
- Neighbours across chunk faces come from a halo (R67). The normals pass
  reserves its memory from the converter's `MemoryGate` like indexing does;
  the conversion stays within `ConvertOptions.memory_budget`.
- Written as the Potree `normal` attribute (float × 3, the schema
  `RecordLayout::standard_attributes(.., normals: true, ..)` already writes).
  No `metadata.json` version change. Old octrees without normals open and
  render unchanged.
- Sources whose every input has normals keep them unless recompute is asked
  (R69).
- GPU: normal packed in 4 bytes (R72); the renderer flips each normal towards
  the camera (two-sided lighting). Clouds or points without normals use the
  camera-facing normal.
- `lighting == 0` renders the plan 01/02 image bit for bit: shadows and
  occlusion act only inside the lit term (R74). The live viewport's look is
  unchanged.
- Light ranges (`Look::validate`): lighting 0..=1; sun azimuth any finite
  degrees, elevation −90..=90; sun intensity 0..=5; sky intensity 0..=2;
  colours each channel 0..=1; shadow strength 0..=1; shadow softness 0..=10°;
  shadow area > 0 m; occlusion strength 0..=3; occlusion radius > 0 m.
- Auto rules (spec 6.2): sun azimuth = view azimuth + 140°, elevation 35°
  (R80); shadow area per R76; occlusion radius = `0.01 × target distance`
  clamped to `2..=50 ×` the finest visible point spacing; focus and opacity as
  plan 02.
- Shadow map size is a render setting: 2048, 4096 or 8192, default by tier
  (R77), capped by `max_texture_dimension_2d`.
- Copy, exactly: CLI `--normals` ("Estimate a normal per point by PCA over 16
  neighbours"), `--recompute-normals` ("Re-estimate normals even when the
  source has them; implies --normals"); Open dialog checkboxes `Estimate
  normals`, `Recompute normals`; Look panel section headers `Light`,
  `Shadows`, `Occlusion`; button `Place sun for this view`; Output row
  `Shadow map`; message `No normals in {cloud}: reconvert with normals for
  lighting.`
- No new crate dependency. `cirrus-render` stays without `serde` and `image`.
- Windows and macOS: no platform-specific code.
- Each task commit updates `docs/plans/done/round-07/PROGRESS.md` (status, short
  SHA of the previous task per R25). Commit trailer:
  `Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>`.
- Gate: `cargo fmt --all --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace`.
  Tasks 2–5 also run `cargo test --workspace -- --ignored`; known failures,
  pre-existing and left as is: `real_adapter_upload_at_a_full_gpu_budget_drains`,
  `real_engine_streams_uploads_draws_and_reaches_idle` (R24),
  `performance_popover` (R34) and the 2 Potree fixture tests. Any other
  failure blocks the task.

## Review Focus

- An old octree (no `normal` attribute) opened with a Daylight look: renders
  lit with camera-facing normals, no panic, and the Look panel names it. Test
  in Task 3 (`old_octree_uploads_without_normals`) and Task 6
  (`look_panel_names_clouds_without_normals`).
- A plane split across two chunks: normals of points next to the face equal
  the whole-cloud estimate. Test in Task 1 (`halo_matches_the_whole_cloud`)
  and Task 2 (`normals_are_continuous_across_chunks`).
- A small memory budget: the normals pass still converts and never reserves
  more than the budget (it waits or fails with `OutOfMemory` like indexing).
  Test in Task 2 (`normals_pass_respects_the_memory_budget`).
- A source that already has normals, converted with `--normals`: normals kept
  byte for byte; with `--recompute-normals`: replaced. Test in Task 2.
- An app cache made before this round, opened with Estimate normals on:
  reconverted once, then reused. Test in Task 2
  (`cache_without_normals_misses_when_normals_requested`).

---

### Task 1: PCA normals with a halo (sonnet)

**Files:**
- Create: `crates/cirrus-core/src/convert/normals.rs` (declare in
  `convert/mod.rs` as `pub(crate) mod normals;`)
- Modify: `crates/cirrus-core/src/edits/filter.rs` (`nearest` ~422:
  generalise; existing callers keep their behaviour)
- Modify: `crates/cirrus-core/src/register/linalg.rs` only if a helper must
  become `pub(crate)` (it already is)
- Test: unit tests in `normals.rs`

**Interfaces:**
- Produces:
  ```rust
  // filter.rs — the shell search, over any position accessor, returning
  // (distance, index) sorted ascending, ties to the lower index; `nearest`
  // becomes `k_nearest(..).map(|(d, _)| d)` for its callers.
  pub(crate) fn k_nearest(position: impl Fn(usize) -> Vec3, len: usize,
      grid: &Grid, cell: f64, i: usize, k: usize) -> Vec<(f64, usize)>;
  // normals.rs
  pub(crate) const NORMAL_K: usize = 16;          // point itself included
  /// Unoriented unit normal (smallest-eigenvalue vector of the covariance
  /// of `near`), or [0.0; 3] for fewer than 3 points or zero spread.
  pub(crate) fn pca_normal(near: &[Vec3]) -> [f32; 3];
  /// Normals of `owned` (in order), searching `owned` and `halo` together.
  /// Also returns the indices of owned points whose 16th neighbour is
  /// farther than their distance to a face of `cell` (halo too thin).
  pub(crate) fn estimate(owned: &[Vec3], halo: &[Vec3], cell: &Aabb)
      -> (Vec<[f32; 3]>, Vec<usize>);
  ```
- Grid cell: `edge / cbrt(points / 4)` of the searched set (about 4 points a
  cell); rayon over owned points with `with_min_len(64)` as in
  `register/align.rs::normals`.

- [ ] **Step 1: Write the failing tests**
  - `pca_normal_of_a_plane`: 100 points on `z = 0.3x + 0.1y` with 1 mm
    noise → `|n · unit(-0.3, -0.1, 1)| > 0.999`; 2 points → `[0.0; 3]`;
    100 identical points → `[0.0; 3]`.
  - `pca_normal_of_an_edge`: two perpendicular half-planes (x ≥ 0 on z = 0,
    z ≥ 0 on x = 0), grid 1 cm; a point 10 cm from the edge on each face gets
    `|n · face normal| > 0.99`; every normal is unit or zero.
  - `normals_are_not_oriented`: for the plane test, `estimate` output equals
    `pca_normal` of the same neighbourhood exactly (no sign change).
  - `halo_matches_the_whole_cloud`: a plane of 20 000 points over a box split
    at `x = 0` into two cells; `estimate(left, right_within(margin), left_cell)`
    equals `estimate(all, [], whole)` for every left point within 1e-6 when the
    returned short list is empty; with a too-thin margin the short list holds
    exactly the left points nearer the face than their 16th neighbour.
  - `k_nearest_matches_brute_force` (filter.rs): random 500 points, k 16 →
    same `(distance, index)` list as a sorted brute force; existing filter
    tests unchanged.
- [ ] **Step 2: Run** `cargo test -p cirrus-core normals:: k_nearest` — expected FAIL (no module).
- [ ] **Step 3: Implement** per Interfaces; covariance and `sym_eigen(.., 3)`
  as `register/align.rs::normals` does (eigenvector 0).
- [ ] **Step 4: Run** the gate — expected PASS.
- [ ] **Step 5: Commit** `feat: estimate PCA normals with a chunk halo`.

### Task 2: Normals pass in the converter, CLI and app option (opus — format)

**Files:**
- Modify: `crates/cirrus-core/src/convert/mod.rs` (`ConvertOptions` ~554, the
  pass sequence between chunking and `index_chunks`, memory estimate next to
  `estimate_chunk_memory` ~220)
- Modify: `crates/cirrus-core/src/convert/progress.rs` (`Pass::Normals`
  between `Chunking` and `Indexing`)
- Modify: `crates/cirrus-core/src/convert/chunker.rs` (~517: write
  `[0.0; 3]` instead of `Error::Attr` when estimating; ~367 normal min/max
  per R70)
- Modify: `crates/cirrus-core/src/convert/normals.rs` (pass driver)
- Modify: `crates/cirrus-core/src/convert/cache.rs` (`open_matching_cache`
  ~34, default options ~58)
- Modify: `crates/cirrus-core/src/bin/cirrus-convert.rs` (flags; pass label
  `normals` ~71)
- Modify: `crates/cirrus-app/src/open_jobs.rs` (`OpenManager` ~394/491,
  request ~156/546/760, `ConvertOptions` ~1198),
  `crates/cirrus-app/src/app/dialogs.rs` (Advanced section ~358)
- Modify: `ConvertOptions { .. }` literals in `benches/convert.rs` and tests
- Test: `crates/cirrus-core/tests/convert_roundtrip.rs`,
  `crates/cirrus-core/tests/cli.rs`, `cache.rs` unit tests,
  `dialogs.rs` harness tests

**Interfaces:**
- Consumes: Task 1 `estimate`, `NORMAL_K`.
- Produces:
  ```rust
  #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
  pub enum NormalsMode { #[default] Off, Estimate, Recompute }
  // ConvertOptions
  pub normals: NormalsMode,
  // progress.rs
  pub enum Pass { Bounds, Chunking, Normals, Indexing, Finalize }
  // normals.rs
  /// Rewrites each chunk file's normal slots in place; progress in points.
  pub(crate) fn normals_pass(chunks: &ChunkResult, layout: &RecordLayout,
      quantizer: &Quantizer, gate: &MemoryGate, cancel: &CancelToken,
      progress: &ProgressFn) -> Result<()>;
  // open_jobs.rs OpenManager
  pub estimate_normals: bool,   // default true
  pub recompute_normals: bool,  // default false
  ```
- Mode rule (R69): `estimate = match normals { Off => false, Estimate =>
  !attrs.normals, Recompute => true }`; when `estimate`, set
  `attrs.normals = true` before the layout is built, and run `normals_pass`.
- Halo (R67): for chunk cell `c` (edge `e`) start at margin `e / 64`; stream
  each of the 26 neighbour cell files (`cell_coords`, `cell_name`, the paths
  in `ChunkResult.cells`), keep points within the margin of `c`'s box; call
  `estimate`; while the short list is non-empty, double the margin, up to
  `e / 4` or a halo of `2 ×` the chunk's points, then accept. Write normals
  into the records at `layout.normal` (3 × f32 LE) and write the whole buffer
  back to the same file (R66). Memory reserved per chunk:
  `record_bytes + 3 × points × 64` from the gate before reading.
- CLI: `--normals` → `Estimate`, `--recompute-normals` → `Recompute`.
- Cache (R71): `open_matching_cache` also requires a `normal` attribute when
  `normals != Off`; `Recompute` never matches.
- App: request carries `NormalsMode` from the two checkboxes (`Recompute
  normals` disabled while `Estimate normals` is off); `open_or_convert` with
  `None` options keeps `Off`.

- [ ] **Step 1: Write the failing tests**
  - `convert_with_normals_writes_the_attribute` (convert_roundtrip.rs):
    a synthetic PLY plane without normals, `normals: Estimate` → metadata
    lists `normal` (float × 3, min −1, max 1); every decoded point of the
    root and of a leaf has `|n · plane normal| > 0.99` or `n == 0`.
  - `normals_are_continuous_across_chunks`: a plane large enough for chunk
    level ≥ 1 (use the existing chunk-forcing helper in `convert_roundtrip.rs`)
    → points within one spacing of a chunk face have
    `|n · plane normal| > 0.99`.
  - `source_normals_are_kept_unless_recomputed`: a PLY with normals
    `[0, 0, 1]` on a tilted plane: `Estimate` → decoded normals `[0, 0, 1]`;
    `Recompute` → tilted normal.
  - `normals_pass_respects_the_memory_budget`: the smallest budget the
    existing budget tests use → converts; `MemoryGate` peak never above the
    budget (reuse the existing peak assertion helper).
  - `old_octree_without_normals_still_opens`: convert with `Off` → no
    `normal` attribute; `Octree::open` and `read_node` work as before.
  - `cache_without_normals_misses_when_normals_requested` (cache.rs): a cache
    converted `Off` → `open_or_convert` with `Estimate` reconverts (progress
    reports `Pass::Normals`); a second call hits.
  - `cli_normals_flag` (cli.rs): `cirrus-convert in.ply -o out.octree
    --normals` exits 0 and the metadata has `normal`.
  - `open_dialog_estimates_normals_by_default` (dialogs.rs harness):
    `Estimate normals` checked, `Recompute normals` unchecked; the request
    sent carries `NormalsMode::Estimate`.
- [ ] **Step 2: Run** `cargo test -p cirrus-core normals cache_without cli_normals` and
  `cargo test -p cirrus-app open_dialog_estimates` — expected FAIL.
- [ ] **Step 3: Implement** per Interfaces. `Pass::Normals` reports points
  done/total like `Indexing`; every `match` on `Pass` gains the arm.
- [ ] **Step 4: Run** the gate, then `cargo test --workspace -- --ignored`
  (known failures only) — expected PASS.
- [ ] **Step 5: Commit** `feat: write PCA normals in the converter`.

### Task 3: Normal upload and two-sided G-buffer normals (opus — GPU)

**Files:**
- Modify: `crates/cirrus-render/src/gpu.rs` (`GpuPoint` ~2082, the record →
  `GpuPoint` build ~2169, vertex buffer layout)
- Modify: `crates/cirrus-render/src/points.wgsl` (vertex input,
  `VertexOutput` ~27 gains `@location(5) normal: vec3<f32>` in view space)
- Modify: `crates/cirrus-render/src/quality.wgsl` (`fragment_gbuffer` ~16)
- Modify: `crates/cirrus-render/src/budget.rs` (per-point GPU bytes)
- Test: unit tests in `gpu.rs`; `crates/cirrus-render/tests/quality_gpu.rs`

**Interfaces:**
- Produces:
  ```rust
  // GpuPoint
  /// Octahedral normal, x and y as unorm16 in 1..=65535; 0 means none (R72).
  pub normal: u32,
  pub fn pack_normal(n: [f32; 3]) -> u32;           // [0;3] or non-finite → 0
  pub fn unpack_normal(packed: u32) -> Option<[f32; 3]>;
  ```
- Shader: decode in the vertex stage; `normal == 0` → `-view direction`
  (camera-facing); transform with the view matrix; in `fragment_gbuffer`
  flip when `dot(n, to_camera) < 0`, then store `n * 0.5 + 0.5` (R17).
  The live `points.wgsl` fragment output is unchanged.

- [ ] **Step 1: Write the failing tests**
  - `normal_packing_round_trips`: 1 000 random unit vectors →
    `angle(unpack(pack(n)), n) < 0.01°`; `[0, 0, ±1]`, axis vectors exact
    within 1e-4; `pack([0.0; 3]) == 0`; `unpack(0) == None`; no unit vector
    packs to 0.
  - `gpu_point_is_four_bytes_larger`: `size_of::<GpuPoint>()` equals the
    previous size + 4; the budget test fixtures follow.
  - `old_octree_uploads_without_normals`: a node of a layout without `normal`
    builds `GpuPoint`s with `normal == 0`.
  - `real_adapter_gbuffer_normal_faces_the_camera` (quality_gpu.rs,
    `#[ignore]`): a plane with normals `[0, 0, −1]` seen from +z → G-buffer
    normal decodes to view-space +z (flipped); without normals → +z too.
- [ ] **Step 2: Run** `cargo test -p cirrus-render normal_packing gpu_point_is old_octree_uploads` — expected FAIL.
- [ ] **Step 3: Implement** per Interfaces.
- [ ] **Step 4: Run** the gate, then `cargo test --workspace -- --ignored`
  (known failures only) — expected PASS. Real-app check (AGENTS.md §7):
  `cargo run -p cirrus-app -- --open .shots/wave.octree --screenshot .shots/r03-live.png`
  looks as before (live view unchanged).
- [ ] **Step 5: Commit** `feat: upload point normals to the GPU`.

### Task 4: Sun, sky and soft sun shadows (opus — GPU)

**Files:**
- Modify: `crates/cirrus-render/src/quality/look.rs` (light fields, defaults,
  `validate`)
- Modify: `crates/cirrus-render/src/quality/sample.rs` (sun jitter)
- Modify: `crates/cirrus-render/src/quality/renderer.rs` (shadow map target,
  shadow pipeline, uniforms), `crates/cirrus-render/src/quality.wgsl`
  (shadow vertex/fragment, lit term in the shade pass and in
  `fragment_see_through`)
- Modify: `crates/cirrus-render/src/quality/job.rs` (`StillSettings`),
  `crates/cirrus-render/src/engine.rs` (`render_sample` ~775,
  `RenderStats` ~31, `release_quality` ~856 frees the shadow map)
- Modify: callers of `render_sample`/`StillSettings` in `cirrus-app`
  (`app/render_job.rs`, `app/preview.rs`, `looks.rs::still`) passing the tier
  default for now
- Test: unit tests in `look.rs`, `sample.rs`; `tests/quality_gpu.rs`

**Interfaces:**
- Consumes: Task 3 G-buffer normals.
- Produces:
  ```rust
  // Look (R83 defaults)
  pub lighting: f32,            // 0
  pub sun_azimuth: f32,         // 225, degrees CCW from +x
  pub sun_elevation: f32,       // 35
  pub sun_intensity: f32,       // 1.6
  pub sun_colour: [f32; 3],     // [1.0; 3]
  pub sky_intensity: f32,       // 0.35
  pub sky_colour: [f32; 3],     // [1.0; 3]
  pub shadow_strength: f32,     // 1
  pub shadow_softness: f32,     // 0.5, degrees
  pub shadow_area: f32,         // 100, metres (R76)
  // StillSettings
  pub shadow_map: u32,
  // ViewerEngine
  pub fn render_sample(&mut self, device, queue, encoder, look: &Look,
      shadow_map: u32, index: u32, accumulated: u32) -> Result<(), String>;
  // RenderStats (Auto inputs for Task 6)
  pub visible_bounds: Option<([f64; 3], [f64; 3])>,  // world AABB of selected nodes
  pub finest_spacing: f64,                            // smallest selected-node spacing
  // sample.rs
  /// Toward-sun unit vector (spike convention: (cos el cos az, cos el sin az,
  /// sin el)), jittered for sample `index` inside `softness` degrees with
  /// halton(index+1, 11) angle and sqrt(halton(index+1, 13)) radius.
  pub fn sun_direction(azimuth: f32, elevation: f32, softness: f32, index: u32) -> [f64; 3];
  ```
- Shadow pass (solid mode, only when `lighting > 0 && shadow_strength > 0`):
  `Depth32Float` `shadow_map × shadow_map`, orthographic from the jittered
  sun over a square of `shadow_area` centred on the camera target, depth
  range from the selected nodes' bounds; points at 2.5 shadow texels;
  lookup with a normal offset of 2 texels and depth bias 2e-4 (R75).
  Allocated with the quality targets, re-created on a size change.
- Lit term (R74), in view space:
  `lit = albedo · (sky_colour · sky · ao + sun_colour · sun · max(n·l, 0) ·
  mix(1, shadow, shadow_strength) · mix(1, ao, 0.5))`;
  `colour = mix(flat, lit, lighting)` where `flat` is today's shaded colour
  and `ao = 1` until Task 5. See-through: per point, sky + sun `n·l`, no
  shadow, no occlusion (R81).

- [ ] **Step 1: Write the failing tests**
  - `light_ranges_validate`: default `Ok`; `lighting 1.5`, `sun_intensity 6`,
    `sky_intensity 3`, `shadow_softness 11`, `shadow_area 0`,
    `sun_elevation 91` each `Err`.
  - `sun_direction_follows_azimuth_and_jitters_inside_softness`: az 0, el 0,
    softness 0 → `[1, 0, 0]`; az 90, el 90 → `[0, 0, 1]` (1e-9); softness 5
    over 64 indices → every angle to the unjittered direction ≤ 5° and the
    mean angle > 1°.
  - `real_adapter_lighting_zero_matches_flat` (`#[ignore]`): Daylight-like
    look with `lighting 0` → identical bytes to `Look::default()` with the
    same samples.
  - `real_adapter_sun_lights_faces_by_angle` (`#[ignore]`): two planes facing
    +x and +y, sun az 0 el 0, lighting 1, shadows 0 → +x plane brighter.
  - `real_adapter_box_casts_a_shadow` (`#[ignore]`): a block on a ground
    plane, sun el 35 → a ground pixel behind the block is darker than one in
    front by > 30 %; `shadow_strength 0` → equal within 2 %.
- [ ] **Step 2: Run** `cargo test -p cirrus-render light_ranges sun_direction` — expected FAIL.
- [ ] **Step 3: Implement** per Interfaces, starting from the spike's shade
  and shadow shaders.
- [ ] **Step 4: Run** the gate, then `cargo test --workspace -- --ignored`
  (known failures only) — expected PASS.
- [ ] **Step 5: Commit** `feat: light points with a sun, sky and soft shadows`.

### Task 5: Ambient occlusion (opus — GPU)

**Files:**
- Modify: `crates/cirrus-render/src/quality/look.rs` (`occlusion_strength`
  default 1, `occlusion_radius` default 0.4 m)
- Modify: `crates/cirrus-render/src/quality.wgsl` (shade pass),
  `crates/cirrus-render/src/quality/renderer.rs` (uniforms)
- Test: unit tests in `look.rs`; `tests/quality_gpu.rs`

**Interfaces:**
- Consumes: Task 4 lit term (`ao` slot).
- Produces: `Look { pub occlusion_strength: f32, pub occlusion_radius: f32 }`.
- Rule (R79, spike ~236-241): 16 taps in screen space covering
  `occlusion_radius` metres at the pixel's depth, rotated by
  `halton(index + 1, 17) · 2π` per sample; `occ += max(0, dot(v/|v|, n) −
  0.15) · (1 − smoothstep(0.5R, R, |v|))`;
  `ao = clamp(1 − strength · occ / 8, 0, 1)`. Solid mode only.

- [ ] **Step 1: Write the failing tests**
  - `occlusion_ranges_validate`: `strength 3.1`, `radius 0` → `Err`.
  - `real_adapter_occlusion_darkens_inner_corners` (`#[ignore]`): an inside
    corner of three planes, lighting 1, shadows 0, sun 0, sky 1 → a pixel
    next to the corner is darker than a mid-wall pixel by > 10 %; strength
    0 → within 2 %.
  - `real_adapter_flat_plane_has_no_occlusion` (`#[ignore]`): an open plane
    → occlusion changes no pixel by more than 2 %.
- [ ] **Step 2: Run** `cargo test -p cirrus-render occlusion_ranges` — expected FAIL.
- [ ] **Step 3: Implement** per Interfaces.
- [ ] **Step 4: Run** the gate, then `cargo test --workspace -- --ignored`
  (known failures only) — expected PASS.
- [ ] **Step 5: Commit** `feat: add ambient occlusion to the shade pass`.

### Task 6: Light in looks, presets, Look panel and docs (sonnet)

**Files:**
- Modify: `crates/cirrus-app/src/looks.rs` (`LookDto`, `AutoInputs` ~59,
  `resolve`, built-ins ~165-217, `RenderSettingsDto`)
- Modify: `crates/cirrus-app/src/app.rs` (`auto_inputs` ~1972)
- Modify: `crates/cirrus-app/src/performance.rs` (`Tier::shadow_map`)
- Modify: `crates/cirrus-app/src/app/look_panel.rs` (sections, button,
  message, Output row), `app/render_job.rs`, `app/preview.rs`
- Modify: `docs/site/src/tools/render.md`, `docs/site/src/opening.md`
  (Estimate normals) and `docs/site/src/files.md` (normal attribute)
- Test: unit tests in `looks.rs`; harness tests in `look_panel.rs`;
  `ui_snapshots`

**Interfaces:**
- Consumes: Task 4/5 `Look` fields, `RenderStats.visible_bounds`,
  `finest_spacing`, `render_sample(.., shadow_map, ..)`.
- Produces:
  ```rust
  // LookDto: every new Look field, same names; Auto = None for
  // sun_azimuth, sun_elevation (one toggle drives both), shadow_area,
  // occlusion_radius. #[serde(default)] keeps old files at lighting 0.
  // AutoInputs gains
  pub view_azimuth: f32,                               // degrees, atan2(fwd.y, fwd.x)
  pub visible_bounds: Option<([f64; 3], [f64; 3])>,
  pub finest_spacing: f64,
  pub fn auto_sun(auto: &AutoInputs) -> (f32, f32);    // (view_azimuth + 140) mod 360, 35
  pub fn auto_shadow_area(auto: &AutoInputs, target: [f64; 3]) -> f32;  // R76
  pub fn auto_occlusion_radius(auto: &AutoInputs) -> f32;
  // RenderSettingsDto
  pub shadow_map: Option<u32>,          // None = tier default; 2048 | 4096 | 8192
  // performance.rs
  impl Tier { pub fn shadow_map(self) -> u32; }   // High, Medium 4096; Low 2048 (R77)
  ```
- Presets (R82, R83; other fields as plan 02): Daylight `lighting 1`, sun
  Auto, shadows and occlusion at defaults; Illustration = Daylight on white
  plus its edges; Studio white = Daylight on white with `sky_intensity 1.0`,
  `shadow_softness 6`, `shadow_strength 0.5`; Cinematic = Daylight + depth of
  field; X-ray and X-ray white `lighting 1`; Draft and Classic `lighting 0`.
- Preview uses `min(setting, 2048)` for the shadow map (R77); stills use the
  setting.
- Look panel: `Light` (Lighting, Sun azimuth/elevation with `Auto`, sun
  intensity and colour, sky intensity and colour, `Place sun for this view`
  which writes `auto_sun` into fixed values), `Shadows` (strength, softness,
  area with `Auto`), `Occlusion` (strength, radius with `Auto`); Output gains
  `Shadow map` (Auto, 2048, 4096, 8192). While `lighting > 0`, one line per
  shown cloud whose octree layout has no `normal`: the constraint copy with
  the cloud's name (R88).

- [ ] **Step 1: Write the failing tests**
  - `auto_sun_sits_behind_left`: `view_azimuth 90` → `(230, 35)`;
    `view_azimuth 300` → `(80, 35)`.
  - `auto_occlusion_radius_clamps_to_spacing`: target 100 m, spacing 0.01 →
    `0.5` (50 × spacing); target 1 m, spacing 0.01 → `0.02`; target 20 m →
    `0.2`.
  - `auto_shadow_area_covers_visible_bounds`: bounds ±10 m around target →
    `40`; bounds 1 km away with target distance 10 → capped at `80`; no bounds
    → `8 × target distance`.
  - `presets_carry_light`: Daylight `lighting 1`, Studio white `sky 1.0`,
    `softness 6`; Draft `lighting 0`; every built-in `resolve(..).validate()`
    `Ok`; plan 02's round-trip test still passes; `{"point_size": 2.0}` →
    `lighting 0`.
  - `place_sun_freezes_auto` (harness): Auto on, `view_azimuth 0` → click
    `Place sun for this view` → `sun_azimuth Some(140)`, `sun_elevation
    Some(35)`.
  - `look_panel_names_clouds_without_normals` (harness): one cloud without
    normals named `scan_01`, Daylight → label `No normals in scan_01:
    reconvert with normals for lighting.`; Classic → no label.
  - `tier_shadow_map_defaults`: High 4096, Medium 4096, Low 2048;
    `RenderSettingsDto { shadow_map: Some(3000) }.validate()` `Err`.
- [ ] **Step 2: Run** `cargo test -p cirrus-app auto_sun auto_occlusion auto_shadow presets_carry place_sun look_panel_names tier_shadow` — expected FAIL.
- [ ] **Step 3: Implement** per Interfaces; follow `docs/design/design-system.md`.
- [ ] **Step 4: Run** the gate; re-record `snapshot_look_panel`
  (`UPDATE_SNAPSHOTS=1 cargo test -p cirrus-app --test ui_snapshots -- --ignored snapshot_look_panel`);
  then `cargo test --workspace -- --ignored` (known failures only).
- [ ] **Step 5: Real-app check** (AGENTS.md §7, spec 11): reconvert the
  source of `.shots/wave.octree` (or any LAS/PLY at hand) with
  `cargo run -p cirrus-core --bin cirrus-convert -- <source> -o .shots/wave-n.octree --normals --force`;
  save a scene with the Daylight look and one with X-ray, then
  `cargo run -p cirrus-app -- --open-scene .shots/daylight.cirrus-scene --render .shots/r03-daylight.png`
  and the same for X-ray, at 1920 × 1080 and 3840 × 2160 → exit 0, lit images
  with shadows. Record timings and anything pending (GUI-only checks) in
  `PROGRESS.md`.
- [ ] **Step 6: Docs** `tools/render.md` (Light, Shadows, Occlusion, Place
  sun, shadow map, the no-normals message) `opening.md` (Estimate
  normals, Recompute normals, `--normals`, `--recompute-normals`) and
  `files.md` (the `normal` attribute, 12 bytes per point, unoriented).
- [ ] **Step 7: Commit** `feat: add light to looks and complete the presets`.
