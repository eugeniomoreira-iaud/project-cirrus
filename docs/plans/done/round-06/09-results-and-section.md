# Plan 09 — Results panel and Section tool

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** A Results dock tab lists registrations and sections; the Section
tool (S) cuts the view with a horizontal or vertical slab, singly or as a
series, shows it applied from its Results row and the status bar, and looks
along it in orthographic.

**Architecture:** A section is stored as a plane (`Section` in a new
`cirrus-app/src/section.rs`, saved as-is in the scene file) and rendered as a
derived world-frame `ClipBox` in a third shader clip slot, next to the cloud
box and scene box. Results rows are views over `Scene.registrations` and
`Scene.sections`, ordered by creation time. The tool follows the Plane tool's
pattern: canvas picks through `inspector.request`, extras in `options_bar`,
one drag handle driven like the clip handles.

**Tech Stack:** Rust, egui 0.33.3, egui_kittest, egui_dock, wgpu / WGSL,
serde / serde_json, glam.

**Spec:** [extract-and-document.md](../../../specs/done/round-06/extract-and-document.md)
sections 4, 5, 11, 12 and 16 (plan 09 row). Builds on plan 07 (clip drafts,
`CloudClip`), merged on main.

## Global Constraints

- No new dependency. `cirrus-core` is not touched.
- Scene file stays `SCENE_VERSION` 4; `sections` arrives with
  `#[serde(default)]`, so older files open with no sections.
- Copy, exactly: panel title `Results` / `Results N`; registration row
  `Registration · <moving> to <target>`; section rows
  `Section N · horizontal 3.200 m` (height, 3 decimals) and
  `Section N · vertical 0.05 m` (thickness, 2 decimals); a never-extracted
  section's metric `—`; default name `Section N` (lowest unused N ≥ 1); status
  `Section N applied`; tool label `Section`, key `S`, icon `icons::SECTION`;
  Show options `Slab only` / `Slab + context dimmed`; buttons `New section`,
  `Look along section`.
- Defaults: thickness 0.05 m, series step 0.50 m, count 5, Show `Slab only`.
  Slabs extend the scene bounds by 1 m (horizontal in X and Y, vertical in Z).
- At most one section is applied. Section edits are outside undo; each marks
  the scene dirty.
- Dimmed context draws at 25 % brightness and is never picked.
- Windows and macOS: no platform-specific code.
- Each task commit updates `docs/plans/done/round-06/PROGRESS.md` (status, short SHA).
- Gate: `cargo fmt --all --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace`.
  Task 3 also runs `cargo test --workspace -- --ignored`.

## Rulings on the spec

- **Results scope.** Registration rows get Export report… only. Show chart
  (Charts panel from a record) is plan 10's "Charts panel shows Results
  charts"; Fit lines and Export section are plan 10; georeference rows are
  plan 12. Ctrl/Shift multi-select is built now (Export section uses it).
- **Registration metric** reuses `RegistrationRecord::metric_text()`
  (`score 6.1 mm` / `pair RMSE 6.1 mm`), so Results and the Inspector agree,
  instead of the spec's `RMS 3.1 mm`.
- **Mode bits.** Slot 2's keep mode takes `flags.w` bits 4–5 (2 bits per slot,
  as today); the spec's "mode bit 4, dim outside" becomes bit 6.
- **The slab clips the view only.** Lasso, Plane, filters and registration do
  not test the section (no `cirrus-core` change). Plan 10's extraction tests it
  on the CPU.
- **Clicks while editing.** With a section applied and New section not
  pressed, a canvas click re-places it (horizontal: new height; vertical: new
  A then B) instead of creating one. The Height field shows only for
  horizontal; a vertical slab moves by the handle.
- **Slab extent** uses the transformed bounds of every open cloud, shown or
  not, so hiding a cloud does not resize the slab. No open cloud: no box (the
  section is kept but clips nothing).
- **Inspector.** While the Section tool is on or a section is applied, the
  Inspector shows a `Section` header: `Section 2 · vertical · 0.05 m · —` and
  `Look along section`. Fit lines and Export section join it in plan 10.
