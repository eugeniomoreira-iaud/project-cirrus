# Plan 04 — Views and path

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Named views (camera, per-cloud state, clip boxes, folder and class
visibility, look) saved in the scene, one camera path through them with
every value interpolated and on/off changes faded, a timeline strip that
scrubs the rendered preview, and a path render to a PNG sequence that can
resume and, when `ffmpeg` is on `PATH`, ends in an MP4.

**Architecture:** `cirrus-app` gains `views.rs` (the `ViewDto` snapshot,
capture and apply, stored in the scene with stable folder ids) and
`path.rs` (pure interpolation: timeline, centripetal Catmull-Rom camera,
easing, value lerps, fades and midpoint snaps, producing one `FrameState`
per time). `cirrus-render` gains fade inputs only: a per-cloud dissolve
`fade`, a colour-mode blend, per-clip-box fades and per-class fades, all
neutral in the live view. The path job in `app/path_job.rs` turns each
frame's `FrameState` into a plan 01 `StillJob`, writes `name_00001.png`
onward, and then shells out to `ffmpeg` on a background thread. The Views
panel, File > Render path… and the timeline strip drive it.

**Tech Stack:** Rust, glam, wgpu 27.0.1, WGSL, egui/eframe 0.33.3,
serde/serde_json, clap, image, egui_kittest 0.33, `std::process::Command`.

**Spec:** [render-and-camera-path.md](../../../specs/done/round-07/render-and-camera-path.md)
(sections 5.2 path settings, 6.2 last paragraph, 7, 8 Views panel and
timeline strip, 9, 10 item 4 and 11). Plan 02's R42 is settled here: the
path render settings set arrives.

## Global Constraints

- Older scene files open unchanged: every new field is `#[serde(default)]`,
  no `SCENE_VERSION` bump. A scene without views has an empty path.
- Folder ids persist from this round: `TreeNodeDto::Folder` gains
  `#[serde(default)] id: Option<u64>`; saved ids are kept on load and missing
  ones are assigned above the largest saved id (spec 7.1).
- A view references clouds by `persistent_cloud_id`, folders by folder id and
  classes by palette index. Unknown ids are ignored on apply; clouds not in
  the view keep their live state. Applying a view never moves a cloud
  (transforms are not stored).
- Live view unchanged: fades exist only in the render job and the rendered
  preview. With `fade 1.0`, no colour blend, clip fades 1.0 and class fades
  1.0 the renderer is bit-identical to plan 03.
- Dissolves use a stable per-point threshold: a hash of the point's local
  position bits and the cloud key, the same in every frame and every
  sample (anti-goal: no flicker).
- Interpolation (spec 7.2): eye and target on centripetal Catmull-Rom
  (alpha 0.5) through the keys, re-parametrised by arc length within each
  step; field of view and ortho height lerp; clip-box centre and size lerp,
  yaw on the shortest arc; colours lerp in linear RGB; numbers lerp.
  Projection, clip `keep_inside` and tone map snap at u = 0.5 of the
  step. Mode solid/see-through cross-fades.
- Easing per step (R116): smoothstep `u²(3 − 2u)` when both ends stop
  (first key, last key or a key with a hold), `u²(2 − u)` when only the
  start stops, `1 − (1 − u)²(1 + u)` when only the end stops, linear
  otherwise. Fades use the same eased u.
- Path render settings: a second `RenderSettingsDto`, `render_path`,
  default `samples 16`, `detail 2`; `transparent` is ignored for paths;
  sizes round down to even, at least 2 (spec 4.3).
- Frames: `name_00001.png` onward in the chosen folder; frame `f` (from 0)
  shows time `f / fps`; frame count `floor(total × fps) + 1`. Frame rate
  24, 30 or 60, default 30.
- Video (R113): no new dependency. After the last frame, if
  `ffmpeg -version` succeeds the app runs exactly
  `ffmpeg -y -framerate F -i name_%05d.png -c:v libx264 -pix_fmt yuv420p -crf 18 name.mp4`
  in the output folder with `std::process::Command` on a background thread.
  The PNG sequence is always written and kept; without `ffmpeg`, or when it
  fails, the report says so and shows the same command.
