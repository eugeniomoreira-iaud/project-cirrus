# Plan 11 — Orthophoto export

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** File > Export orthophoto… writes a scaled orthographic PNG of the top
plan or a section plane, with a world file, a coverage mask and a report;
Export section gains its PNG option on the same renderer. First, the vertical
section frame turns so u runs left to right as seen from the view side.

**Architecture:** The export drives the one `ViewerEngine` the viewport
already uses, on the UI thread: while it runs, the viewport renders the
current export tile (an orthographic camera over a 2048 px square) instead of
the user's camera, with the point budget lifted, a refinement floor of half a
pixel and a transparent clear. When `ViewerEngine::detail_settled` reports the
frame complete, the app reads the colour texture back
(`cirrus_render::read_rgba`, the tests' `copy_texture_to_buffer` made public),
copies it into the output image and moves to the next tile. Hole fill,
coverage, PNG, world file and report are written by a `FileJob` per output
image. The frame maths (drawing frame, area, tile cameras, layout, fill) is
pure code in a new `cirrus_app::ortho` module; the world file writer sits in
`cirrus_core::section` next to the DXF writer.

**Tech Stack:** Rust, wgpu, egui 0.33.3, egui_kittest, image 0.25 (png),
glam, serde.

**Spec:** [extract-and-document.md](../../../specs/done/round-06/extract-and-document.md)
section 8, section 7's PNG option (`Image at [2] mm/px`, writes `<name>.png`
and `<name>.pgw`), 12–14 as they apply, and 16 (plan 11 row). Builds on plan
09 (sections, Look along section) and plan 10 (Export section dialog,
`section_job.rs`, `SECTION_JOB`), merged on main.

## Global Constraints

- No new dependency. PNG goes through `image` (already in `cirrus-app`,
  `features = ["png"]`); the world file is hand-written.
- Scene file unchanged: orthophotos are files, not scene objects, no Results
  row (spec decision 17).
- Render tile 2048 × 2048 px (`ortho::RENDER_TILE`). Single image cap
  200,000,000 px (`ortho::MAX_PIXELS`); above it "Split into tiles" is forced
  and each 8192 px output tile (`ortho::SPLIT_TILE`) is its own PNG and
  world file.
- Detail rule: a tile is read back once every drawn node whose spacing exceeds
  GSD/2 has its children drawn (or has none) — the engine's refinement floor
  is 0.5 px at the tile's scale — with the point budget lifted to
  `self.performance.max_budget(u64::MAX)` for the export. A tile not settled
  after 60 s is read back as it is and counted "below full detail".
- Look: the viewport's colour mode and EDL; point size is the level spacing in
  pixels, at least 1 (adaptive points on, cloud point size 1, draw cap off).
- Empty pixels: cleared with alpha 0, so coverage is `alpha > 0` before
  filling; holes filled from the nearest covered pixel within Gaps px
  (two-pass, Euclidean); pixels left empty are white in the RGB PNG.
- World file (`.pgw`, six lines, LF, 6 decimals): pixel width, 0, 0, minus
  pixel height, u and v of the upper-left pixel centre. Top plan and
  horizontal sections: u = world X, v = world Y. Vertical sections: the
  section's drawing frame, which after Task 1 runs u left to right as seen
  from the view side, so the pixel width is always positive (Rulings).
- Vertical section frame (Task 1): u origin at the end of the section line
  that is on the left as seen from the view side — pick A when `flip`, else
  pick B — u along the line towards the other end, v = world Z. DXF, line
  CSV, report and world file all use it.
- Copy, exactly: command `Export orthophoto…` (icon `icons::IMAGE_SQUARE`, id
  `export_ortho`); dialog title `Export orthophoto`; rows `View` (`Top plan`,
  `Section`), `Section depth` (`Slab only`, `Beyond the plane`), `Area`
  (`Visible extent`, `Current view`), `Resolution` (`mm/px`), `Gaps` (`Fill
  holes up to` … `px`), `Output` (`Split into tiles of 8192 px`), `File`,
  `Choose…`; note `Points are read at the level whose spacing is 1 mm or
  finer.` (GSD/2, mm, up to 2 decimals, trailing zeros trimmed); size line
  `24.10 x 17.80 m` and `12,050 x 8,900 px · 1 file · about 320 MB`; primary
  `Export orthophoto`; Activity row `Orthophoto · <file name>`, message
  `Tile 3 of 24`; done message `Exported orthophoto to <path>.`; cancel
  status `Cancelling orthophoto`; report `Coverage 94.2 %`.
- Export section PNG row, exactly: `PNG` with checkbox `Image at` and a
  `mm/px` field, default off and 2.
- Disabled-state hovers: `Choose a file`, `Nothing to export in this area`,
  `<file> already exists there. Choose another file.`, `An orthophoto export
  is running`, `Open a cloud first`, `Above 200 Mpx the image is split into
  tiles` (on the forced checkbox).
- Files: `<stem>.png`, `<stem>.pgw`, `<stem>-report/` (`report.md`,
  `coverage.png`); split: `<stem>_<row>_<col>.png` and `.pgw` (1-based, row 1
  at the top) and `coverage_<row>_<col>.png` in the report. Nothing is ever
  overwritten (`File::create_new`); a failed or cancelled export removes what
  it wrote.
- Cancel returns within 500 ms between tiles; the fill checks per row.
- Windows and macOS: no platform-specific code.
- Each task commit updates `docs/plans/done/round-06/PROGRESS.md`; task N's Commit
  cell is filled in task N+1's commit, task 8's in a final docs commit. Commit
  messages end with the trailer
  `Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>`.
