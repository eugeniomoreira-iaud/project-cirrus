# Plan 08 — Measures: polyline, area, height

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Polyline, Area and Height join Distance in the Measure group: picked
on the cloud, drawn in the viewport, listed in the Measures tab and saved in
the scene file so older files and older readers keep working.

**Architecture:** One enum, `MeasureKind`, is both the measurement's kind and
the Measure tool's mode, wired like `TransformMode` (`Command::MeasureMode`,
rail members, an options-bar switch). `Measurement` holds `kind` and a
`points` list instead of `first`/`second`; the tool keeps its unfinished
vertices in a `Vec`. The file DTO keeps `first`/`second` and adds `kind` and
`more`. All maths (path length, Newell area, height) are free functions in
`measurements.rs`; the viewport draws every kind as a path of world points.

**Tech Stack:** Rust, egui 0.33.3, egui_kittest, serde / serde_json, glam,
egui_phosphor icons.

**Spec:** [extract-and-document.md](../../../specs/done/round-06/extract-and-document.md)
section 9 (and 11, 12, 14 for the measure rows; plan split in 16).

## Global Constraints

- Three new modes, after Distance: Polyline (`icons::LINE_SEGMENTS`), Area
  (`icons::POLYGON`), Height (`icons::ARROWS_VERTICAL`). No own keys; Shift M
  cycles the group. Snapping stays the nearest displayed point (the existing
  pick).
- Polyline: each click adds a vertex; double-click or Enter finishes;
  Backspace removes the last vertex; Esc drops the unfinished measure. Area:
  same picking, at least three vertices, drawn closed. Height: two clicks.
- Area = |Newell vector| = |½ Σ pᵢ × pᵢ₊₁| (closed), computed relative to the
  first vertex so survey-sized coordinates keep precision.
- Scene file stays `SCENE_VERSION = 4`. `MeasurementDto` keeps `first` and
  `second`, adds `#[serde(default)] kind` and `#[serde(default)] more:
  Vec<EndpointDto>` (vertices after the second). Older files load as
  distances; a file written here still gives older readers the first leg.
- No new dependency; `cirrus-core` and `cirrus-render` untouched.
- Windows and macOS: no platform-specific code.
- Each task commit updates `docs/plans/done/round-06/PROGRESS.md` (status, short SHA).
- Gate: `cargo fmt --all --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace`.

## Rulings on the spec

- **Undo.** Spec 9 says "each finished measure is one undo step, as Distance
  is today". Distance today is not in the undo history
  (`Scene::add_measurement` only marks the scene dirty; delete is the row's
  trash button, D-066). This plan keeps that: new kinds behave as Distance
  does. It also keeps plan 07's `undo.rs` rewrite untouched.
- **Units.** Labels stay in source units without a suffix (D-065): `#4 ·
  23.418`, `#5 · 41.206`, `#6 · Δz 3.204`, not `m` / `m²`.
- **Double-click** needs no new event: a pick that hits the same point record
  as the last vertex (same cloud id, node, record index) finishes Polyline and
  Area. A double-click's two picks hit the same record.
- **Too few vertices.** Enter on a Polyline with fewer than 2 vertices or an
  Area with fewer than 3 does nothing; the vertices stay.
- **Label position.** Every label sits at the midpoint of the last drawn
  segment (for Polyline the last leg, not the last vertex; for Area the
  closing edge; for Height the vertical line). The highlighted Δx/Δy/Δz line
  stays Distance-only.
- **Height drawing** is the path `[higher, elbow, lower]` with
  `elbow = (lower.x, lower.y, higher.z)`; the elbow gets an endpoint ring like
  every path vertex.
- **Switching mode** with unfinished vertices drops them.
- **Rail.** The Measure group's members become `MeasureMode(Distance)`,
  `MeasureMode(Polyline)`, `MeasureMode(Area)`, `MeasureMode(Height)`,
  `Tool(Inspect)`, as Transform's are `TransformMode(..)`. `M`
  (`Tool(Measure)`) keeps the current mode. Member id `distance` is kept, so
  saved layouts still load.

## Review Focus