- **Saved layouts.** A `layout.json` saved before this plan has no Results
  tab; Window > Results opens it. No layout migration.
- **Show mode** (`Scene.section_dim`) is not saved.

## Review Focus

- Removing the applied section from Results: clipping stops at once and the
  status text goes. Test in Task 2.
- A vertical second pick on the same spot as the first (|AB| < 1 mm): no
  section, the pick stays pending. Test in Task 4.
- Thickness typed as 0 or negative: clamped to 0.001 m, never an empty or
  inverted box. Test in Task 4.
- A scene file whose section has a non-finite origin or thickness ≤ 0: load
  fails with a message naming the section, like `check_clip`. Test in Task 2.
- Closing every cloud with a section applied: no panic, no clip, row stays.
  Test in Task 3.

---

### Task 1: Results panel with registration rows

**Files:**
- Create: `crates/cirrus-app/src/app/results_panel.rs` (`mod results_panel;`
  in `app.rs` next to `mod register_panel;`)
- Modify: `crates/cirrus-app/src/app/dock.rs` (`Panel::Results`, `MENU`
  [Panel; 8] with Results after Measures, `name`, `icon`
  `icons::LIST_CHECKS`, `default_dock` middle leaf `[Classes, Measures, Boxes,
  Results]` ~100, `title` count ~127, `panel_ui` arm ~226; tests using
  `.take(5)` ~791/845)
- Modify: `crates/cirrus-app/src/app/register_panel.rs` (test slice
  `MENU[..6]` ~2196), `crates/cirrus-app/src/app.rs` (field
  `results_selected: Vec<ResultRow>`)

**Interfaces:**
- Produces:
  ```rust
  // results_panel.rs
  #[derive(Clone, Copy, Debug, PartialEq, Eq)]
  pub(crate) enum ResultRow { Registration(u64), Section(u64) } // record / section ids
  /// Every row, oldest `created` first; ties keep registrations before sections.
  pub(crate) fn result_rows(scene: &Scene) -> Vec<ResultRow>;
  /// (title, metric) as the row shows them.
  pub(crate) fn row_text(scene: &Scene, row: ResultRow) -> Option<(String, String)>;
  impl CirrusApp { pub(super) fn results_section(&mut self, ui: &mut egui::Ui); }
  ```
- Row: `#N` (position) in mono, title, metric right-aligned in mono
  (`COUNT_TEXT`), drawn with `Button::selectable(selected, ..)` like
  `boxes_section`. Plain click replaces `results_selected`; Ctrl or Shift
  toggles the row in it.
- Registration click: `select_only` the open cloud with
  `persistent_cloud_id == record.moving.id`, then `fit_selected(viewport)`;
  disabled with hover `Cloud not open` when none is open.
- Registration context menu: `Export report…` →
  `start_picker(DialogKind::RegistrationReport { id })` (as panels.rs ~1641).
- Title `Results` when empty, `Results N` otherwise (rows count).
- Empty body: `Registrations and sections appear here.`

- [ ] **Step 1: Write the failing tests** (results_panel.rs; `two_cloud_scene`
  plus `test_support::registration_record`)
  - `rows_follow_creation_time`: records created 30 (id 1) and 10 (id 2) →
    `result_rows == [Registration(2), Registration(1)]`.
  - `registration_row_text`: record moving `Scan 3`, target `Scan 1` → title
    `Registration · Scan 3 to Scan 1`, metric `== record.metric_text()`.
  - `results_tab_lists_and_counts` (kittest, `app_harness`): two records →
    tab title `Results 2`, labels `#1`, `#2` present.
  - `clicking_a_registration_selects_and_frames_its_cloud`: record moving id
    = cloud 2's `persistent_cloud_id`; click its row → `selected_clouds ==
    [k2]`, camera target changed.
  - `window_menu_lists_results`: `Panel::MENU.contains(&Panel::Results)`;
    clicking Window > Results after closing the tab reopens it.
- [ ] **Step 2: Run** `cargo test -p cirrus-app -- rows_follow registration_row results_tab clicking_a_registration window_menu_lists` — expected FAIL.
- [ ] **Step 3: Implement** per Interfaces. Fix `MENU` slices in tests and the
  `icons_are_unique_across_rail_view_bar_and_window` expectations if they list
  panel icons.
- [ ] **Step 4: Run** the gate — expected PASS.
- [ ] **Step 5: Commit** `feat: add the Results panel with registration rows`.

### Task 2: Section model, scene file and Results rows

**Files:**
- Create: `crates/cirrus-app/src/section.rs` (`pub mod section;` in `lib.rs`)
- Modify: `crates/cirrus-app/src/scene.rs` (`Scene.sections`,
  `Scene.section_dim`, methods below; `two_cloud_scene` ~1603), `app.rs` Scene
  literal ~457
- Modify: `crates/cirrus-app/src/scene_file.rs` (`SceneFileV1.sections`
  `#[serde(default)]` next to `saved_boxes` ~58, save ~825, load ~916, check)