- Undo (spec 9): adding, updating, deleting, renaming and reordering views
  and editing durations, holds and the frame rate push one
  `EditCommand::Views { before, after }` snapshot. Look edits and applying a
  view are not undo steps (R118).
- Copy, exactly: panel title `Views`; buttons `Add view`, `Apply`,
  `Update from current`, `Delete`, `Render path…`; fields `Step`, `Hold`,
  `Frame rate`, label `Total {s} s · {frames} frames`; output section
  `Folder`, `Name`, `Resume`; menu and palette `Render path…`; report
  lines `Rendered {n} frames in {t} s` with `, {k} detail limited by GPU
  memory` and `, {k} timed out waiting for detail` when non-zero, then
  `Saved {name}.mp4` or `ffmpeg not found; make the video with: {command}`
  or `ffmpeg failed ({status}); make the video with: {command}`;
  CLI error `No view named {name}`.
- No new crate dependency. `cirrus-render` stays without `serde` and `image`.
- Windows and macOS: no platform-specific code (`ffmpeg` is found on `PATH`
  by `Command` on both).
- UI follows `docs/design/design-system.md`.
- Each task commit updates `docs/plans/done/round-07/PROGRESS.md` (status, short
  SHA of the previous task per R25). Commit trailer:
  `Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>`.
- Gate: `cargo fmt --all --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace`.
  Tasks 2 and 4 also run `cargo test --workspace -- --ignored`; known
  failures, pre-existing and left as is:
  `real_adapter_upload_at_a_full_gpu_budget_drains`,
  `real_engine_streams_uploads_draws_and_reaches_idle` (R24),
  `performance_popover` (R34) and the 2 Potree fixture tests. Any other
  failure blocks the task.

## Review Focus

- A plan 03 scene (no `views`, `path`, `render_path`, folder ids) opens,
  saves and reopens with the same folders, and folder ids stay stable over a
  second save. Test in Task 1 (`old_scene_opens_and_gains_folder_ids`).
- A view whose cloud was removed, and a cloud added after the view was
  saved: apply ignores the first and leaves the second as it was. Test in
  Task 1 (`apply_view_ignores_unknown_ids_and_keeps_new_clouds`).
- A path whose keys sit on a line or repeat a position (zero-length step,
  coincident Catmull-Rom points): no NaN camera, the camera holds still for
  that step. Test in Task 3 (`coincident_keys_give_finite_cameras`).
- A cancelled path render resumed: existing frames are skipped and a
  truncated last PNG (a cancel mid-write) is redone. Test in Task 4
  (`resume_skips_written_frames_and_redoes_unreadable_ones`).
- `ffmpeg` absent or failing: frames remain, report shows the command, the
  app does not hang. Test in Task 4 (`missing_ffmpeg_reports_the_command`).

---

### Task 1: Views and folder ids in the scene file (sonnet)

**Files:**
- Create: `crates/cirrus-app/src/views.rs` (declare in `lib.rs`)
- Modify: `crates/cirrus-app/src/scene_file.rs` (`SceneFileV1` ~33,
  `TreeNodeDto` ~85 and both `From` impls)
- Modify: `crates/cirrus-app/src/cloud_tree.rs` (`from_roots` ~57)
- Modify: `crates/cirrus-app/src/scene.rs` (`views`, `path` fields; apply of
  `EditCommand::Views` next to `EditCommand::Clip` ~1043)
- Modify: `crates/cirrus-app/src/undo.rs` (`EditCommand::Views`)
- Modify: `crates/cirrus-app/src/diagnostics.rs` (`--view`),
  `crates/cirrus-app/src/app/render_job.rs` (hook applies the view)
- Test: unit tests in `views.rs`, `scene_file.rs`, `cloud_tree.rs`