- Area of a tilted unit square at E 500,000 / N 4,000,000: must read 1.000,
  not cancellation noise. Test in Task 2.
- A scene file from before this plan (no `kind`, no `more`): loads as
  distances, and saving it again writes no `more` vertices. Test in Task 1.
- Closing a cloud that holds a middle vertex of a polyline drops the whole
  measure (saved) or the whole unfinished chain (pending), never a shortened
  one. Tests in Tasks 1 and 3.
- Backspace in the Measure tool with no unfinished vertex still deletes the
  point selection, as today. Test in Task 3.
- An Area finished by double-click with only two vertices does not save a
  zero-area measure. Test in Task 3.

## Merge points with plan 07 (running concurrently on main)

Plan 07 also edits `crates/cirrus-app/src/app.rs` (`undo`, clip draft
lifecycle), `crates/cirrus-app/src/app/panels.rs` (`set_tool`),
`crates/cirrus-app/src/scene.rs` (draft methods, `refresh_selection`),
`crates/cirrus-app/tests/ui_snapshots.rs`, `docs/README.md` and `PROGRESS.md`.
This plan touches other functions in those files (named per task) and never
`set_tool`, `undo.rs` or `clip_tool.rs`. Rebase on main before each task.

---

### Task 1: Measurement model and scene file compatibility

**Files:**
- Modify: `crates/cirrus-app/src/measurements.rs` (`MeasureKind`,
  `Measurement`, `world_points`; keep `MeasurementTool` two-point for now)
- Modify: `crates/cirrus-app/src/scene.rs` (cloud-close `retain` ~444)
- Modify: `crates/cirrus-app/src/app/dialogs.rs` (unresolved-cloud `retain` ~282)
- Modify: `crates/cirrus-app/src/app/panels.rs` (endpoint loop ~955,
  `measurements_section` ~1682: `world_points`, labels unchanged for Distance)
- Modify: `crates/cirrus-app/src/app.rs` (marks ~2687: `world_points`)
- Modify: `crates/cirrus-app/src/scene_file.rs` (`MeasurementDto` ~296,
  `validate` ~440, `relocate` ~629, `snapshot` ~799, `scene_from_file` ~884)
- Test: `crates/cirrus-app/src/measurements.rs`,
  `crates/cirrus-app/src/scene_file.rs`, `crates/cirrus-app/tests/scene_roundtrip.rs`

**Interfaces:**
- Produces:
  ```rust
  // measurements.rs
  #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
  #[serde(rename_all = "snake_case")]
  pub enum MeasureKind { #[default] Distance, Polyline, Area, Height }
  impl MeasureKind { pub const ALL: [MeasureKind; 4]; }
  #[derive(Clone, Debug)]
  pub struct Measurement { pub id: u64, pub kind: MeasureKind, pub points: Vec<MeasurementEndpoint> }
  impl Measurement {
      /// None when any vertex no longer resolves.
      pub fn world_points(&self, scene: &Scene) -> Option<Vec<DVec3>>;
      pub fn world_distance(&self, scene: &Scene) -> Option<f64>; // first to last of a Distance; kept for its callers
  }
  // scene_file.rs
  pub struct MeasurementDto {
      pub first: EndpointDto,
      pub second: EndpointDto,
      #[serde(default)] pub kind: MeasureKind,
      #[serde(default)] pub more: Vec<EndpointDto>,
  }
  ```
- `world_ends` is removed; callers use `world_points`.
- Every place that checks `first`/`second` cloud ids checks all `points`.
- `validate` checks `more[j]` like the two ends (field path
  `measurements[i].more[j].<field>`) and rejects a measure whose point count
  does not fit its kind: Distance and Height exactly 2, Polyline at least 2,
  Area at least 3 (`measurements[i].more: <kind> needs …`).
- `relocate` rewrites `more[j].source_identity` too.