- Modify: `crates/cirrus-app/src/app/results_panel.rs` (section rows, menu)

**Interfaces:**
- Produces:
  ```rust
  // section.rs
  #[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
  #[serde(rename_all = "snake_case")]
  pub enum SectionKind { Horizontal, Vertical }
  #[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
  pub struct Section {
      pub id: u64,
      pub name: String,
      pub created: i64,          // unix seconds UTC
      pub kind: SectionKind,
      /// Horizontal: a point on the plane (z = height). Vertical: pick A.
      pub origin: [f64; 3],
      /// Vertical: direction A→B about Z, radians. 0 for horizontal.
      pub yaw: f64,
      pub thickness: f64,
      /// Vertical: |AB|. 0 for horizontal.
      pub length: f64,
      pub flip: bool,
      pub applied: bool,
      /// Last extracted point count; None until plan 10 extracts.
      #[serde(default)]
      pub points: Option<u64>,
  }
  pub const MIN_THICKNESS: f64 = 0.001;
  impl Section {
      pub fn horizontal(point: DVec3, thickness: f64) -> Section; // id 0, name "", created 0
      pub fn vertical(a: DVec3, b: DVec3, thickness: f64) -> Option<Section>; // None when |AB|_xy < 0.001
      /// Unit normal toward the view side: +Z for horizontal; for vertical
      /// (-sin yaw, cos yaw, 0), negated when `flip`.
      pub fn normal(&self) -> DVec3;
      /// World-frame slab box (keep inside, active, shown false) over `scene`
      /// grown by 1 m as Global Constraints say.
      pub fn clip_box(&self, scene: Aabb) -> ClipBox;
      pub fn moved(&self, distance: f64) -> Section; // origin + normal · distance
      pub fn check(&self) -> Result<(), String>;      // finite fields, thickness > 0, length >= 0
  }
  pub fn next_section_name(sections: &[Section]) -> String; // "Section N", lowest unused
  // scene.rs
  impl Scene {
      /// Union of every open cloud's `transformed_bounds`.
      pub fn all_bounds(&self) -> Option<Aabb>;
      /// Assigns id (max + 1), name, created now; applies the first when `apply`.
      pub fn add_sections(&mut self, sections: Vec<Section>, apply: bool) -> Vec<u64>;
      pub fn apply_section(&mut self, id: Option<u64>); // clears every other `applied`
      pub fn applied_section(&self) -> Option<&Section>;
      pub fn update_section(&mut self, section: Section); // replace by id, thickness clamped to MIN_THICKNESS, mark dirty
      pub fn remove_section(&mut self, id: u64);
  }
  ```
  `Scene.section_dim: bool` (not saved). Every mutator calls `mark_dirty`.
- Vertical `clip_box`: centre = A + dir · length/2 at the scene's Z centre,
  half sizes (length/2, thickness/2, z span/2 + 1), `yaw`. Horizontal: X/Y of
  the grown scene box, Z = height ± thickness/2, yaw 0.