- Gate: `cargo fmt --all --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace`.
  Tasks 2 and 3 also run their ignored GPU tests on a real adapter
  (`cargo test -p cirrus-render --test gpu -- --ignored <name>`).

## Review Focus

- An area with nothing in it (Section in empty air, or a clip box that keeps
  nothing): `Nothing to export in this area`, no job, no file. Test in Task 5.
- A tiny GSD on a large site (0.1 mm/px on 100 m): the size line and forced
  split show before anything renders; the image is never allocated above the
  cap. Test in Task 4.
- The section a running export reads is removed or edited: the export keeps
  the frame it started with (requests copy the section), no panic. Test in
  Task 6.
- Cancel mid-export, and a clash appearing after the dialog closed: no PNG,
  PGW or report left; the clash is named. Test in Task 6.
- The camera after the dialog: Cancel restores the user's camera exactly, and
  so does the end of the export. Test in Task 6.

---

### Task 1: Section frame runs left to right from the view side

**Files:**
- Modify: `crates/cirrus-app/src/section.rs` (`uv_rows`, `uv_to_world`,
  `frame_text`; tests `uv_rows_follow_the_drawing_frame`,
  `frame_text_states_the_frame`)
- Check: `crates/cirrus-app/src/section_job.rs` and
  `crates/cirrus-app/src/app/section_tool.rs` tests (they go through
  `uv_rows` / `uv_to_world`, so only expected values may move)

**Interfaces:**
- Produces (signatures unchanged):
  ```rust
  impl Section {
      /// Vertical: u origin O = A when `flip`, else B (A + along · length);
      /// u axis d = along when `flip`, else −along; v = world Z.
      pub fn uv_rows(&self) -> [[f64; 4]; 2];
      pub fn uv_to_world(&self, uv: [f64; 2]) -> DVec3;
      /// Vertical: "u = distance along the line from <A|B> (x, y, z) towards
      /// (dx, dy, 0), left to right from the view side, v = world Z" (3 decimals; O and d).
      pub fn frame_text(&self) -> String;
  }
  ```
- Why A when flipped: Look along section's camera has right = (−sin yaw_c,
  cos yaw_c, 0) with yaw_c = atan2(n); for n = `normal()` that is −along
  unflipped and +along flipped. Horizontal sections are unchanged. Stored
  `lines` need no migration: `flip` is already a geometry edit that clears
  them, and no plan-10 file has shipped.

- [ ] **Step 1: Change the failing tests** (section.rs)
  - `uv_rows_follow_the_drawing_frame`: upright A (1,1,0) B (1,5,0)
    unflipped → point (1,4,0) gives u = 1 (from B), (1,3,2) gives (2, 2);
    `uv_to_world([1.0, 0.0]) == (1, 4, 0)`; the same section flipped →
    (1,4,0) gives u = 3.
  - `frame_text_states_the_frame`: A (1,2,3), B = A + X, unflipped → contains
    `from B (2.000, 2.000, 3.000) towards (-1.000, 0.000, 0)`; flipped →
    contains `from A (1.000, 2.000, 3.000) towards (1.000, 0.000, 0)`.
  - New `frame_reads_left_to_right_from_the_view_side`: for yaw in {0, 1.0,
    −2.5} and flip in {false, true}, `look_along`'s camera right
    (`(-sin yc, cos yc, 0)`, yc = atan2(n.y, n.x)) dotted with
    `uv_to_world([1,0]) − uv_to_world([0,0])` is 1 within 1e-12.
- [ ] **Step 2: Run** `cargo test -p cirrus-app -- uv_rows frame_text frame_reads` — expected FAIL.
- [ ] **Step 3: Implement** per Interfaces; adjust any plan-10 test in
  section_job.rs or section_tool.rs whose expected u values move (geometry
  checks such as line count and RMS stay).
- [ ] **Step 4: Run** the gate — expected PASS.
- [ ] **Step 5: Commit** `fix: run the vertical section frame left to right from the view side` (PROGRESS row 1).

### Task 2: Offscreen tile render and readback

**Files:**
- Create: `crates/cirrus-render/src/readback.rs` (`pub mod readback;` and
  `pub use readback::read_rgba;` in `lib.rs`)
- Modify: `crates/cirrus-render/src/gpu.rs` (`GpuState.clear_alpha: f64`,
  default 1.0, used as `a` in the colour clear ~1420; `set_clear_alpha`)
- Modify: `crates/cirrus-render/src/engine.rs` (`set_transparent_background`)
- Modify: `crates/cirrus-render/tests/gpu.rs` (`read_colors` ~689 becomes a
  call to `read_rgba`; new test)

**Interfaces:**
- Produces:
  ```rust
  // cirrus_render::readback
  /// RGBA8 bytes of `texture` (sRGB-encoded for the viewport target), rows
  /// unpadded, top row first. Blocks until the GPU finishes the copy.
  pub fn read_rgba(device: &wgpu::Device, queue: &wgpu::Queue, texture: &wgpu::Texture) -> Result<Vec<u8>, String>;
  impl ViewerEngine {
      /// Clears the colour target with alpha 0 instead of 1 from the next
      /// frame on; points still write alpha 1, EDL keeps the alpha.
      pub fn set_transparent_background(&mut self, transparent: bool);
  }
  ```