- [ ] **Step 1: Write the failing tests**
  - `old_measurements_load_as_distances` (scene_file.rs): JSON of `sample()`'s
    measurement with `kind` and `more` removed deserializes to
    `kind == MeasureKind::Distance`, `more.is_empty()`.
  - `polyline_measurement_round_trips` (scene_file.rs): a `MeasurementDto`
    with `kind: Polyline`, `more: vec![endpoint(1), endpoint(2)]` survives
    `save_atomic` and load unchanged; the saved JSON still has `first` and
    `second` keys.
  - Extend `validation_rejects_bad_records_with_field_context`: a bad
    `more[0].node_name` → error contains `measurements[0].more[0].node_name`;
    an Area with no `more` → error contains `measurements[0].more`.
  - `closing_a_cloud_drops_a_polyline_through_it` (scene.rs tests,
    `two_cloud_scene`): a Polyline with vertices on cloud 0, cloud 1, cloud 0;
    close cloud 1 → `measurements.is_empty()`.
  - Update every existing `Measurement { id, first, second }` in
    `measurements.rs` tests and `scene_roundtrip.rs` to
    `Measurement { id, kind: MeasureKind::Distance, points: vec![a, b] }`;
    `world_ends` asserts become `world_points` (same values).
  - `scenes_round_trip_relink_and_keep_missing_clouds` (scene_roundtrip.rs):
    also add a Height measure; after reload its `kind == Height` and its two
    points resolve to the same world positions.
- [ ] **Step 2: Run** `cargo test -p cirrus-app -- old_measurements polyline_measurement validation_rejects closing_a_cloud_drops scenes_round_trip` — expected FAIL (compile errors on `kind` / `points`).
- [ ] **Step 3: Implement** per Interfaces. `snapshot` writes `points[0]`,
  `points[1]`, then `points[2..]` into `more`; `scene_from_file` chains them
  back.
- [ ] **Step 4: Run** the gate — expected PASS.
- [ ] **Step 5: Commit** `feat: store measure kinds and vertex lists in the scene file`.

### Task 2: Length, area and height maths and labels

**Files:**
- Modify: `crates/cirrus-app/src/measurements.rs`

**Interfaces:**
- Consumes: `MeasureKind` (Task 1).
- Produces:
  ```rust
  pub fn path_length(points: &[DVec3], closed: bool) -> f64;
  /// |Newell vector| of the closed polygon, relative to points[0]; 0 for < 3 points.
  pub fn newell_area(points: &[DVec3]) -> f64;
  /// (|Δz|, horizontal distance) between two points.
  pub fn height(a: DVec3, b: DVec3) -> (f64, f64);
  /// Viewport label: "#n · 3.210" (Distance, Polyline), "#n · 41.206" (Area),
  /// "#n · Δz 3.204" (Height); a selected Distance adds "\n" + delta_text.
  pub fn measure_label(number: usize, kind: MeasureKind, points: &[DVec3], selected: bool) -> String;
  /// Measures row: "#1 3.210", "#4 23.418 · 5 legs", "#5 41.206 · perimeter 27.100",
  /// "#6 Δz 3.204 · horizontal 1.250". Legs = points − 1; 3 decimals throughout.
  pub fn measure_row(number: usize, kind: MeasureKind, points: &[DVec3]) -> String;
  ```
- `measure_label`'s old `(number, ends, selected)` signature goes; its caller
  in `app.rs` (marks ~2687) passes `MeasureKind::Distance` until Task 4.

- [ ] **Step 1: Write the failing tests** (measurements.rs)
  - `newell_area_of_a_unit_square_at_any_tilt`: unit square in XY → 1;
    rotated by `DQuat::from_euler(EulerRot::XYZ, 0.3, -0.7, 1.1)` and
    translated by `(500_000.0, 4_000_000.0, 40.0)` → `(area - 1.0).abs() < 1e-9`;
    vertex order reversed → same; 2 points → 0.
  - `newell_area_of_an_l_shape`: `(0,0) (2,0) (2,1) (1,1) (1,2) (0,2)` → 3.
  - `path_length_open_and_closed`: `(0,0,0) (3,0,0) (3,4,0)` → open 7, closed 12.
  - `height_gives_dz_and_horizontal`: `(0,0,1)`, `(3,4,4.204)` →
    `(3.204, 5.0)` within 1e-12; order swapped → same.
  - Update `measure_label_formats`: Distance case unchanged (`#3 · 5.000`,
    selected adds the delta line); Polyline `#4 · 7.000`; Area (unit square)
    `#5 · 1.000`; Height `#6 · Δz 3.204`; selected non-Distance has no `\n`.
  - `measure_row_formats`: the four row strings above for
    `(0,0,0) (3,0,0)`, the 3-4 path (`#4 7.000 · 2 legs`), the unit square
    (`#5 1.000 · perimeter 4.000`) and the height pair
    (`#6 Δz 3.204 · horizontal 5.000`).