- Results section row: click toggles applied (`apply_section(Some(id))` or
  `None`); applied rows draw selected. Metric `format_count(n) + " pts"` or
  `—`. Context menu: `Rename` (inline `TextEdit` like the cloud row rename;
  empty name refused), `Remove` (destructive colour, `remove_section`).
  `Look along section` is added in Task 6.
- Status bar (`panels.rs` `status_bar` ~1743): right-to-left, before `pts`, a
  label `Section N applied` in `theme::PENDING` while one is applied.

- [ ] **Step 1: Write the failing tests**
  - `section_clip_box_spans_the_scene` (section.rs): scene `[0,0,0]–[10,4,3]`;
    horizontal at z 1.2, thickness 0.05 → bounds `[-1,-1,1.175]–[11,5,1.225]`,
    yaw 0; vertical A `(1,1,0)`, B `(1,5,0)` → yaw `FRAC_PI_2`, half sizes
    `(2, 0.025, 2.5)`, centre `(1,3,1.5)`.
  - `vertical_normal_points_left_and_flips`: A `(0,0,0)`, B `(1,0,0)` →
    normal `(0,1,0)`; flip → `(0,-1,0)`; `Section::vertical(a, a, 0.05)` is
    None.
  - `next_section_name_takes_the_lowest_free_number`: `Section 1`,
    `Section 3` → `Section 2`.
  - `one_section_applied_at_a_time` (scene.rs): add two with apply; apply the
    second → only it applied; `apply_section(None)` → none; `is_dirty()`.
  - `sections_round_trip_and_older_scenes_open_empty` (scene_file.rs): a
    vertical section with `points: Some(7)` saves and loads equal; a file
    without `sections` loads empty.
  - `a_broken_section_fails_the_load`: thickness 0 → load `Err` containing
    the section's name.
  - `section_rows_toggle_and_remove` (results_panel.rs kittest): one section,
    click its row → applied, label `Section 1 applied` shown; context menu
    `Remove` → no sections, no `Section 1 applied` label.
  - `section_row_text`: horizontal at 3.2 → `Section 1 · horizontal 3.200 m`,
    metric `—`; vertical thickness 0.05 with points 1204330 →
    `Section 2 · vertical 0.05 m`, `1,204,330 pts`.
- [ ] **Step 2: Run** `cargo test -p cirrus-app -- section_ next_section one_section sections_round a_broken_section` — expected FAIL.
- [ ] **Step 3: Implement** per Interfaces.
- [ ] **Step 4: Run** the gate — expected PASS.
- [ ] **Step 5: Commit** `feat: store sections in the scene and list them in Results`.

### Task 3: Third clip slot and dim bit

**Files:**
- Modify: `crates/cirrus-render/src/types.rs` (`CloudView` ~156)
- Modify: `crates/cirrus-render/src/points.wgsl` (`clip_rows` ~15,
  `discard_masked` ~165, `fragment_main` ~185, `fragment_pick` ~196)
- Modify: `crates/cirrus-render/src/gpu.rs` (`Uniforms` ~179 and its size
  assert ~197, clip fill ~1925)
- Modify: `crates/cirrus-render/src/engine.rs` (`same_clouds` ~968)
- Modify: every `CloudView` literal (`tests/common/mod.rs` ~36,
  `tests/visual_metrics.rs` ~68, `gpu.rs` ~2554, `selection.rs` ~484,
  `streaming.rs` ~1496, `cirrus-app/src/app.rs` ~441, others the compiler
  names)
- Modify: `crates/cirrus-app/src/scene.rs` (`cloud_views` ~332)
- Test: `crates/cirrus-render/tests/picking_gpu.rs`, `tests/gpu.rs`

**Interfaces:**
- Consumes: `Scene::applied_section`, `Section::clip_box`, `all_bounds`,
  `section_dim` (Task 2).
- Produces:
  ```rust
  // CloudView gains
  /// The applied section's slab, world frame; clips every cloud.
  pub section_clip: Option<ClipBox>,
  /// Draw points outside `section_clip` at 25 % instead of hiding them.
  pub section_dim: bool,
  ```