- `read_rgba` is the body of the test helper `read_colors` (row pitch rounded
  up to 256, `map_async`, `PollType::wait_indefinitely`), taking the size
  from `texture.size()`.
- No new render path: a tile is the viewport target at 2048 × 2048 under an
  orthographic `Camera` built as a struct literal (Task 5 builds them).

- [ ] **Step 1: Write the failing test** (tests/gpu.rs, `#[ignore = "requires a real graphics adapter"]`)
  - `ortho_tile_places_a_point_within_half_a_pixel`: `point_octree(&[[0.3, -0.2, 0.0]])`,
    view point size 1, `set_transparent_background(true)`; camera
    `Camera { target: DVec3::ZERO, yaw: -FRAC_PI_2, pitch: FRAC_PI_2, distance: 10.0, vertical_fov: FRAC_PI_4, ortho_height: 2.0, projection: Projection::Orthographic }`,
    viewport `[64, 64]`; settle as `render` in the class test does; `read_rgba`
    of `engine.color_texture()`. The alpha-weighted centroid of pixels with
    alpha > 0 is within 0.5 px of `(x, y) = ((0.3 + 1) / 2 * 64, (1 - (-0.2 + 1) / 2) * 64)`
    = `(41.6, 38.4)` taken as pixel-centre coordinates (centroid + 0.5); every
    other pixel has alpha 0.
- [ ] **Step 2: Run** `cargo test -p cirrus-render --test gpu -- --ignored ortho_tile_places` — expected FAIL (no `read_rgba`).
- [ ] **Step 3: Implement** per Interfaces.
- [ ] **Step 4: Run** the GPU test again — expected PASS; then the gate.
- [ ] **Step 5: Commit** `feat: read back the viewport target with a transparent clear` (PROGRESS row 2, row 1 Commit cell).

### Task 3: LOD rule and lifted budget for export tiles

**Files:**
- Modify: `crates/cirrus-render/src/streaming.rs` (`ViewUpdate.refine_floor:
  f64`; `SelectionOutput.{done, truncated}: bool`; `IncrementalSelection::expanded`
  enqueues children only when the parent's `node_priority` exceeds
  `view.refine_floor`; the worker sets `done` when `step` returns `None` for
  the revision and `truncated` when `blend` ran)
- Modify: `crates/cirrus-render/src/engine.rs` (`refine_floor` field, sent in
  `publish_view` ~777; `set_refine_floor`; `detail_settled`)
- Test: `crates/cirrus-render/tests/streaming.rs`, `crates/cirrus-render/tests/gpu.rs`

**Interfaces:**
- Consumes: `node_priority` (error in pixels: spacing × viewport height /
  ortho height).
- Produces:
  ```rust
  impl ViewerEngine {
      /// Children of a node whose on-screen spacing is at most `pixels` are
      /// not selected. 0 (the default) refines until the budget runs out.
      pub fn set_refine_floor(&mut self, pixels: f64);
      /// After `prepare_frame`: `Some(truncated)` when the last frame drew
      /// every node the selection for the current view wants, in full, the
      /// selection is done and nothing is loading or uploading; `truncated`
      /// when the point budget cut the selection. `None` otherwise.
      pub fn detail_settled(&self) -> Option<bool>;
  }
  ```
- `detail_settled` compares `last_draws` (key and count) with the selection's
  `wanted` for `output.revision == view_revision`, plus `output.done`,
  `pending_loads == 0` and `pending_uploads == 0`. `set_draw_cap(u64::MAX)` is
  the caller's job (Task 6).

- [ ] **Step 1: Write the failing tests**
  - tests/streaming.rs `selection_stops_at_the_refine_floor`: a
    `wide_test_octree(3, 8)` under an orthographic camera whose root error is
    4 px; floor 1.0 → the selection holds levels 0–2 only (level 2 error 1 px
    stops), `done`, not `truncated`; floor 0 → level 3 nodes too.
  - tests/streaming.rs `selection_reports_truncation`: same octree, budget 100
    points, floor 0 → `truncated`.
  - tests/gpu.rs (ignored) `export_tile_settles_at_the_floor`: real engine,
    same fixture, floor 1.0, budget lifted, draw cap off → within 10 s of
    frames `detail_settled() == Some(false)` and no drawn node is level 3;
    after `set_view` to a moved camera, the next frame's `detail_settled()` is
    `None`.
- [ ] **Step 2: Run** `cargo test -p cirrus-render --test streaming -- refine_floor truncation` — expected FAIL.
- [ ] **Step 3: Implement** per Interfaces.
- [ ] **Step 4: Run** the tests, `cargo test -p cirrus-render --test gpu -- --ignored export_tile_settles`, then the gate — expected PASS.
- [ ] **Step 5: Commit** `feat: settle export tiles at half a pixel of spacing` (PROGRESS row 3, row 2 Commit cell).

### Task 4: Assembly, hole fill, coverage mask, size cap

**Files:**
- Create: `crates/cirrus-app/src/ortho.rs` (`pub mod ortho;` in `lib.rs`)