**Interfaces:**
- Produces:
  ```rust
  // views.rs
  #[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
  pub struct ViewDto {
      pub name: String,
      pub camera: CameraDto,
      pub clouds: Vec<ViewCloudDto>,
      pub scene_clip: Option<ClipDto>,
      pub folders: Vec<(u64, bool)>,          // (folder id, visible)
      pub classes: Vec<ViewClassDto>,
      pub look: LookDto,
      #[serde(default = "default_step")] pub step_s: f32,  // 3.0; into this view, unused on the first
      #[serde(default)] pub hold_s: f32,                   // 0.0
  }
  pub struct ViewCloudDto { pub id: u64, pub visible: bool, pub color: ColorDto,
      pub point_size: f32, pub clip: Option<ClipDto> }
  pub struct ViewClassDto { pub index: u32, pub color: [u8; 3], pub visible: bool }
  #[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
  #[serde(default)]
  pub struct PathDto { pub fps: u32 }       // 24 | 30 | 60, default 30
  #[derive(Clone, Debug, Default, PartialEq)]
  pub struct ViewsState { pub views: Vec<ViewDto>, pub path: PathDto }
  pub fn capture_view(scene: &Scene, look: &LookDto, name: &str) -> ViewDto;
  /// Writes camera, cloud states, scene clip, folder and class visibility and
  /// colours into `scene`; returns the view's look for the caller to adopt.
  pub fn apply_view(scene: &mut Scene, view: &ViewDto) -> LookDto;
  // SceneFileV1
  #[serde(default)] pub views: Vec<ViewDto>,
  #[serde(default)] pub path: Option<PathDto>,
  #[serde(default)] pub render_path: Option<RenderSettingsDto>,   // R42
  // TreeNodeDto::Folder
  #[serde(default)] id: Option<u64>,
  // Scene
  pub views: ViewsState,
  // undo.rs
  EditCommand::Views { before: ViewsState, after: ViewsState },
  // diagnostics.rs LaunchOptions
  #[arg(long, requires = "render")] pub view: Option<String>,
  ```
- `CloudTree::from_roots` keeps `Some(id)` folder ids and numbers `None`
  ones from `max(saved) + 1`; `next_id` ends above every id.
- `render_path` defaults to `RenderSettingsDto { samples: 16, ..Default }`
  in the app (`self.render_path`), saved like `render_still`.
- `--render --view <name>`: `apply_view` before the still; unknown name →
  stderr `No view named {name}`, exit 1.

- [ ] **Step 1: Write the failing tests**
  - `old_scene_opens_and_gains_folder_ids` (scene_file.rs): a plan 03 JSON
    with two folders and no `id`, `views`, `path`, `render_path` → loads;
    folder ids distinct; save → reload → same ids; `views` empty,
    `render_path` `None`.
  - `folder_ids_survive_and_fill_gaps` (cloud_tree.rs): roots with ids
    `Some(7)`, `None`, `Some(2)` → `7`, `8`, `2`; next new folder gets `9`.
  - `scene_round_trips_views_and_path`: two views (one with a clip, a
    uniform colour and a class hidden), `fps 60`, `render_path` with
    `samples 24` → save, load → equal.
  - `apply_view_ignores_unknown_ids_and_keeps_new_clouds` (views.rs):
    capture with clouds A, B; remove B, add C with a red uniform colour,
    change A's point size → apply → A restored, C unchanged, no panic.
  - `capture_then_apply_restores_folders_classes_and_scene_clip`.
  - `views_edit_undoes_and_redoes`: push `EditCommand::Views` adding a
    view → undo → `scene.views.views` empty → redo → one view.
- [ ] **Step 2: Run** `cargo test -p cirrus-app folder_ids old_scene_opens scene_round_trips_views apply_view capture_then_apply views_edit` — expected FAIL.
- [ ] **Step 3: Implement** per Interfaces; DTO conversions reuse
  `CameraDto`, `ClipDto`, `ColorDto` and their existing `From` impls.
- [ ] **Step 4: Run** the gate — expected PASS.
- [ ] **Step 5: Commit** `feat: save views and folder ids in the scene`.

### Task 2: Dissolve, colour blend, clip and class fades in the renderer (opus — GPU)

**Files:**
- Modify: `crates/cirrus-render/src/types.rs` (`CloudView` ~156,
  `ClipBox` ~58, `ClassStyle` ~147)
- Modify: `crates/cirrus-render/src/points.wgsl` (vertex colour ~158,
  `clip_shade` ~212), `crates/cirrus-render/src/gpu.rs` (per-cloud uniforms,
  palette upload)