- [ ] **Step 2: Run** `cargo test -p cirrus-app -- newell_area path_length height_gives measure_label measure_row` — expected FAIL.
- [ ] **Step 3: Implement** per Interfaces.
- [ ] **Step 4: Run** the gate — expected PASS.
- [ ] **Step 5: Commit** `feat: add polyline length, Newell area and height maths`.

### Task 3: Measure modes, commands and picking

**Files:**
- Modify: `crates/cirrus-app/src/measurements.rs` (`MeasurementTool`)
- Modify: `crates/cirrus-app/src/commands.rs` (`Command::MeasureMode`, label
  ~114, icon ~223, Tools menu ~377, `RAIL_GROUPS` ~499, `member_id` ~535,
  test lists ~660, ~705, ~769)
- Modify: `crates/cirrus-app/src/app.rs` (`run_command` next to
  `TransformMode` ~1834, `measure_pick` ~1567, `measure_finish` new,
  `ClearSelection` gate ~1701 and arm ~1798, `tool_hint` ~2373, pending
  marks ~2669)
- Modify: `crates/cirrus-app/src/app/panels.rs` (`handle_shortcuts` Backspace
  ~303 and Enter, `tool_rail` active ~513, options bar next to Transform's
  switch ~714, `command_tooltip` ~2062)
- Modify: `crates/cirrus-app/src/layout.rs` (test ~298: `"measure": "area"`
  is now a known id; use `"measure": "perimeter"`)
- Modify: `crates/cirrus-app/src/theme.rs` (`fonts_cover_app_symbols` list:
  `LINE_SEGMENTS`, `ARROWS_VERTICAL`)
- Modify: `crates/cirrus-app/tests/ui_snapshots.rs` (`rail_flyout_measure`
  clicks the rail label `Distance`)

**Interfaces:**
- Consumes: `MeasureKind`, `Measurement` (Task 1).
- Produces:
  ```rust
  // measurements.rs
  #[derive(Default)]
  pub struct MeasurementTool { pub kind: MeasureKind, pub pending: Vec<MeasurementEndpoint> }
  impl MeasurementTool {
      /// Distance/Height complete on the second point. Polyline/Area push; a
      /// point on the same record as the last vertex calls `finish`.
      pub fn click(&mut self, endpoint: MeasurementEndpoint) -> Option<Measurement>;
      /// Polyline ≥ 2, Area ≥ 3 vertices: takes them as a measure; else None, pending kept.
      pub fn finish(&mut self) -> Option<Measurement>;
      /// Drops the last vertex; false when none.
      pub fn pop(&mut self) -> bool;
      pub fn cancel(&mut self);
      /// Changes mode; drops pending vertices when the kind changes.
      pub fn set_kind(&mut self, kind: MeasureKind);
  }
  // commands.rs
  Command::MeasureMode(MeasureKind) // labels "Distance", "Polyline", "Area", "Height";
  // icons RULER, LINE_SEGMENTS, POLYGON, ARROWS_VERTICAL; member ids
  // "distance", "polyline", "area", "height"; Tools menu: Measure, then the
  // four modes, then Inspect point.
  // app.rs
  fn measure_finish(&mut self); // finish() → scene.add_measurement
  ```
- `run_command(MeasureMode(kind))`: `self.measure.set_kind(kind);
  self.set_tool(Tool::Measure)`.
- `tool_rail`: `Tool::Measure => Command::MeasureMode(self.measure.kind)`.
  `command_tooltip`: `MeasureMode(_)` shows `Tool(Measure)`'s key, as
  `TransformMode(_)` does.