- `clip_rows` becomes `[[f32; 4]; 9]` / `array<vec4<f32>, 9>`; the size
  assert becomes 368. The fill loop gains `(view.section_clip,
  local_to_world)` as slot 2 (mode bits 4–5); bit 6 set when `section_dim`
  and slot 2 is active.
- WGSL: `discard_masked` becomes `fn clip_shade(input) -> f32`: discards as
  today for slots 0–2, except a slot-2 miss with bit 6 returns 0.25 instead of
  discarding; else 1.0. `fragment_main` multiplies its linear colour by it;
  `fragment_pick` discards when it is below 1.0.
- `cloud_views` sets `section_clip` from
  `applied_section().zip(all_bounds()).map(clip_box)` and `section_dim`.

- [ ] **Step 1: Write the failing tests**
  - `real_adapter_hides_points_outside_the_section_slab` (picking_gpu.rs,
    `#[ignore = "requires a real graphics adapter"]`): copy of
    `real_adapter_hides_points_in_a_turned_scene_box` on
    `harness.cloud.section_clip` (same expectations).
  - `real_adapter_dimmed_context_draws_but_is_not_picked` (picking_gpu.rs,
    ignored): `section_clip` keeping only NEAR's neighbourhood, `section_dim`
    true → pick at SIDE's pixel is not record 2; with `section_dim` false the
    same.
  - `section_dim_darkens_outside_points` (tests/gpu.rs, ignored, modelled on
    `class_palette_colours_and_hides_points` and `read_colors`): uniform
    white, slab excluding the point; dim on → the point's pixel is not the
    background and its red ≤ 30 % of the undimmed render.
  - `cloud_views_carry_the_applied_section` (scene.rs): no section → None;
    an applied horizontal section → `section_clip == Some(s.clip_box(bounds))`
    on both clouds; `section_dim` follows the scene flag.
  - `closing_every_cloud_drops_the_slab`: applied section, remove both clouds
    → `cloud_views()` empty, `applied_section().is_some()`, no panic.
- [ ] **Step 2: Run** `cargo test -p cirrus-app -- cloud_views_carry closing_every` — expected FAIL (compile error on `section_clip`).
- [ ] **Step 3: Implement** per Interfaces.
- [ ] **Step 4: Run** the gate, then `cargo test --workspace -- --ignored` —
  expected PASS apart from the known failures listed in PROGRESS.md under
  plan 07.
- [ ] **Step 5: Commit** `feat: clip the view by the applied section slab`.

### Task 4: Section tool — picks, options bar, handle, status

**Files:**
- Create: `crates/cirrus-app/src/app/section_tool.rs` (`mod section_tool;` in
  `app.rs`)
- Modify: `crates/cirrus-app/src/app.rs` (`Tool::Section` ~112, `tool_hint`
  ~2361, Esc branch ~2615, click list ~2845, Pick arm in `poll_engine_events`
  ~1246, field `section_edit: SectionEdit`)
- Modify: `crates/cirrus-app/src/commands.rs` (label, shortcut `S`,
  `shortcut_text`, icon `icons::SECTION`, `KEYED`, Tools menu after Clip,
  `RAIL_GROUPS` Clip `[Tool(Clip), Tool(Section)]`, `cycle_keys` Clip
  `[C, S]`, `cycle_text` `("Next Clip tool", "Shift C")`, `member_id`
  `"section"`, `member_by_id`, test lists ~711/~733 and the `seen.len()`
  count)
- Modify: `crates/cirrus-app/src/app/panels.rs` (`set_tool` ~131,
  `options_bar` ~695)
- Modify: `crates/cirrus-app/src/clip_handles.rs` (`line_parameter` ~177 →
  `pub(crate)`)
- Modify: `crates/cirrus-app/src/viewport.rs` (`show` ~223 gains
  `section: Option<&SectionView>`; paint after the clip view)