**Interfaces:**
- Produces:
  ```rust
  // cirrus_app::ortho
  pub const RENDER_TILE: u32 = 2048;
  pub const SPLIT_TILE: u32 = 8192;
  pub const MAX_PIXELS: u64 = 200_000_000;
  /// Pixel rectangle: x, y of the top-left pixel, width, height.
  #[derive(Clone, Copy, Debug, PartialEq, Eq)]
  pub struct PixelRect { pub x: u32, pub y: u32, pub w: u32, pub h: u32 }
  pub fn must_split(width: u32, height: u32) -> bool; // > MAX_PIXELS
  /// Output images, row-major from the top: one when !split, else SPLIT_TILE squares cut at the edges.
  pub fn output_tiles(width: u32, height: u32, split: bool) -> Vec<PixelRect>;
  /// Render tiles (RENDER_TILE squares, top-left origins) covering `out`.
  pub fn render_tiles(out: PixelRect) -> Vec<PixelRect>;
  /// An output image being assembled: RGB plus the coverage mask (1 = data).
  pub struct Raster { pub rect: PixelRect, pub rgb: Vec<u8>, pub mask: Vec<u8> }
  impl Raster {
      pub fn new(rect: PixelRect) -> Raster; // rgb white, mask 0
      /// Copies the part of an RGBA render tile at `tile` that lies inside
      /// `self.rect`; pixels with alpha 0 stay as they are.
      pub fn blit(&mut self, tile: PixelRect, rgba: &[u8]);
      /// Pixels with data, before any fill.
      pub fn covered(&self) -> u64;
      /// Fills each empty pixel from the nearest covered one within `radius`
      /// px (Euclidean); the mask is unchanged. Err(Cancelled) when `cancel` is set.
      pub fn fill_holes(&mut self, radius: u32, cancel: &CancelToken) -> cirrus_core::Result<()>;
  }
  ```
- `fill_holes`: two passes of nearest-source propagation (forward over
  top-left neighbours, backward over bottom-right ones, 8-connected), keeping
  per pixel the index of its nearest covered pixel by squared distance;
  then fill pixels whose source is within `radius²`. Check `cancel` once per
  row. Radius 0 returns at once.

- [ ] **Step 1: Write the failing tests** (ortho.rs `#[cfg(test)]`)
  - `cap_forces_split_above_200_mpx`: `must_split(14_142, 14_142)` false
    (199,996,164 px), `must_split(14_143, 14_143)` true.
  - `output_tiles_cut_at_the_edges`: `output_tiles(20_000, 9_000, true)` → 6
    rects, first `{0,0,8192,8192}`, last `{16384, 8192, 3616, 808}`;
    `output_tiles(20_000, 9_000, false)` → one `{0,0,20000,9000}`.
  - `render_tiles_cover_an_output_tile`: `render_tiles({8192, 0, 8192, 8192})`
    → 16 tiles starting at `{8192,0,2048,2048}`; `render_tiles({0,0,3000,100})`
    → 2 tiles.
  - `blit_crops_and_keeps_alpha_zero`: raster `{0,0,4,4}`, a 2048 tile at
    `{2,2,..}` whose first pixel is red alpha 255 and the rest alpha 0 →
    pixel (2,2) red with mask 1, `covered() == 1`, pixel (3,3) white mask 0.
  - `fill_reaches_the_radius_and_no_further`: 9×1 raster, pixel 0 covered
    blue; `fill_holes(3)` → pixels 1–3 blue, pixel 4 white, `covered()` still 1.
  - `fill_takes_the_nearest_source`: 5×1, pixel 0 red, pixel 4 green,
    radius 2 → pixel 1 red, pixel 3 green.
- [ ] **Step 2: Run** `cargo test -p cirrus-app -- ortho::` — expected FAIL.
- [ ] **Step 3: Implement** per Interfaces.
- [ ] **Step 4: Run** the gate — expected PASS.
- [ ] **Step 5: Commit** `feat: assemble ortho tiles with hole fill and a coverage mask` (PROGRESS row 4, row 3 Commit cell).

### Task 5: Ortho frame and world file writer

**Files:**
- Create: `crates/cirrus-core/src/section/world.rs` (re-export `world_file`
  from `section/mod.rs`)
- Modify: `crates/cirrus-app/src/section.rs` (`beyond_box`, `plane_text`;
  `section_job::section_report` uses `plane_text`)
- Modify: `crates/cirrus-app/src/ortho.rs` (view, frame, area, cameras,
  cloud views, level)

**Interfaces:**
- Consumes: `Section::{clip_box, normal, uv_rows, uv_to_world, frame_text}`;
  `Scene::{all_bounds, cloud_views, sections}`; `PixelRect` (Task 4).