- Keys (after the `text_focus` return): Backspace in `Tool::Measure` runs
  `self.measure.pop()` and falls back to `Command::DeleteSelection` when it
  returns false; Enter in `Tool::Measure` runs `measure_finish`.
- Esc: every `measure.pending.is_some()` becomes `!measure.pending.is_empty()`;
  `ClearSelection` drops all pending vertices. The pending chain is cancelled
  when any vertex stops resolving (~2669).
- Options bar (tool Measure): one `selectable_label` per `MeasureKind::ALL`
  item, labelled by `Command::MeasureMode(kind).label()`, running the command.
- `tool_hint` for Measure: missed → `No displayed point there · click again`;
  no pending → `Click the first point`; Distance or Height with one →
  `Click the second point · Esc cancels`; Polyline or Area with some →
  `Click the next point · Enter finishes · Backspace removes the last · Esc cancels`.

- [ ] **Step 1: Write the failing tests**
  - `polyline_clicks_finish_on_a_repeat_or_enter` (measurements.rs): kind
    Polyline; click a, b, c → None each; click c again → `Some` with
    `points == [a, b, c]`, pending empty. Again a, b then `finish()` → 2 points.
  - `area_needs_three_vertices`: kind Area; a, b, then b again → None,
    pending `[a, b]`; `finish()` → None; c, `finish()` → 3 points, kind Area.
  - `pop_and_set_kind`: Polyline a, b; `pop()` → true, pending `[a]`;
    `pop()` → true; `pop()` → false; a, then `set_kind(Height)` → pending
    empty; `set_kind(Height)` again with pending keeps it.
  - `height_completes_on_the_second_point`: kind Height, a, b → kind Height,
    2 points.
  - Update `second_click_completes_and_escape_rejects_late_hits` to the `Vec`
    pending.
  - `shift_m_cycles_measure_modes` (panels.rs, after `shift_l_cycles_select`):
    from Navigate, Shift M four times → tool Measure with kind Polyline, Area,
    Height, then tool Inspect.
  - `backspace_and_enter_edit_the_unfinished_measure` (app.rs tests, scene
    from `two_cloud_scene` pattern used by `measure_from_here_starts_fresh`):
    tool Measure, kind Polyline, three pending vertices; Backspace → 2;
    Enter → one measurement, kind Polyline, 2 points; Backspace with nothing
    pending and a pending point selection → selection's delete runs (scene
    selection cleared, as `DeleteSelection` does today).
  - `escape_drops_the_whole_chain`: three pending vertices, run
    `Command::ClearSelection` → pending empty, no measurement added.
  - `layout` test: `"measure": "area"` now parses to
    `MeasureMode(MeasureKind::Area)`; the unknown-id case uses `perimeter`.
  - commands.rs tests (`rail_members_have_icons_labels_and_ids`,
    `rail_members_are_in_menus_once`, `icons_are_unique_…`,
    `every_command_in_one_menu`) pass with the new members in their lists.
- [ ] **Step 2: Run** `cargo test -p cirrus-app -- polyline_clicks area_needs pop_and_set height_completes second_click shift_m_cycles backspace_and_enter escape_drops layout rail_members every_command` — expected FAIL.
- [ ] **Step 3: Implement** per Interfaces.
- [ ] **Step 4: Run** the gate — expected PASS.
- [ ] **Step 5: Commit** `feat: add Polyline, Area and Height modes to the Measure tool`.

### Task 4: Viewport paths, labels and Measures rows

**Files:**
- Modify: `crates/cirrus-app/src/viewport.rs` (`MeasureMark` ~58,
  `paint_measurements` ~672)
- Modify: `crates/cirrus-app/src/app.rs` (marks ~2687)
- Modify: `crates/cirrus-app/src/app/panels.rs` (`measurements_section` ~1682)
- Modify: `crates/cirrus-app/src/measurements.rs` (`mark_path`)

**Interfaces:**
- Consumes: `world_points` (Task 1), `measure_label`, `measure_row` (Task 2),
  `MeasurementTool.pending` (Task 3).