**Interfaces:**
- Consumes: Task 2's `Section`, `Scene` section methods.
- Produces:
  ```rust
  pub(crate) struct SectionEdit {
      pub kind: SectionKind,          // default Horizontal
      pub thickness: f64,             // 0.05
      pub series: bool, pub step: f64, pub count: u32, // false, 0.5, 5 (Task 5)
      pub pick_a: Option<DVec3>,      // vertical first pick
      pub new: bool,                  // New section pressed
      drag: Option<(Section, f64)>,   // section at press, start parameter
  }
  // viewport.rs
  pub struct SectionView { pub edges: Vec<[DVec3; 2]>, pub arrow: [DVec3; 2], pub hot: bool }
  impl CirrusApp {
      pub(super) fn section_pick(&mut self, hit: Option<PickHit>);
      /// Drives the arrow handle; returns what to paint.
      pub(super) fn update_section_handle(&mut self, ctx: &egui::Context, rect: egui::Rect) -> Option<SectionView>;
      pub(super) fn section_options(&mut self, ui: &mut egui::Ui); // called from options_bar
  }
  ```
- `section_pick`: world point as `plane_pick` computes it (app.rs ~1317).
  Creating (no applied section, or `new`): horizontal → `add_sections(vec![
  Section::horizontal(p, thickness)], true)`; vertical → first pick sets
  `pick_a`, second builds `Section::vertical`, None keeps `pick_a`. Editing
  (applied and not `new`): same picks replace its origin (and yaw, length)
  through `update_section`. `new` clears after a creation. A miss does
  nothing.
- Options bar: `Horizontal | Vertical` selectable pair (sets `kind`, clears
  `pick_a`); `Height` DragValue (horizontal applied section's origin z, 3
  decimals, suffix ` m`) → `update_section`; `Thickness` DragValue (2 decimals)
  clamped to `MIN_THICKNESS`, edits the applied section and `thickness`;
  `Flip` (vertical applied only); `Show:` `Slab only` / `Slab + context
  dimmed` → `scene.section_dim`; `New section` sets `new`.
