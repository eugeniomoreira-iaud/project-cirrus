# Plan 02 — Looks and presets

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** A Render tool on the rail opens a Look panel that edits every plan 01
look parameter with Auto toggles, applies built-in and saved presets, shows the
look as a rendered preview in the viewport with a frame guide, stores the look
and the still render settings in the scene file, and starts still renders.

**Architecture:** `cirrus-render`'s `Look` stays a plain struct (R10).
`cirrus-app` gains `looks.rs`: a serde `LookDto` in which `None` means Auto,
`resolve()` that turns it into a `Look` from the current view, the built-in
presets, `RenderSettingsDto`, and `looks.json` for saved presets. The scene
file stores `look` and `render_still`. The engine gains a preview finish that
writes the quality output without readback into a texture the viewport
registers with egui in place of the live colour target; the app accumulates
one sample per frame while the Render tool is open and restarts when the
camera or the resolved look changes. A frame guide masks the viewport outside
the output aspect, and stills are framed to match it.

**Tech Stack:** Rust, wgpu 27.0.1, WGSL, egui/eframe 0.33.3, serde/serde_json,
egui_kittest 0.33.

**Spec:** [render-and-camera-path.md](../../../specs/done/round-07/render-and-camera-path.md)
(sections 5, 6, 8, 9 and 10 item 2). Plan 01 rulings R10, R12, R13 and R16 are
superseded here where they say "plan 02".

## Global Constraints

- The live view is unchanged when the Render tool is closed: no new per-frame
  work and no quality allocation. Leaving the tool calls `release_quality`.
- Look ranges are `Look::validate`'s (plan 01). A resolved Auto value is
  clamped into its range before validation.
- Auto is `None` in `LookDto`: `opacity` (see-through), `focus_distance`,
  `aperture` (R40). Light, shadow and occlusion parameters are plan 03 and are
  not added here.
- Render settings never interpolate and are not part of the look: size,
  samples 1..=1024 (still default 64), detail 1..=4 (default 2), point budget
  (`None` = Auto, `Tier::max_budget(memory)`), load timeout seconds (default
  120), transparent background.
- Preview: viewport size, detail 1, live point budget; one sample per frame
  while camera or look changes, then accumulate up to 64 samples.
- Built-in preset names, in this order: `Draft`, `Daylight`, `Illustration`,
  `Studio white`, `X-ray`, `X-ray white`, `Cinematic`, `Classic`. Built-ins
  cannot be changed.
- `looks.json` sits in `dev_log::data_dir()`, `{"version": 1, "presets":
  [{"name", "look"}]}`. An unreadable or unparsable file is renamed to
  `looks.json.bad` (replacing an older `.bad`), reported once in the status
  line as `Saved looks reset: {reason}`, and never overwritten before the
  rename succeeds.
- Scene file: new `#[serde(default)]` fields `look: Option<LookDto>` and
  `render_still: Option<RenderSettingsDto>`; no `SCENE_VERSION` bump. Look
  edits are not undoable; they mark the scene dirty like EDL edits.
- `--render` uses the scene's `render_still` or 1920 × 1080, 16 samples,
  detail 1, Auto budget; and the scene's look, or `Draft` when it has none.
- Copy, exactly: rail tooltip and palette `Render`; panel title `Look`;
  buttons `Save as…`, `Duplicate`, `Rename`, `Delete`, `Render still…`;
  section headers `Points`, `See-through`, `EDL`, `Edges`, `Depth of field`,
  `Fog`, `Image`, `Output`; Auto toggle label `Auto`.
- No new crate dependency. `cirrus-render` stays without `serde` and `image`.
- Windows and macOS: no platform-specific code.
- Do not touch `clip_tool.rs`, `undo.rs` or round 06 code beyond the match
  arms a new `Tool`/`Panel` variant forces.
- Each task commit updates `docs/plans/done/round-07/PROGRESS.md` (status, short
  SHA of the previous task per R25).
- Gate: `cargo fmt --all --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace`.
  Task 4 also runs `cargo test -p cirrus-render -- --ignored`.

## Review Focus

- A `looks.json` written by a newer Cirrus (`version: 2`) or truncated: kept
  aside as `.bad`, built-ins still listed, saving works afterwards. Test in
  Task 3.