- Produces:
  ```rust
  // viewport.rs
  pub struct MeasureMark { pub path: Vec<DVec3>, pub closed: bool, pub label: String, pub selected: bool }
  // measurements.rs
  /// What the viewport draws: the points, Area closed, Height as [higher, elbow, lower].
  pub fn mark_path(kind: MeasureKind, points: &[DVec3]) -> (Vec<DVec3>, bool);
  ```
- `paint_measurements` strokes each segment of `path` (plus last→first when
  `closed`), rings every vertex, and puts a non-empty label at the midpoint of
  the last drawn segment (a one-point path: none). Colours unchanged
  (`MEASURE`, `SKY` when selected).
- Pending vertices draw as one open mark with an empty label.
- `measurements_section`: hint `Measure tool (M): Distance, Polyline, Area or
  Height. Values in source units.`; row text `measure_row`; the delta line
  under Distance rows only; `#N unavailable` unchanged.

- [ ] **Step 1: Write the failing tests**
  - `mark_path_shapes` (measurements.rs): Area of 3 points → same points,
    closed; Height `(0,0,1)`, `(3,4,4)` → `[(3,4,4), (0,0,4), (0,0,1)]`, open;
    Height with the higher point first gives the same path.
  - `measures_rows_name_their_kind` (panels.rs kittest, pattern of
    `measure_tool_focuses_measures` in dock.rs): scene with a Polyline of 3
    points and a Height on `two_cloud_scene` → labels starting `#1 ` and
    containing `· 2 legs`, and `#2 Δz `; no `Δx` line under the Height row.
  - Extend `markers_project_near_large_offsets` to a three-point path.
- [ ] **Step 2: Run** `cargo test -p cirrus-app -- mark_path_shapes measures_rows markers_project` — expected FAIL.
- [ ] **Step 3: Implement** per Interfaces.
- [ ] **Step 4: Run** the gate — expected PASS.
- [ ] **Step 5: Commit** `feat: draw and list polyline, area and height measures`.

### Task 5: Design system, divergence, manual and snapshots

**Files:**
- Modify: `docs/design/design-system.md` (§5 icon map ~202: Distance,
  Polyline, Area, Height rows; §9 tool states ~435 and Measures list ~440:
  Polyline, Area, Height labels and row text; §13 keyboard map ~524: Enter,
  Backspace in Measure; §16 grouped rail ~733: Measure (Distance, Polyline,
  Area, Height, Inspect point))
- Modify: `docs/design/divergences.md` (next free row, D-130 at writing:
  "Measure modes and labels" — no undo step per measure, no unit suffix,
  label at the last segment's midpoint; ruling `revise design (agent, owner
  to confirm)`)
- Modify: `docs/site/src/tools/measure.md` (the four modes, picking keys,
  area on the best-fit plane, Measures rows), `docs/site/src/interface.md`
  (~63 rail table, ~77 Shift M), `docs/site/src/keyboard.md` (~55, ~75:
  Enter and Backspace in Measure)
- Refresh: `crates/cirrus-app/tests/snapshots/rail_flyout_measure.png`, copy
  to `docs/site/src/images/rail_flyout_measure.png`
- Modify: `docs/README.md` (plan 08 row in the plans table),
  `docs/plans/done/round-06/PROGRESS.md`

- [ ] **Step 1: Refresh** `UPDATE_SNAPSHOTS=1 cargo test -p cirrus-app --test ui_snapshots -- --ignored rail_flyout_measure`
  and inspect the PNG (five members, the three new icons render, no tofu).
- [ ] **Step 2: Edit** the docs.
- [ ] **Step 3: Gate** — expected PASS; then `cargo test -p cirrus-app -- --ignored`
  (known ignored failures: `performance_popover`, two Potree tests needing
  `tests/fixtures/external/lion.octree`).
- [ ] **Step 4: Commit** `docs: describe polyline, area and height measures`.
- [ ] **Owner, real app:** measure a room's floor area by clicking its
  corners and double-clicking the last; a storey height with Height; a wall
  run with Polyline, Backspace one vertex, Enter; save, reopen, all three
  listed.