- Handle: an arrow from the slab centre along `normal()`, length 60 px on
  screen, painted in `PENDING` with the slab's `clip_handles::edges(&box,
  DMat4::IDENTITY)`; `hot` when the pointer is within `HANDLE_HIT` of it
  (`handles::segment_distance`). Press stores `(section, line_parameter(centre,
  normal, ray))` with `handles::pixel_ray`; drag calls `update_section(start
  .moved(now - start_param))`. Label next to the arrow: height (`3.200 m`) or
  offset from the press (`+0.150 m`).
- `set_tool(Section)`: `kind`/`thickness` from the applied section if any;
  leaving clears `pick_a`, `new`, `drag`. The applied section keeps clipping.
- Esc in Section: `pick_a.take()` first, else `set_tool(Navigate)`.
- `tool_hint`: `Click a point to cut a plan` (horizontal),
  `Click the start of the section line` / `Click the end of the section line`
  (vertical).

- [ ] **Step 1: Write the failing tests** (section_tool.rs; `export_harness`
  pattern with `two_cloud_scene`)
  - `s_opens_the_section_tool`: `key_press(Key::S)` → tool Section; rail
    Clip group lists `Section`.
  - `a_horizontal_click_creates_and_applies_section_1`: `section_pick` with a
    hit at world z 1.5 → one section `Section 1`, height 1.5, applied;
    `cloud_views()[0].section_clip.is_some()`.
  - `two_vertical_clicks_create_a_slab`: kind Vertical; picks at `(0,0,·)`
    then `(2,0,·)` → length 2, yaw 0; a second pick on the first spot keeps
    `pick_a` and creates nothing.
  - `editing_the_applied_section_replaces_it`: applied horizontal; pick at z 2
    → still one section, height 2; press `New section`, pick → two sections,
    the new one applied.
  - `thickness_is_clamped`: `update_section` with `thickness: 0.0` and with
    `-1.0` → stored thickness `== MIN_THICKNESS`.
  - `escape_drops_the_first_pick_then_leaves`: vertical, one pick; Esc →
    `pick_a` None, tool Section; Esc → tool Navigate, section still applied,
    label `Section 1 applied`.
  - `dragging_the_arrow_moves_the_slab` (unit, pure): `Section::moved(0.25)`
    on a horizontal at 1.0 → 1.25; on a vertical with normal `(0,1,0)` →
    origin y + 0.25.
- [ ] **Step 2: Run** `cargo test -p cirrus-app -- s_opens a_horizontal_click two_vertical editing_the_applied thickness_is escape_drops dragging_the_arrow` — expected FAIL.
- [ ] **Step 3: Implement** per Interfaces.
- [ ] **Step 4: Run** the gate — expected PASS.
- [ ] **Step 5: Commit** `feat: cut the view with the Section tool`.

### Task 5: Series

**Files:**
- Modify: `crates/cirrus-app/src/section.rs` (`series`)
- Modify: `crates/cirrus-app/src/app/section_tool.rs` (options and creating
  pick)

**Interfaces:**
- Consumes: `SectionEdit.series/step/count`, `Scene::add_sections` (Tasks 2, 4).
- Produces: `pub fn series(first: &Section, step: f64, count: u32) -> Vec<Section>`
  — `first.moved(i · step)` for i in 0..count (upward for horizontal, toward
  the view side for vertical).
- Options bar after Show: `[ ] Series`, `Step` (2 decimals, min 0.01 m),
  `Count` (2..=100), enabled when Series is ticked. A creating pick with
  Series on adds `series(..)` with `apply = true` (the first applied).
  Re-placing an applied section ignores Series.

- [ ] **Step 1: Write the failing tests**
  - `series_steps_along_the_normal` (section.rs): horizontal at 1.0, step
    0.5, count 3 → heights 1.0, 1.5, 2.0; vertical A `(0,0,0)` B `(1,0,0)`
    flip → origins y 0, −0.5, −1.0.
  - `a_series_click_adds_count_rows` (section_tool.rs): series on, count 5 →
    five sections `Section 1`…`Section 5`, only `Section 1` applied,
    `result_rows` length 5.
- [ ] **Step 2: Run** `cargo test -p cirrus-app -- series_steps a_series_click` — expected FAIL.
- [ ] **Step 3: Implement** per Interfaces.
- [ ] **Step 4: Run** the gate — expected PASS.
- [ ] **Step 5: Commit** `feat: create section series`.

### Task 6: Look along section and the Inspector

**Files:**
- Modify: `crates/cirrus-app/src/scene.rs` (`look_along`)
- Modify: `crates/cirrus-app/src/app/results_panel.rs` (section context menu
  item), `crates/cirrus-app/src/app/panels.rs` (`inspector` ~1461 `Section`
  header)

**Interfaces:**
- Produces:
  ```rust
  impl Scene {
      /// Orthographic, facing the plane from its view side, framed on the slab.
      /// Horizontal: `top()`. Vertical: yaw = atan2(n.y, n.x), pitch 0.
      /// Then `fit` on the world AABB of the slab box's corners. False when
      /// the section has no box (no open cloud).
      pub fn look_along(&mut self, id: u64, viewport: [u32; 2]) -> bool;
  }
  ```
- Results section context menu gains `Look along section` first; the
  Inspector `Section` header (Rulings) shows the line and the same button,
  for the applied section, else the most recent one while the tool is on.

- [ ] **Step 1: Write the failing tests** (scene.rs, results_panel.rs)
  - `look_along_a_vertical_section_faces_its_normal`: A `(0,0,0)` B `(4,0,0)`
    → `projection == Orthographic`, `yaw == FRAC_PI_2` (±1e-12), `pitch == 0`,
    camera target at the slab centre (±1e-9); flipped → `yaw == -FRAC_PI_2`.
  - `look_along_a_horizontal_section_is_the_top_view`: yaw `-FRAC_PI_2`,
    pitch `FRAC_PI_2`, orthographic.
  - `results_menu_looks_along`: context menu `Look along section` on a row →
    orthographic projection.
  - `inspector_shows_the_applied_section`: applied vertical → label contains
    `Section 1 · vertical · 0.05 m · —`.
- [ ] **Step 2: Run** `cargo test -p cirrus-app -- look_along results_menu_looks inspector_shows_the_applied` — expected FAIL.
- [ ] **Step 3: Implement** per Interfaces.
- [ ] **Step 4: Run** the gate — expected PASS.
- [ ] **Step 5: Commit** `feat: look along a section`.

### Task 7: Design system, manual and snapshots

**Files:**
- Modify: `docs/design/design-system.md` (§5 icon map ~207: Section key S;
  panel icons ~226: Results `LIST_CHECKS` built; §7 Window row: Results; Tools
  row: Section; §9 tool states ~402: slab outline `PENDING`, arrow handle,
  dimmed context; §12 status ~485: `Section N applied`; §13 keyboard ~505: S;
  §16 grouped rail ~731: Clip (Clip box, Section); dock ~741: Results in the
  middle leaf)
- Modify: `docs/design/divergences.md` (D-127 ruling: closed by plan 09; a new
  row, next free number at writing, "Results panel and Section tool": metric
  text reuses registration metric, slab ignored by selections, Inspector
  header; ruling `revise design (agent, owner to confirm)`)
- Create: `docs/site/src/tools/section.md`, `docs/site/src/results.md`
  (`SUMMARY.md` entries after `tools/clip`, and after the tools list)
- Modify: `docs/site/src/keyboard.md` (S, Shift C), `docs/README.md` (plan 09
  row), `docs/plans/done/round-06/PROGRESS.md`
- Test: `crates/cirrus-app/tests/ui_snapshots.rs` (`results_panel`,
  `section_options_bar`; refresh `menu_window`); PNGs in
  `crates/cirrus-app/tests/snapshots/`, copied to `docs/site/src/images/`

- [ ] **Step 1: Add** the two snapshot tests (ignored, like `lasso_tool`):
  `results_panel` with a registration and two sections, one applied;
  `section_options_bar` after `key_press(Key::S)`.
- [ ] **Step 2: Refresh** `UPDATE_SNAPSHOTS=1 cargo test -p cirrus-app -- --ignored results_panel section_options_bar menu_window`
  and inspect the PNGs (row numbers and metrics aligned; `Results` in the
  Window menu).
- [ ] **Step 3: Edit** the docs.
- [ ] **Step 4: Gate** — expected PASS; then `cargo test -p cirrus-app -- --ignored`
  (known failures only).
- [ ] **Step 5: Commit** `docs: describe the Results panel and Section tool`.
- [ ] **Owner, real app:** cut a plan at 1.10 m, a vertical section along a
  wall, a series of five plans; toggle each from Results; Look along section;
  switch Show to dimmed and confirm measures snap only to the cut.

## Merge points with plan 08 (measures, in flight on main)

Rebase on main before each task and keep both sides:

- `crates/cirrus-app/src/commands.rs`: plan 08 adds `Command::MeasureMode`
  and Measure group members; the `seen.len()` count and the explicit test
  lists take both additions.
- `crates/cirrus-app/src/app.rs`: Pick arms in `poll_engine_events`, Esc
  branch, `tool_hint`, click list, `ClearSelection` gate; plan 08 edits the
  Measure arms nearby.
- `crates/cirrus-app/src/app/panels.rs`: plan 08 edits `measurements_section`
  and the endpoint loop; this plan edits `set_tool`, `options_bar`,
  `inspector`, `status_bar`.
- `crates/cirrus-app/src/scene.rs`, `scene_file.rs`: plan 08 changes the
  measurement retain and `MeasurementDto`; this plan adds `sections` fields
  and methods.
- `crates/cirrus-app/src/viewport.rs`: plan 08 edits `paint_measurements`;
  this plan widens `show`.
- `docs/design/design-system.md`, `docs/design/divergences.md` (row numbers),
  `docs/site/src/SUMMARY.md`, `docs/site/src/keyboard.md`, `docs/README.md`,
  `docs/plans/done/round-06/PROGRESS.md`, `tests/ui_snapshots.rs` and the
  `menu_window` snapshot.

No task edits `measurements.rs` or measure code paths.