- Modify: every `CloudView { .. }`, `ClipBox { .. }`, `ClassStyle { .. }`
  literal in the workspace (add the neutral values)
- Test: unit tests in `types.rs`; `crates/cirrus-render/tests/quality_gpu.rs`

**Interfaces:**
- Produces:
  ```rust
  // CloudView
  /// Share of points drawn, 0..=1; a point draws when its hash < fade.
  pub fade: f32,                                  // 1.0 in the live view
  /// Previous colour mode and the weight of `color` against it, 0..=1.
  pub color_from: Option<(ColorMode, f32)>,       // None in the live view
  // ClipBox
  /// How strongly the box clips, 0..=1: an outside point is removed when
  /// its hash < fade. Only read while `active`.
  pub fade: f32,                                  // 1.0
  // ClassStyle
  /// Share of the class's points drawn when `visible`, 0..=1.
  pub fade: f32,                                  // 1.0
  ```
- Hash (WGSL, also the vertex stage of the G-buffer and see-through
  passes): PCG over `bitcast<u32>` of the point's local position x, y, z
  and the low 32 bits of the cloud key, mapped to `[0, 1)`. Neutral values
  skip nothing, so the live view is bit-identical.
- Colour blend: compute the colour for `color_from.0` and for `color`,
  mix by the weight. Uniform colours mix in linear RGB.

- [ ] **Step 1: Write the failing tests**
  - `neutral_fades_are_the_default` (types.rs): `CloudView`, `ClipBox`,
    `ClassStyle` constructors used by the app (`Scene::cloud_views`,
    `ClassTable` styles) give `fade 1.0` and `color_from None`.
  - `real_adapter_neutral_fades_match_plan_03` (`#[ignore]`): Daylight-like
    look, neutral fades → bytes identical to a render with the neutral
    values written explicitly (guards the hash path).
  - `real_adapter_cloud_fade_dissolves_stably` (`#[ignore]`): a dense plane,
    `fade 0.5` → covered pixels 35–65 % of `fade 1.0`'s; two renders with
    `fade 0.5` → identical bytes; `fade 0.4` covers a subset of `fade 0.6`'s
    pixels.
  - `real_adapter_clip_fade_removes_outside_points` (`#[ignore]`):
    keep-inside box over half the plane, `fade 0` → outside pixels drawn;
    `fade 1` → outside empty; `fade 0.5` → between.
  - `real_adapter_class_fade_and_colour_blend` (`#[ignore]`): class 2 with
    `fade 0` hides it; Uniform red → Uniform blue with weight 0.5 renders
    the linear-RGB midpoint within 2/255.
- [ ] **Step 2: Run** `cargo test -p cirrus-render neutral_fades` — expected FAIL.
- [ ] **Step 3: Implement** per Interfaces.
- [ ] **Step 4: Run** the gate, then `cargo test --workspace -- --ignored`
  (known failures only) — expected PASS. Real-app check (AGENTS.md §7):
  `cargo run -p cirrus-app -- --open .shots/wave.octree --screenshot .shots/r04-live.png`
  looks as before; record in `PROGRESS.md` if owed.
- [ ] **Step 5: Commit** `feat: fade clouds, classes, clip boxes and colours in renders`.

### Task 3: Path interpolation (opus — interpolation math)

**Files:**
- Create: `crates/cirrus-app/src/path.rs` (declare in `lib.rs`)
- Modify: `crates/cirrus-app/src/app.rs` (`auto_inputs` ~1999 becomes
  `auto_inputs_for(&self, camera: &Camera)`; `auto_inputs()` calls it with
  the scene camera)
- Test: unit tests in `path.rs`

**Interfaces:**
- Consumes: Task 1 `ViewDto`, `PathDto`; Task 2 fade fields;
  `LookDto::resolve`, `auto_shadow_area`.