- An old scene file without `look`: opens with the default look (`Classic`
  values), and saving then reopening keeps whatever was edited. Test in Task 2.
- A saved preset named like a built-in (`Draft`): refused with
  `A built-in look has that name`. Test in Task 3.
- Resizing the window while the preview accumulates: targets follow the
  viewport and accumulation restarts, no stretched image. Test in Task 6
  (`PreviewState` restarts on viewport change).
- Output aspect wider than the viewport: the still shows exactly the guide's
  area, not more. Test in Task 6 (`frame_camera`).

---

### Task 1: LookDto, Auto values, render settings and built-in presets

**Files:**
- Create: `crates/cirrus-app/src/looks.rs` (declare in `main.rs`/`lib.rs`
  next to `scene_file`)
- Test: unit tests in `looks.rs`

**Interfaces:**
- Produces:
  ```rust
  #[derive(serde::Serialize, serde::Deserialize, Clone, Debug, PartialEq)]
  #[serde(rename_all = "snake_case")]
  pub enum LookModeDto { Solid, SeeThrough }
  #[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Debug, PartialEq)]
  #[serde(rename_all = "snake_case")]
  pub enum ToneMapDto { Filmic, None }
  /// Every `Look` field, same names; `opacity`, `focus_distance` and
  /// `aperture` are `Option<f32>` where `None` is Auto. `#[serde(default)]`
  /// on the struct so missing fields take `LookDto::default()`.
  pub struct LookDto { ... }
  impl Default for LookDto        // = classic(): Look::default() values, opacity None, aperture Some(0.0)
  pub struct AutoInputs { pub target_distance: f32, pub visible_points: u64,
                          pub viewport: [u32; 2] }
  impl LookDto {
      pub fn resolve(&self, auto: &AutoInputs) -> Look;
      pub fn from_look(look: &Look) -> LookDto;   // no Auto
  }
  pub fn auto_opacity(point_size: f32, auto: &AutoInputs) -> f32;
  pub fn auto_aperture(auto: &AutoInputs) -> f32;   // 0.02 × target distance
  pub struct BuiltIn { pub name: &'static str, pub look: fn(background: [f32; 3]) -> LookDto }
  pub const BUILT_INS: [BuiltIn; 8];
  #[derive(serde::Serialize, serde::Deserialize, Clone, Debug, PartialEq)]
  #[serde(default)]
  pub struct RenderSettingsDto { pub size: [u32; 2], pub samples: u32, pub detail: u32,
      pub point_budget: Option<u64>, pub load_timeout_s: u32, pub transparent: bool }
  impl Default for RenderSettingsDto  // 1920×1080, 64, 2, None, 120, false
  impl RenderSettingsDto { pub fn still(&self, auto_budget: u64) -> StillSettings;
                           pub fn validate(&self) -> Result<(), String>; }
  ```
- Auto opacity rule (spec 6.2; ponytail, R38): overlap
  `n = max(1, visible_points · π · (point_size / 2)² / (w · h))`, opacity
  `1 − 0.5^(1/n)` (a wall of `n` layers reaches 0.5 coverage), clamped to
  0.005..=1. Auto focus is `target_distance`.
- Built-in looks (`background` is the live `theme::viewport_clear()` for
  Draft and Classic, `[0.02; 3]` dark, `[1.0; 3]` white otherwise):
  Draft and Classic = default (EDL on, tone map None); Daylight = solid,
  Filmic, EDL off, dark; Illustration = Daylight + edge strength 1,
  thickness 1, colour black, sensitivity 0.5, white; Studio white = Daylight
  on white; X-ray = see-through, opacity Auto, density 1, Filmic, dark;
  X-ray white = X-ray on white; Cinematic = Daylight + aperture Auto,
  focus Auto. Plan 03 adds light to Daylight, Illustration, Studio white and
  Cinematic.

- [ ] **Step 1: Write the failing tests**
  - `auto_opacity_gives_half_coverage_for_n_layers`: inputs with
    `visible_points` such that `n == 4.0` → `1 − (1 − a)^4 ≈ 0.5` (1e-4);
    `visible_points: 0` → `0.5`; huge `visible_points` → `0.005`.
  - `resolve_fills_auto_values`: X-ray built-in with
    `target_distance: 50.0` → `mode SeeThrough`, `opacity == auto_opacity(..)`;
    Cinematic → `focus_distance == Some(50.0)`, `aperture == 1.0`;
    `resolve(..).validate()` is `Ok` for every built-in.
  - `look_dto_round_trips_and_fills_missing_fields`: `serde_json` of every
    built-in round-trips; `{"point_size": 2.0}` parses to default with
    `point_size 2.0`; `opacity: null` stays Auto.
  - `built_in_names_are_in_spec_order`: names equal the constraint list.
  - `render_settings_default_and_validate`: default → `still(5_000_000)` has
    `size [1920, 1080]`, `samples 64`, `detail 2`, budget 5 000 000,
    `load_timeout 120 s`; `samples: 0` and `detail: 5` are `Err`.
- [ ] **Step 2: Run** `cargo test -p cirrus-app looks::` — expected FAIL (no module).
- [ ] **Step 3: Implement** per Interfaces. `resolve` clamps Auto values into
  `Look::validate`'s ranges.
- [ ] **Step 4: Run** the gate — expected PASS.
- [ ] **Step 5: Commit** `feat: add looks with Auto values and built-in presets`.

### Task 2: Looks and still settings in the scene file and the `--render` hook

**Files:**
- Modify: `crates/cirrus-app/src/scene_file.rs` (`SceneFileV1` ~31,
  `validate` ~309, `snapshot` ~743, round-trip tests ~1372)
- Modify: `crates/cirrus-app/src/app.rs` (fields next to `edl` ~262, default
  ~519, `snapshot` call ~2058, scene load ~2211, dirty check ~2983)
- Modify: `crates/cirrus-app/src/app/render_job.rs` (hook look and settings
  ~85-104), `crates/cirrus-app/src/app/render_dialog.rs` (`render_picked` uses
  the app's look and settings)
- Test: `scene_file.rs` unit tests, `crates/cirrus-app/tests/scene_roundtrip.rs`

**Interfaces:**
- Consumes: Task 1 `LookDto`, `RenderSettingsDto`, `AutoInputs`, `BUILT_INS`.
- Produces:
  ```rust
  // SceneFileV1
  #[serde(default)] pub look: Option<LookDto>,
  #[serde(default)] pub render_still: Option<RenderSettingsDto>,
  // snapshot gains two parameters
  pub fn snapshot(scene: &Scene, clouds: &[CloudDto], edl: EdlSettings,
                  look: &LookDto, render_still: &RenderSettingsDto) -> SceneFileV1;
  // CirrusApp
  pub(crate) look: LookDto,                 // default LookDto::default()
  pub(crate) render_still: RenderSettingsDto,
  pub(crate) look_from_file: bool,          // false when the scene had no look
  impl CirrusApp { pub(crate) fn auto_inputs(&self) -> AutoInputs; }
  ```
- `snapshot` always writes `Some(..)` for both. Load sets `look` to the
  file's or `LookDto::default()` and `look_from_file` accordingly.
- `validate` refuses a stored look whose `resolve` with any finite
  `AutoInputs` fails `Look::validate`, and an invalid `render_still`, with
  the existing error style.
- Hook: settings from `render_still` with `samples 16, detail 1` only when the
  scene had none (`RenderSettingsDto { samples: 16, detail: 1, size:
  [1920, 1080], ..default }`); look `self.look` when `look_from_file`, else
  `Draft`. Point budget Auto = `performance.tier().max_budget(memory)`.

- [ ] **Step 1: Write the failing tests**
  - `look_and_render_still_round_trip` (scene_file.rs): snapshot with the
    Illustration look and `RenderSettingsDto { size: [3840, 2160], samples:
    256, ..default }` → JSON → load → equal.
  - `older_scene_opens_with_default_look`: a version-4 JSON without the
    fields → `look == None`, `render_still == None`; app load →
    `look == LookDto::default()`, `look_from_file == false`.
  - `invalid_look_is_refused`: `point_size: 99.0` → `validate` `Err`.
  - Extend `scene_roundtrip.rs` save/open test to carry a See-through look.
- [ ] **Step 2: Run** `cargo test -p cirrus-app look_and_render_still older_scene invalid_look` — expected FAIL.
- [ ] **Step 3: Implement** per Interfaces; every other `snapshot` caller passes the app's values (tests pass defaults).
- [ ] **Step 4: Run** the gate — expected PASS. Real-app check:
  `cargo run -p cirrus-app -- --open .shots/wave.octree --render .shots/r02.png`
  exits 0 and writes a 1920 × 1080 PNG.
- [ ] **Step 5: Commit** `feat: store the look and still settings in the scene`.

### Task 3: Saved presets in `looks.json`

**Files:**
- Modify: `crates/cirrus-app/src/looks.rs`
- Modify: `crates/cirrus-app/src/app.rs` (load once next to `load_layout`
  ~650, report via the same status message path)
- Test: unit tests in `looks.rs`

**Interfaces:**
- Consumes: Task 1.
- Produces:
  ```rust
  #[derive(serde::Serialize, serde::Deserialize, Clone, Debug, PartialEq)]
  pub struct SavedLook { pub name: String, pub look: LookDto }
  #[derive(Default)]
  pub struct SavedLooks { pub presets: Vec<SavedLook>, path: Option<PathBuf> }
  impl SavedLooks {
      /// NotFound → empty. Unreadable / unparsable / version != 1 → rename
      /// to `looks.json.bad`, empty, `Some("Saved looks reset: {reason}")`.
      /// If the rename fails, `path` stays None (never overwritten).
      pub fn load(path: Option<PathBuf>) -> (SavedLooks, Option<String>);
      /// Insert or overwrite by name (exact match), then write.
      pub fn save(&mut self, name: &str, look: LookDto) -> Result<(), String>;
      pub fn rename(&mut self, from: &str, to: &str) -> Result<(), String>;
      pub fn delete(&mut self, name: &str) -> Result<(), String>;
  }
  pub fn looks_path() -> Option<PathBuf>;  // dev_log::data_dir()?.join("looks.json")
  ```
- Names are trimmed; empty → `Name the look`; a built-in name →
  `A built-in look has that name`; `rename` onto another saved name →
  `A saved look has that name`. Writes are atomic (temp file plus rename, as
  `scene_file::save_atomic`). `path: None` → in-memory only, write is `Ok`.

- [ ] **Step 1: Write the failing tests** (temp dir)
  - `saved_looks_round_trip`: save `Mine`, load again → one preset equal.
  - `save_overwrites_by_name_and_rename_delete_work`.
  - `built_in_and_empty_names_are_refused`: `Draft`, `"  "`.
  - `unreadable_file_is_kept_aside_once`: write `{"version": 2}` → load →
    empty, message starts `Saved looks reset:`, `looks.json.bad` holds the old
    bytes, `looks.json` absent; save then writes a fresh file; load again →
    no message. Same with truncated JSON.
- [ ] **Step 2: Run** `cargo test -p cirrus-app looks::` — expected FAIL.
- [ ] **Step 3: Implement** per Interfaces; app field `saved_looks: SavedLooks`, message into the status line once.
- [ ] **Step 4: Run** the gate — expected PASS.
- [ ] **Step 5: Commit** `feat: save looks as presets in looks.json`.

### Task 4: Engine preview output

**Files:**
- Modify: `crates/cirrus-render/src/quality/renderer.rs` (`output` usage ~268,
  split `finish` ~472 into encode + readback)
- Modify: `crates/cirrus-render/src/engine.rs` (next to `finish_image` ~822)
- Test: `crates/cirrus-render/tests/quality_gpu.rs` (ignored)

**Interfaces:**
- Produces:
  ```rust
  impl ViewerEngine {
      /// Encodes the finish pass (opaque) into `encoder` without readback.
      pub fn finish_preview(&mut self, queue: &wgpu::Queue,
                            encoder: &mut wgpu::CommandEncoder) -> Result<(), String>;
      /// The quality output (`Rgba8UnormSrgb`, `TEXTURE_BINDING | COPY_SRC`)
      /// and a counter that changes whenever the targets are recreated.
      pub fn preview_view(&self) -> Option<(&wgpu::TextureView, u64)>;
  }
  ```
- `finish_image` reuses the same encode path, then reads back; its output is
  unchanged.

- [ ] **Step 1: Write the failing test**
  `real_adapter_preview_matches_the_still_finish` (ignored, real adapter):
  `test_octree(1000, &[1000])`, loop until `Complete`, 4 samples, then
  `finish_preview` + submit, copy `preview_view`'s texture back with a helper
  in the test, compare to `finish_image(.., false)` → identical bytes;
  `preview_view()` is `None` after `release_quality`.
- [ ] **Step 2: Run** `cargo test -p cirrus-render --test quality_gpu -- --ignored preview` — expected FAIL.
- [ ] **Step 3: Implement** per Interfaces.
- [ ] **Step 4: Run** the gate, then `cargo test -p cirrus-render -- --ignored` — expected PASS except the known budget tests (R24).
- [ ] **Step 5: Commit** `feat: finish quality samples into a preview texture`.

### Task 5: Render tool and Look panel

**Files:**
- Create: `crates/cirrus-app/src/app/look_panel.rs` (`impl CirrusApp { fn look_panel(&mut self, ui) }`, pattern of `register_panel.rs`)
- Modify: `crates/cirrus-app/src/app.rs` (`Tool::Render` ~114 and the
  exhaustive matches, `mod look_panel;`)
- Modify: `crates/cirrus-app/src/commands.rs` (`RailGroup::Render` after
  `Export`: `id "render"`, `is_tool`, members `[C::Tool(Tool::Render)]`, no
  shortcut (R41); `member_id` `"render"`; `Command::RenderStill` keeps its id
  and now selects the tool and opens the `Output` section)
- Modify: `crates/cirrus-app/src/app/dock.rs` (`Panel::Look`, non-closable,
  `sync_panels` wanted `(Panel::Look, self.tool == Tool::Render)`, `panel_ui`
  arm, layout strip of contextual panels)
- Modify: `crates/cirrus-app/src/app/render_dialog.rs` (remove the settings
  modal and `RenderDialog`; keep the progress modal and `render_picked`)
- Test: unit tests in `look_panel.rs` and `commands.rs`; snapshot
  `snapshot_look_panel` in `crates/cirrus-app/tests/ui_snapshots.rs` (ignored)

**Interfaces:**
- Consumes: Tasks 1–3.
- Produces: `Tool::Render`, `Panel::Look`, `RailGroup::Render`;
  `CirrusApp::look_panel(&mut self, ui: &mut egui::Ui)`.
- Look panel (design system §6, §9): preset combo (built-ins, separator,
  saved) applying on pick; `Save as…` (inline name field + Save),
  `Duplicate` (saves `{name} copy`), `Rename`, `Delete` (saved only,
  disabled with hint `Built-in looks cannot be changed`); collapsible sections
  per the copy list holding every `LookDto` field with `DragValue` ranges from
  `Look::validate`, colours via `color_edit_button_rgb` (linear `[f32; 3]`),
  and `Auto` checkboxes for opacity, focus and aperture showing the resolved
  value greyed; editing a greyed value turns Auto off. `Output` section: size
  combo (`1920 × 1080`, `3840 × 2160`, `Custom`), samples, detail, point
  budget with `Auto`, transparent background, and primary `Render still…`
  (disabled with the `check_output_size` error) opening the PNG picker →
  `start_render` with `self.look.resolve(..)` and `render_still.still(..)`.
  Errors from `SavedLooks` go to the status line.

- [ ] **Step 1: Write the failing tests**
  - `render_tool_is_on_the_rail` (commands.rs): `RAIL_GROUPS` has
    `RailGroup::Render` with `Tool::Render`.
  - `render_still_selects_the_render_tool` (harness): `run_command(RenderStill)`
    → `tool == Tool::Render`, dock holds `Panel::Look`; `set_tool(Navigate)`
    → removed.
  - `built_in_cannot_be_renamed_or_deleted` (harness): select `Daylight` →
    `Rename`/`Delete` disabled; picking `X-ray` sets `look` to its `LookDto`.
- [ ] **Step 2: Run** `cargo test -p cirrus-app render_tool render_still_selects built_in_cannot` — expected FAIL.
- [ ] **Step 3: Implement** per Interfaces; follow `docs/design/design-system.md`.
- [ ] **Step 4: Run** the gate; record and run `snapshot_look_panel`
  (`UPDATE_SNAPSHOTS=1 cargo test -p cirrus-app --test ui_snapshots -- --ignored snapshot_look_panel`);
  re-record snapshots the new rail group changes.
- [ ] **Step 5: Commit** `feat: add the Render tool and the Look panel`.

### Task 6: Rendered preview and frame guide

**Files:**
- Create: `crates/cirrus-app/src/app/preview.rs` (`PreviewState`, `frame_guide`, `frame_camera`)
- Modify: `crates/cirrus-app/src/app.rs` (preview drive next to `poll_render`
  ~2600; `release_quality` when the tool closes)
- Modify: `crates/cirrus-app/src/viewport.rs` (~355-390: register
  `preview_view` instead of `color_view` while previewing; paint the guide
  after the image)
- Modify: `crates/cirrus-app/src/app/look_panel.rs` (`Render still…` passes
  `frame_camera(..)`)
- Create: `docs/site/src/tools/render.md`; Modify: `docs/site/src/SUMMARY.md`,
  `docs/site/src/tools/index.md`
- Test: unit tests in `preview.rs`

**Interfaces:**
- Consumes: Tasks 1–5.
- Produces:
  ```rust
  pub(super) struct PreviewState { samples: u32, key: Option<PreviewKey> }
  // PreviewKey = (camera, viewport, resolved Look); inequality restarts.
  impl PreviewState {
      /// (index, accumulated) of the sample to draw this frame, or None when
      /// 64 are done. A changed key restarts at (0, 0).
      pub fn next(&mut self, key: PreviewKey) -> Option<(u32, u32)>;
  }
  /// Largest rect of `output` aspect centred in `viewport`.
  pub fn frame_guide(viewport: egui::Rect, output: [u32; 2]) -> egui::Rect;
  /// The still camera showing exactly the guide: unchanged when the output
  /// is no wider than the viewport; otherwise vertical FOV (perspective,
  /// `2·atan(tan(fov/2)·va/oa)`) or ortho height scaled by `va/oa`.
  pub fn frame_camera(camera: &Camera, viewport: [u32; 2], output: [u32; 2]) -> Camera;
  ```
- Preview drive while `tool == Render` and no `render_job`: after the live
  `prepare_frame`, if `next()` gives a sample, encode `render_sample` +
  `finish_preview`, submit, request a repaint; the viewport shows
  `preview_view` (re-register when its counter changes). Overlays
  (measures, clip, handles, view cube) stay in the live UI, never in renders.
- Guide: fill outside `frame_guide` with the design system's scrim colour.

- [ ] **Step 1: Write the failing tests**
  - `preview_accumulates_to_64_then_stops_and_restarts_on_change`: 64 calls
    give `(0, 0)…(63, 63)`, the 65th `None`; a changed camera, viewport or
    look → `(0, 0)`.
  - `frame_guide_fits_the_output_aspect`: 1600 × 1000 viewport, 1920 × 1080 →
    1600 × 900 centred; 1000 × 1000 output → 1000 × 1000 centred.
  - `frame_camera_matches_the_guide`: perspective, viewport 1000 × 1000,
    output 2000 × 1000 → `tan(fov'/2) == tan(fov/2) / 2`; output 500 × 1000 →
    unchanged; orthographic height halves for the 2:1 case.
  - `leaving_the_render_tool_releases_quality` (harness, engine present when
    available): no `quality_resident()` after `set_tool(Navigate)`.
- [ ] **Step 2: Run** `cargo test -p cirrus-app preview frame_ leaving_the_render` — expected FAIL.
- [ ] **Step 3: Implement** per Interfaces.
- [ ] **Step 4: Run** the gate — expected PASS. Real-app check (GUI, owner or connected
  desktop session): open `.shots/wave.octree`, pick the Render tool, choose
  `X-ray` → the viewport accumulates the see-through preview inside the guide.
- [ ] **Step 5: Docs** `tools/render.md` (Render tool, Look panel, presets,
  Auto, preview, frame guide, Output), linked from `SUMMARY.md` and
  `tools/index.md`.
- [ ] **Step 6: Commit** `feat: show the rendered preview and frame guide`.