- Produces:
  ```rust
  // cirrus_core::section
  /// Six LF-terminated lines, 6 decimals: a, 0, 0, -e, c, f.
  pub fn world_file(pixel_width: f64, pixel_height: f64, upper_left_centre: [f64; 2]) -> String;

  // cirrus_app::section
  impl Section {
      /// Everything on the far side of the plane: horizontal, z from scene
      /// min − 1 m to the plane; vertical, from the plane away from the view
      /// side to the scene bounds, along A..B, z over the grown scene.
      pub fn beyond_box(&self, scene: Aabb) -> ClipBox;
      /// "z = 3.200 m" or "A (x, y, z), direction (dx, dy, 0), length L m".
      pub fn plane_text(&self) -> String;
  }

  // cirrus_app::ortho
  #[derive(Clone, Debug, PartialEq)]
  pub enum OrthoView { Top, Section { section: Section, beyond: bool } }
  #[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
  pub enum OrthoArea { #[default] Visible, Current }
  /// The image in the drawing frame: area [u0, v0, u1, v1] (metres) and GSD.
  /// Image right is +u and image up is +v for every view (Task 1).
  #[derive(Clone, Debug, PartialEq)]
  pub struct OrthoFrame { pub view: OrthoView, pub area: [f64; 4], pub gsd: f64 }
  impl OrthoFrame {
      /// None when the area is empty or not finite. `saved` is the user's
      /// camera and viewport, for Current view.
      pub fn new(scene: &Scene, view: OrthoView, area: OrthoArea, gsd: f64, saved: (&Camera, [u32; 2])) -> Option<OrthoFrame>;
      pub fn size_px(&self) -> [u32; 2]; // ceil(extent / gsd)
      /// Orthographic camera over `tile` (RENDER_TILE square), viewport RENDER_TILE².
      pub fn tile_camera(&self, tile: PixelRect, scene: Aabb) -> Camera;
      /// Camera filling a viewport of `aspect` with the whole area, for the preview.
      pub fn preview_camera(&self, aspect: f64, scene: Aabb) -> Camera;
      /// World segments of the area's outline, for the preview.
      pub fn outline(&self) -> Vec<[DVec3; 2]>;
      /// World file text of `out` (an output_tiles rect).
      pub fn world_file(&self, out: PixelRect) -> String;
      /// "u = world X, v = world Y" or the section's frame_text.
      pub fn frame_text(&self) -> String;
  }
  /// `scene.cloud_views()` for the export: point size 1; Top drops the
  /// section clip; Section sets `section_clip` to the slab or beyond box; dim off.
  pub fn ortho_cloud_views(scene: &Scene, view: &OrthoView) -> Vec<CloudView>;
  /// The first level whose spacing is at most gsd / 2, and that spacing.
  pub fn level_for(root_spacing: f64, gsd: f64) -> (u32, f64);
  ```
- Drawing frame and orientation: Top → u = X, v = Y, camera yaw −π/2, pitch
  π/2 (as `Scene::top`). Horizontal section → as Top, depth
  limited by the slab or beyond box. Vertical section → u, v from
  `uv_rows`, camera yaw `atan2(n.y, n.x)` and pitch 0 with `n = normal()` (as
  `Scene::look_along`); camera right is then +u of Task 1's frame.