- Produces:
  ```rust
  pub struct Timeline { /* key start times, holds, step durations, total */ }
  impl Timeline {
      pub fn new(views: &[ViewDto]) -> Self;
      pub fn total(&self) -> f64;                    // Σ holds + Σ step_s (views 1..)
      pub fn frames(&self, fps: u32) -> u32;         // floor(total × fps) + 1
      pub fn key_times(&self) -> Vec<f64>;           // start of each key's hold
      /// (step index into views[i]→views[i+1], eased u) or the held key.
      pub fn at(&self, t: f64) -> Moment;
  }
  pub enum Moment { Hold(usize), Step { from: usize, u: f64 } }
  pub fn ease(u: f64, stop_start: bool, stop_end: bool) -> f64;   // R116
  /// Centripetal Catmull-Rom (alpha 0.5) between p[1] and p[2]; duplicated
  /// end keys at the path ends; coincident points fall back to a lerp.
  pub fn catmull_rom(p: [DVec3; 4], s: f64) -> DVec3;
  pub fn srgb_lerp(a: [f32; 3], b: [f32; 3], u: f32) -> [f32; 3];  // via linear
  pub fn yaw_lerp(a: f64, b: f64, u: f64) -> f64;                  // shortest arc
  pub fn lerp_look(a: &Look, b: &Look, u: f32) -> Look;  // mode/tone map snap at 0.5
  pub struct FrameState {
      pub camera: Camera,
      pub clouds: Vec<CloudView>,          // from the live views, fades set
      pub classes: Vec<ClassStyle>,
      pub look: Look,
      /// Mode cross-fade: the other mode's look and its weight, 0..1.
      pub cross: Option<(Look, f32)>,
  }
  pub struct PathFrames { /* timeline, per-key resolved looks, arc tables */ }
  impl PathFrames {
      /// Resolves each key's look with `auto_inputs_for(key camera)`; Auto
      /// shadow area becomes the max over keys (R114).
      pub fn new(views: &[ViewDto], scene: &Scene, auto: impl Fn(&Camera) -> AutoInputs) -> Self;
      pub fn state(&self, t: f64, scene: &Scene) -> FrameState;
  }
  ```
- Camera: spline eye (`Camera::origin`) and target; arc length per step from
  64 chord samples of the eye curve (target curve when the eye step is
  shorter than 1e-9; constant when both are); eased u maps to arc fraction;
  yaw, pitch, distance from eye − target; field of view and ortho height
  lerp; projection snaps.
- Visibility per cloud (cloud flag and folder) at both keys: both shown →
  `fade 1`; shown → hidden `fade 1 − u`; hidden → shown `fade u`; the
  cloud stays `visible` for the whole step. Same for classes and for clip
  `active` (clip `fade` = clipping strength); colour mode change →
  `color_from Some((from, u))`.
- Look: each key resolved to `Look`, then `lerp_look`; when modes differ,
  `look` carries the from-mode and `cross` the to-mode with weight `u`.

- [ ] **Step 1: Write the failing tests**
  - `timeline_counts_holds_and_steps`: views with `hold_s` 1, 0, 2 and
    `step_s` (unused), 2, 3 → `total 8`, `frames(30) == 241`,
    `key_times == [0, 3, 6]`; `at(0.5) == Hold(0)`; `at(7) == Hold(2)`.
  - `ease_stops_where_asked`: each variant at 0 → 0 and 1 → 1; derivative
    by finite difference ≈ 0 at a stopping end, ≈ 1 at a moving end.
  - `catmull_rom_passes_through_keys_and_is_centripetal`: s 0 → p1, s 1 →
    p2; on four collinear uneven points the curve stays on the line and
    has no loop (monotone along it).
  - `coincident_keys_give_finite_cameras`: two identical views and a third
    → every frame's camera fields finite; the first step's camera constant.
  - `speed_is_constant_inside_a_moving_step`: three keys, no holds, middle
    step sampled at 30 fps → eye travel per frame varies < 5 % over
    `u ∈ [0.2, 0.8]` of a linear (non-stopping) step.
  - `yaw_takes_the_shortest_arc`: 350° → 10° at 0.5 → 0° (mod 360).
  - `srgb_lerp_is_linear`: black → white at 0.5 → ≈ 0.735 sRGB.
  - `fades_follow_visibility`: cloud hidden at key 1 → `fade 1 − u`,
    `visible` true; same for a folder-hidden cloud, a hidden class and a
    clip switched on (`fade u`).
  - `snaps_happen_at_the_midpoint`: perspective → orthographic at u 0.49 /
    0.51; keep-inside flips; tone map flips.
  - `mode_change_cross_fades`: solid → see-through, u 0.25 → `look.mode`
    solid, `cross == Some((see-through look, 0.25))`.
  - `auto_shadow_area_is_fixed_for_the_path`: two keys with different Auto
    areas → every frame's `look.shadow_area` equals the larger.
- [ ] **Step 2: Run** `cargo test -p cirrus-app path::` — expected FAIL.
- [ ] **Step 3: Implement** per Interfaces.
- [ ] **Step 4: Run** the gate — expected PASS.
- [ ] **Step 5: Commit** `feat: interpolate views along a camera path`.

### Task 4: Path render, resume and ffmpeg (sonnet)

**Files:**
- Create: `crates/cirrus-app/src/app/path_job.rs` (declare in `app.rs`)
- Modify: `crates/cirrus-app/src/app/render_job.rs` (share the progress
  modal; `report_line` untouched), `crates/cirrus-app/src/app/panels.rs`
  (modal status for a path run), `crates/cirrus-app/src/app.rs` (poll)
- Test: unit tests in `path_job.rs`; `crates/cirrus-app/tests` GPU harness
  test (`#[ignore]`)

**Interfaces:**
- Consumes: Task 3 `PathFrames`, `FrameState`, `Timeline::frames`; plan 01
  `StillJob`, `JobReport`, `check_output_size`.
- Produces:
  ```rust
  pub(super) struct PathRun { /* frames, current StillJob(s), folder, name, report */ }
  pub(crate) fn frame_path(folder: &Path, name: &str, frame: u32) -> PathBuf; // name_{frame+1:05}.png
  /// Frames still to render: all, or with `resume` those whose PNG is
  /// missing or does not decode.
  pub(crate) fn pending_frames(folder: &Path, name: &str, frames: u32, resume: bool) -> Vec<u32>;
  pub(crate) fn even_size(size: [u32; 2]) -> [u32; 2];      // down to even, min 2
  /// Mixes two finished RGBA8 sRGB images in linear RGB, `b` by weight `w`.
  pub(crate) fn mix_images(a: &[u8], b: &[u8], w: f32) -> Vec<u8>;
  pub(crate) fn ffmpeg_args(fps: u32, name: &str) -> Vec<String>;
  pub(crate) enum Video { Saved(PathBuf), Missing(String), Failed(String, String) }
  /// `ffmpeg -version`, then the encode in `folder`; run on a thread.
  pub(crate) fn make_video(program: &str, folder: &Path, fps: u32, name: &str) -> Video;
  pub(crate) fn path_report(frames: u32, total: Duration, reports: &[JobReport], video: &Video) -> String;
  impl CirrusApp { pub(super) fn start_path_render(&mut self, folder: PathBuf, name: String, resume: bool); }
  ```
- Each pending frame: set the frame's class styles, build a `StillJob` from
  `FrameState` (camera framed like a still, `render_path.still(..)` with
  `transparent false` and `even_size`), step it to `Done`, write the PNG.
  With `cross`, a second `StillJob` with the cross look; `mix_images`
  (R115). After the last frame, restore class styles and budget like
  `poll_render`, start `make_video("ffmpeg", ..)` on `std::thread`, poll its
  `JoinHandle` per frame, then set the status line to `path_report(..)`.
  Per-frame waits go to `name_report.txt` in the folder (one line per
  frame: index, load wait, timed out, budget limited).
- Cancel stops at the next sample; written frames stay.