- Visible extent: project onto (u, v) the corners of `all_bounds()` and of
  every active box that bounds the view (the scene box, the slab or beyond
  box) and intersect the rectangles; a vertical section also clamps u to
  `[0, length]` (u runs from the view side's left end). Current view: centre the saved camera's target in (u, v),
  height `ortho_height` (perspective: `2 · distance · tan(fov / 2)`), width
  height × viewport aspect.
- Tile camera: target the tile centre on the image plane (Top: z at the
  scene's mid height; section: on the plane, `uv_to_world`), `distance` the
  scene diagonal + 1 m, `ortho_height = RENDER_TILE · gsd`. Pixel (i, j) of
  the tile is centred at `u = u0 + (tile.x + i + 0.5) · gsd`, `v = v1 −
  (tile.y + j + 0.5) · gsd`.
- World file: `world_file(gsd, gsd, centre of out's top-left pixel)`.

- [ ] **Step 1: Write the failing tests**
  - core world.rs `world_file_lines_for_a_known_frame`:
    `world_file(0.002, 0.002, [100.001, 49.999])` ==
    `"0.002000\n0.000000\n0.000000\n-0.002000\n100.001000\n49.999000\n"`.
  - section.rs `beyond_box_starts_at_the_plane`: horizontal at z = 1 over
    scene z 0..3 → box z from −1 to 1; vertical A (0,0,0) B (4,0,0) unflipped
    over scene y −5..5 → keeps y = −2, drops y = +0.5 (normal is +Y, the
    view side) and x = 5.
  - ortho.rs:
    - `top_frame_world_file`: two_cloud_scene, Top, an area forced to
      `[10, 20, 14, 23]`, gsd 0.01 → `size_px() == [400, 300]`; world file of
      `{0,0,400,300}` == `world_file(0.01, 0.01, [10.005, 22.995])`.
    - `vertical_section_tile_reads_left_to_right`: section A (0,0,0) B
      (4,0,0), unflipped; the `{0,0,2048,2048}` tile camera's
      `view_projection` maps `uv_to_world([u0 + gsd/2, v1 − gsd/2])` to NDC
      `(-1 + 1/2048, 1 - 1/2048)` within 1e-9 (image right is +u), and the
      world file's first line is `0.010000`; the same with `flip = true`.
    - `tile_camera_puts_pixel_centres_on_the_grid`: Top frame as above; for
      `{0,0,2048,2048}` the camera's `view_projection([2048, 2048])` maps
      world `(10.005, 22.995, z)` to NDC `(-1 + 1/2048, 1 - 1/2048)` within
      1e-9.
    - `empty_area_has_no_frame` (Review Focus): a vertical section far
      outside the scene bounds → `OrthoFrame::new(..)` is `None`.
    - `level_for_halves_until_fine`: `level_for(0.064, 0.002)` == `(6, 0.001)`;
      `level_for(0.001, 0.002)` == `(0, 0.001)`.
- [ ] **Step 2: Run** `cargo test -p cirrus-core -- world_file` and `cargo test -p cirrus-app -- ortho:: beyond_box` — expected FAIL.
- [ ] **Step 3: Implement** per Interfaces.
- [ ] **Step 4: Run** the gate — expected PASS.
- [ ] **Step 5: Commit** `feat: frame orthophotos and write world files` (PROGRESS row 5, row 4 Commit cell).

### Task 6: Export orthophoto dialog, preview, job and report

**Files:**
- Create: `crates/cirrus-app/src/app/ortho_export.rs` (`mod ortho_export;` in `app.rs`)
- Modify: `crates/cirrus-app/src/ortho.rs` (`OrthoRequest`, `ortho_files`,
  `ortho_report`, `write_output`)
- Modify: `crates/cirrus-app/src/commands.rs` (`Command::ExportOrtho`: label,
  icon `icons::IMAGE_SQUARE`, id `export_ortho`, File menu after
  `ExportSection` ~334, `RailGroup::Export` `[ExportLas, ExportSection,
  ExportOrtho, ExportReport]` ~552, ordinal `42`, both explicit test lists
  ~747/~814, the File-menu order test ~880: `ExportOrtho` at `+ 2`,
  `ExportReport` at `+ 3`)
- Modify: `crates/cirrus-app/src/app.rs` (`const ORTHO_JOB: u64 = u64::MAX -
  3;` ~62; fields `ortho_dialog: OrthoDialog`, `ortho_run: Option<OrthoRun>`;
  `command_state` / `run_command` arms ~1774/~1819; `DialogKind::OrthoFile`
  save picker (`Orthophoto file`, filter `PNG` `png`) ~860 / result ~943;
  `cancel_job` arm `Cancelling orthophoto` ~1013; per-frame hooks around the
  engine setters ~2736/~2885 and `viewport::show` ~2888)
- Modify: `crates/cirrus-app/src/viewport.rs` (`show` gains `render_view:
  Option<(Camera, [u32; 2])>`; when Some, `set_view` gets it instead of the
  user's camera and viewport)
- Modify: `crates/cirrus-app/src/app/panels.rs` ~785 and ~1929,
  `crates/cirrus-app/src/app/states.rs` ~28 (reserved ids start at
  `ORTHO_JOB`; the popover shows `ORTHO_JOB`'s message and fraction)

**Interfaces:**
- Consumes: Tasks 2–5; `FileJob::spawn`; `OperationReport`; `modal`, `Footer`.
- Produces:
  ```rust
  // cirrus_app::ortho
  pub struct OrthoRequest { pub frame: OrthoFrame, pub split: bool, pub gaps: u32, pub png: PathBuf, pub report: Option<PathBuf> }
  /// (png, pgw) per output tile, plus the report folder when `report`.
  pub fn ortho_files(request: &OrthoRequest) -> Vec<PathBuf>;
  /// The first that already exists.
  pub fn ortho_conflict(files: &[PathBuf]) -> Option<PathBuf>;
  /// Fills, writes `png` and its world file with create_new; returns covered pixels.
  pub fn write_output(raster: Raster, frame: &OrthoFrame, png: &Path, gaps: u32, coverage: Option<&Path>, cancel: &CancelToken) -> cirrus_core::Result<u64>;
  pub struct OrthoStats { pub points: u64, pub covered: u64, pub reduced_tiles: u32, pub levels: Vec<(String, u32, f64)>, pub timings: [Duration; 3] }
  /// View, Plane, Frame, GSD, Level, Points, Size, Coverage, Tiles below
  /// full detail, Render, Fill, Write.
  pub fn ortho_report(request: &OrthoRequest, stats: &OrthoStats) -> OperationReport;

  // app/ortho_export.rs
  pub(super) struct OrthoDialog { pub open: bool, pub view_section: Option<u64>, pub beyond: bool, pub area: OrthoArea, pub gsd_mm: f64, pub gaps: u32, pub split: bool, pub file: Option<PathBuf>, pub saved: Option<(Camera, [u32; 2])> }
  // defaults: Top plan, Slab only, Visible extent, 2 mm/px, 3 px, no split; all but open/saved persist
  pub(super) struct OrthoRun { /* queue: VecDeque<OrthoRequest>, current output tile, its Raster,
     next render tile, tile start time, write job (FileJob + CancelToken), stats, created paths */ }
  impl CirrusApp {
      pub(super) fn export_ortho_dialog_ui(&mut self, ctx: &egui::Context);
      pub(super) fn ortho_state(&self) -> Result<(), &'static str>;
      /// Queues requests; starts the run when idle.
      pub(super) fn start_ortho(&mut self, requests: Vec<OrthoRequest>, done: String);
      /// Before viewport::show: engine settings and the tile view, or None.
      pub(super) fn ortho_render_view(&mut self) -> Option<(Camera, [u32; 2])>;
      /// After viewport::show: reads a settled tile back, advances, writes, finishes.
      pub(super) fn advance_ortho(&mut self, ctx: &egui::Context);
  }
  ```
- Dialog (`modal`, `theme::DIALOG_WIDE`, `icons::IMAGE_SQUARE`, `Export
  orthophoto`), rows per Global Constraints. `View`: radio `Top plan` and
  `Section` with a combo of section names (disabled with no sections);
  `Section depth` shows only for Section. The size line updates from
  `OrthoFrame::new`. `Output` checkbox forced on and disabled when
  `must_split`. Primary states in order: `Choose a file`; `Nothing to export
  in this area`; the clash; `ortho_state()`. Footer note: the level note.
- Preview: on open, `saved = Some((camera, viewport))`; while open, the scene
  camera is the frame's `preview_camera`, the viewport draws
  `ortho_cloud_views` and the frame's `outline()` through the
  `selection_edges` argument (`SKY`). Closing the dialog (Cancel or Export)
  restores `saved`.
- Run, per frame: `ortho_render_view` sets lifted budget, refine floor 0.5,
  draw cap off, adaptive points on, transparent background (after the usual
  per-frame setters, so it wins) and returns the current render tile's camera
  at `[RENDER_TILE; 2]` with `ortho_cloud_views`; `advance_ortho` calls
  `detail_settled()`, and on `Some(truncated)` (or after 60 s) reads back with
  `read_rgba`, blits, adds `stats().drawn_points`, moves on. A full output
  tile goes to a `FileJob` running `write_output`; the next output tile waits
  for it (memory: one output image). The last writes the report
  (`OperationReport::write` into a created `<stem>-report`, then
  `coverage.png`). End or cancel: point budget back to
  `scene.limits.point_budget`, floor 0, opaque background, `ctx.request_repaint()`.
  Activity row: `Orthophoto · plan.png`, `Tile n of N`, fraction n/N.
- Errors remove `created` and show `Orthophoto export failed: <error>`;
  cancel shows `Orthophoto export cancelled.`
- `ortho_state`: `Open a cloud first` without a shown cloud; `An orthophoto
  export is running` while `ortho_run` is Some.

- [ ] **Step 1: Write the failing tests**
  - ortho.rs `write_output_writes_png_pgw_and_coverage` (tempdir): a 3×2
    raster with one covered pixel, gaps 0 → `plan.png` decodes 3×2 RGB8,
    `plan.pgw` equals `frame.world_file(rect)`, `coverage.png` L8 with one 255.
  - ortho.rs `write_output_refuses_an_existing_png`: `plan.png` pre-created →
    Err, no `plan.pgw`.
  - ortho.rs `ortho_files_name_split_tiles`: split 20,000 × 9,000 → `plan_1_1.png`,
    `plan_1_1.pgw` … `plan_2_3.pgw`, then `plan-report`.
  - ortho.rs `report_states_coverage`: covered 942 of 1000 → metadata
    `Coverage` == `94.2 %`.
  - ortho_export.rs (kittest):
    - `export_ortho_needs_a_cloud_and_a_file`: no cloud →
      `command_state(ExportOrtho) == Err("Open a cloud first")`; with a cloud,
      dialog open, no file → primary hover `Choose a file`.
    - `dialog_shows_the_size_and_forces_split`: lattice room, Top, 0.1 mm/px
      on a frame over 200 Mpx → the size line reads `· N files · about M MB`
      with N > 1 and the split checkbox is checked and disabled (Review Focus).
    - `cancel_restores_the_camera` (Review Focus): open, change View, Cancel
      → `scene.camera` equals the camera before opening.
    - `removed_section_keeps_the_run` (Review Focus): start a run on Section 1
      (no engine: the run waits), remove Section 1 → `ortho_run` still holds
      its request, no panic.
    - `cancel_leaves_no_files` (Review Focus): start a run into a tempdir,
      `cancel_job(ORTHO_JOB)` → `ortho_run` None, directory empty, message
      `Orthophoto export cancelled.`
  - commands.rs: File menu and label assertions for `Export orthophoto…`.
- [ ] **Step 2: Run** `cargo test -p cirrus-app -- write_output ortho_files report_states export_ortho dialog_shows cancel_restores removed_section cancel_leaves` — expected FAIL.
- [ ] **Step 3: Implement** per Interfaces.
- [ ] **Step 4: Run** the gate — expected PASS; then `cargo run -p cirrus-app -- --open <octree>` and export a top plan once (GPU path; the app has no GPU test harness).
- [ ] **Step 5: Commit** `feat: export orthophotos with a world file and report` (PROGRESS row 6, row 5 Commit cell).

### Task 7: Section PNG option

**Files:**
- Modify: `crates/cirrus-app/src/app/section_output.rs` (`SectionExportDialog.{png: bool, png_mm: f64}`,
  defaults false and 2.0; `PNG` row after `DXF`; conflict check and the
  pending PNG requests)
- Modify: `crates/cirrus-app/src/app.rs` (field `section_pngs: Vec<OrthoRequest>`)

**Interfaces:**
- Consumes: `OrthoFrame::new(scene, OrthoView::Section { section, beyond: false }, OrthoArea::Visible, mm / 1000, saved)`;
  `ortho_files`, `ortho_conflict`, `start_ortho` (Task 6); `section_files` (plan 10).
- Behaviour: with PNG ticked, the dialog's clash check also covers each
  section's `dxf.with_extension("png")` and `.pgw` (and split tiles); a
  section whose frame is None blocks the primary with `Nothing to export in
  this area`. Primary starts the section job as today and keeps one
  `OrthoRequest` per section (`report: None`, `split: must_split(..)`, gaps 3)
  in `section_pngs`; `poll_section_job` on success hands them to
  `start_ortho` with done `Exported N sections to <folder>.`; on error or
  cancel they are dropped. The section's DXF stays when its PNG later fails
  (Rulings).

- [ ] **Step 1: Write the failing tests** (section_output.rs, kittest)
  - `png_row_checks_its_files`: folder holding `Section 1.png`, PNG ticked →
    primary hover contains `Section 1.png already exists there.`; unticked →
    no clash.
  - `section_job_queues_the_png`: PNG ticked, run the export job to the end →
    `ortho_run` holds one request whose png is `<folder>/Section 1.png` and
    view `Section { beyond: false, .. }`.
- [ ] **Step 2: Run** `cargo test -p cirrus-app -- png_row section_job_queues` — expected FAIL.
- [ ] **Step 3: Implement** per Interfaces.
- [ ] **Step 4: Run** the gate — expected PASS.
- [ ] **Step 5: Commit** `feat: write a section PNG with the orthophoto renderer` (PROGRESS row 7, row 6 Commit cell).

### Task 8: Design system, manual and snapshots

**Files:**
- Modify: `docs/design/design-system.md` (§5 icon map: Export orthophoto
  `IMAGE_SQUARE`; §7 File menu: Export orthophoto… after Export section…;
  §10 dialogs: Export orthophoto (420), Export section PNG row; §16 rail
  Export group members)
- Modify: `docs/design/divergences.md` (row D-133, "Orthophoto export": the
  viewport shows the export tiles while it runs, the vertical section frame
  runs left to right from the view side, empty pixels white,
  section PNGs have no report of their own; ruling `revise design (agent,
  owner to confirm)`; edit D-132 to drop "No PNG row in Export section until
  plan 11")
- Modify: `docs/site/src/tools/export.md` (Export orthophoto: view, area,
  resolution, gaps, split, world file, report; Export section PNG),
  `docs/site/src/tools/section.md` (PNG and the world-file frame)
- Modify: `docs/README.md` (plan 11 row), `docs/plans/done/round-06/PROGRESS.md`
- Test: in-crate ignored snapshot `export_ortho_dialog` in
  `crates/cirrus-app/src/app/ortho_export.rs` (lattice room, Top, a file
  set); refresh `menu_file_open` and `export_section_dialog`; PNGs in
  `crates/cirrus-app/tests/snapshots/`, copied to `docs/site/src/images/`

- [ ] **Step 1: Add** the `export_ortho_dialog` snapshot test (ignored, like `snapshot_export_section_dialog`).
- [ ] **Step 2: Refresh** `UPDATE_SNAPSHOTS=1 cargo test -p cirrus-app -- --ignored export_ortho_dialog menu_file_open export_section_dialog`
  and inspect the PNGs (`Export orthophoto…` after `Export section…`; dialog
  420 wide with the size line; Export section shows the PNG row).
- [ ] **Step 3: Edit** the docs.
- [ ] **Step 4: Gate** — expected PASS; then `cargo test --workspace -- --ignored`
  (known failures only, as listed under Plan 10).
- [ ] **Step 5: Commit** `docs: describe orthophoto export` (PROGRESS row 8, row 7 Commit cell); then a final docs commit fills row 8.
- [ ] **Owner, real app:** export a top-plan ortho at 2 mm/px, insert it in a
  CAD program with its world file and check it against a section DXF; export
  a facade from a vertical section with Beyond the plane; time a 150 Mpx
  facade (target under 3 min); orbit is not available while it runs.

## Rulings

- Ruling: the export drives the viewport's own engine on the UI thread, one view at a time; while it runs the viewport shows the tile being rendered — the engine's streamer selects for one view, and a second view means a second selection worker and target set — no orbiting during an export (spec 13's orbit target does not hold for this job); a second view later if exports get long.
- Ruling: readback blocks the UI thread for one 2048 px copy per tile (`PollType::wait_indefinitely`) — a few ms against seconds of loading; no async map state — a stutter per tile.
- Ruling: the detail rule is a refinement floor in the selection (children of a node at ≤ 0.5 px spacing are not selected) plus `detail_settled` — the lifted budget is not spent on levels finer than GSD/2 — none.
- Ruling: the lifted budget is the tier's GPU maximum (`max_budget`), and a tile not settled in 60 s renders anyway, counted in the report — a lifted budget past GPU memory evicts and never settles — "Tiles below full detail" above 0 on very dense tiles.
- Ruling: empty pixels are found by a transparent clear (alpha 0), not by comparing with the background colour — a point may match the background — none.
- Ruling: the PNG is RGB with unfilled pixels white — spec says RGB; white is paper in CAD — a transparent PNG later (alpha is already in the readback).
- Ruling: the vertical section frame's u runs left to right as seen from the view side (origin at that end), so world files keep a positive pixel width — CAD readers often ignore a negative one — plan-10 DXFs of unflipped sections change orientation (none shipped).
- Ruling: Visible extent projects box corners (scene bounds, scene box, slab or beyond box), not kept points; cloud boxes are ignored — no point pass before rendering — a margin of empty pixels around tight cloud boxes.
- Ruling: Current view is the user's camera from before the dialog, turned to the chosen view — the preview replaces the camera while the dialog is open — none.
- Ruling: closing the dialog, by Cancel or Export, restores the user's camera — the export renders its own tile cameras — none.
- Ruling: hole fill works within one output image; split tiles do not fill across their edges — memory is one tile — a seam of unfilled pixels up to Gaps px wide at tile edges.
- Ruling: split exports write one `coverage_<row>_<col>.png` per tile in the report folder; the report's coverage share covers all tiles — a whole-image mask past the cap breaks the one-tile memory bound — none.
- Ruling: the world file writer lives in `cirrus_core::section` beside the DXF writer — spec 14 lists it as a core check — none.
- Ruling: section PNGs write `<name>.png` and `<name>.pgw` without an ortho report; the section report is unchanged — spec 7 lists only those files per section — no coverage figure for section PNGs.
- Ruling: Export section runs its section job first, then the PNGs on the ortho run; a PNG failure leaves the section's DXF and report written — the two jobs run on different threads — a partial file set after a PNG error, named in the message.
- Ruling: no criterion bench for the orthophoto — it is GPU-bound; the report's phase timings and the owner's 150 Mpx check carry spec 13 — none.
- Ruling: the Commit cell of task N is filled in task N+1's commit, task 8's in a final docs commit — a commit cannot hold its own SHA — none.