- [ ] **Step 1: Write the failing tests**
  - `frame_paths_are_one_based_and_padded`: frame 0 → `name_00001.png`.
  - `resume_skips_written_frames_and_redoes_unreadable_ones`: temp folder
    with valid PNGs for frames 0, 1, a 10-byte `name_00003.png` → resume over
    5 frames → `[2, 3, 4]`; without resume → `[0, 1, 2, 3, 4]`.
  - `even_size_rounds_down`: `[1921, 1081] → [1920, 1080]`, `[1, 1] → [2, 2]`.
  - `mix_images_blends_in_linear`: black and white at 0.5 → 188 (±1);
    weight 0 → `a`, weight 1 → `b`; alpha 255.
  - `ffmpeg_args_match_the_spec`: `ffmpeg_args(30, "walk")` →
    `-y -framerate 30 -i walk_%05d.png -c:v libx264 -pix_fmt yuv420p -crf 18 walk.mp4`.
  - `missing_ffmpeg_reports_the_command`: `make_video("cirrus-no-such-ffmpeg", ..)`
    → `Video::Missing(command)`; `path_report` ends with
    `ffmpeg not found; make the video with: ffmpeg -y -framerate 30 …`.
  - `path_report_names_limits`: 3 reports, one budget limited, one timed out
    → `Rendered 3 frames in 4.0 s, 1 detail limited by GPU memory, 1 timed out waiting for detail. …`.
  - `real_adapter_path_renders_frames` (`#[ignore]`, harness with a real
    engine like R61): two views 0.1 s apart at 30 fps, 2 samples, 64 × 64 →
    4 PNGs; a second run with resume renders none.
- [ ] **Step 2: Run** `cargo test -p cirrus-app path_job::` — expected FAIL.
- [ ] **Step 3: Implement** per Interfaces.
- [ ] **Step 4: Run** the gate, then `cargo test --workspace -- --ignored`
  (known failures only) — expected PASS.
- [ ] **Step 5: Commit** `feat: render a camera path to frames and video`.

### Task 5: Views panel and Render path… (sonnet)

**Files:**
- Create: `crates/cirrus-app/src/app/views_panel.rs`
- Modify: `crates/cirrus-app/src/app/dock.rs` (`Panel::Views` ~21, shown
  with `Panel::Look` while `Tool::Render` ~393, `Panel::MENU`)
- Modify: `crates/cirrus-app/src/commands.rs` (`Command::RenderPath` next to
  `RenderStill`, File menu, palette), `crates/cirrus-app/src/app/menu_model.rs`
- Modify: `crates/cirrus-app/src/app/look_panel.rs` only to share the Output
  rows (size, samples, detail, budget, shadow map) for `render_path`
- Test: harness tests in `views_panel.rs`; `commands.rs` menu tests;
  `ui_snapshots`

**Interfaces:**
- Consumes: Task 1 `capture_view`, `apply_view`, `ViewsState`,
  `EditCommand::Views`; Task 3 `Timeline`; Task 4 `start_path_render`.
- Produces: `Panel::Views`; `Command::RenderPath` (opens the Render tool
  and scrolls the Views panel to its path output section; disabled with
  fewer than one view or while a job runs).
- Panel rows: list of views (name editable inline; `Apply`,
  `Update from current`, `Delete`; drag to reorder with egui's dnd), `Add
  view` (name `View {n}`), selected view's `Step` (0.1 to 600 s, hidden for
  the first) and `Hold` (0 to 600 s), `Frame rate` (24, 30, 60),
  `Total {s} s · {frames} frames`, then the path output section: shared
  Output rows over `render_path`, `Folder` (folder picker, default the
  scene's folder), `Name` (default `path`), `Resume`, `Render path…`.
  Every list or timing change pushes one `EditCommand::Views` (a drag or a
  slider drag is one step).

- [ ] **Step 1: Write the failing tests**
  - `add_apply_update_delete_views` (harness): `Add view` → `View 1`; orbit;
    `Apply` → camera restored; `Update from current` → view holds new
    camera; `Delete` → empty; undo → back.
  - `step_and_hold_edit_the_selected_view`: set `Step 2`, `Hold 1` on view 2
    → `Total 3.0 s · 91 frames` at 30 fps; one undo step per edit.
  - `render_path_needs_a_view`: no views → `Render path…` disabled in the
    panel and the File menu; palette finds `Render path…`.
  - Menu tests: File menu lists `Render path…` after `Render still…`.
- [ ] **Step 2: Run** `cargo test -p cirrus-app add_apply_update step_and_hold render_path_needs` — expected FAIL.
- [ ] **Step 3: Implement** per Interfaces; follow the design system.
- [ ] **Step 4: Run** the gate; record a new `snapshot_views_panel`
  (`UPDATE_SNAPSHOTS=1 cargo test -p cirrus-app --test ui_snapshots -- --ignored snapshot_views_panel`).
- [ ] **Step 5: Commit** `feat: add the Views panel and Render path`.

### Task 6: Timeline strip, scrubbed preview, docs and round close (sonnet)

**Files:**
- Create: `crates/cirrus-app/src/app/timeline.rs`
- Modify: `crates/cirrus-app/src/app.rs` (preview call ~2991: pass the
  scrubbed `FrameState`), `crates/cirrus-app/src/app/preview.rs`
  (`PreviewKey` gains the scrub time), `crates/cirrus-app/src/viewport.rs`
  (cloud views and look from the `FrameState` while scrubbed)
- Modify: `docs/site/src/tools/render.md` (Views, path, timeline, resume,
  ffmpeg with the exact command), `docs/site/src/files.md` (views, path,
  `render_path`, folder ids)
- Modify: `docs/plans/done/round-07/PROGRESS.md` (round 07 complete)
- Test: harness tests in `timeline.rs`; unit test in `preview.rs`

**Interfaces:**
- Consumes: Task 3 `Timeline`, `PathFrames::state`, `FrameState`; Task 2
  fades.
- Produces:
  ```rust
  pub struct TimelineState { pub time: Option<f64>, pub playing: bool, pub looping: bool }
  // preview.rs
  pub type PreviewKey = (Camera, [u32; 2], Look, Option<u64>);  // scrub time bits
  ```
- Strip (only while `Tool::Render` and at least one view): time ruler in
  seconds, a marker per key at `key_times`, playhead, play/pause and loop
  buttons. Scrub or play sets `time`; the preview then draws
  `FrameState` (camera written into `scene.camera`, cloud views, class
  styles and look to the preview only). A mode cross-fade previews the
  nearer mode (R117). Any camera interaction sets `time = None` and
  restores class styles (R119). Dragging marker `i > 0` sets
  `views[i].step_s` (≥ 0.1 s) as one `EditCommand::Views`. Playing
  advances `time` by frame dt and wraps when `looping`.

- [ ] **Step 1: Write the failing tests**
  - `scrubbing_applies_the_path_state` (harness): two views with different
    cameras and a hidden cloud in view 2 → scrub to the step's middle →
    `scene.camera` between them, preview cloud `fade` in (0, 1), the live
    `scene` cloud still visible.
  - `dragging_a_marker_sets_the_step_before_it`: drag marker 1 by +1 s →
    `step_s` + 1; one undo step.
  - `orbit_detaches_the_playhead`: scrubbed, then orbit → `time None`.
  - `preview_restarts_when_the_scrub_time_changes` (preview.rs).
- [ ] **Step 2: Run** `cargo test -p cirrus-app scrubbing_applies dragging_a_marker orbit_detaches preview_restarts` — expected FAIL.
- [ ] **Step 3: Implement** per Interfaces; follow the design system.
- [ ] **Step 4: Run** the gate; re-record UI snapshots that change; then
  `cargo test --workspace -- --ignored` (known failures only).
- [ ] **Step 5: Real-app check** (AGENTS.md §7, spec 11): with two views
  saved in `.shots/path.cirrus-scene`,
  `cargo run -p cirrus-app -- --open-scene .shots/path.cirrus-scene --render .shots/r04-view.png --view "View 2"`
  → exit 0, the view's camera and look; then
  `cargo run -p cirrus-app -- --open-scene .shots/path.cirrus-scene --tool render --screenshot .shots/r04-timeline.png`
  shows the Views panel and the strip. A GUI path render of 2 s at 30 fps
  with and without `ffmpeg` on `PATH`. This machine has no connected
  desktop (exit 2 per AGENTS.md §7): record what ran and what the owner
  owes in `PROGRESS.md`.
- [ ] **Step 6: Docs** `tools/render.md`, `files.md` as listed.
- [ ] **Step 7: PROGRESS** mark plan 04 complete and add `Round 07
  complete.` under the title; owner acceptance (spec 11: church renders,
  10-second path without flicker, timings on the Mac and an integrated-GPU
  Windows machine) listed as owed.
- [ ] **Step 8: Commit** `feat: scrub the camera path on a timeline`.
