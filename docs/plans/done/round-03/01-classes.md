# Plan 01 — Classification foundation

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Carry the source LAS classification into the octree, show it with a
Classification colour mode, and give the scene a class table with colour,
visibility and export toggles.

**Architecture:** The converter stores classification as an optional `uint8`
octree attribute with a 256-bin histogram in `metadata.json`; the reader
decodes it per node; the renderer uploads a per-point class index and reads
colour and visibility from a palette storage buffer; the app owns a
scene-wide class table and persists it in scene format version 2.

**Tech Stack:** Rust workspace, `las` 0.11, wgpu (WGSL), eframe/egui.

**Spec:** [editing-classes-design.md](../../../specs/done/round-03/editing-classes-design.md),
sections 5.1, 5.3, 7.4 (class index on the GPU), 8 and 10 (class table only).
Edit layers, tools, filters and export are plans 02–04.

## Global Constraints

- Class table index (`u16`) is separate from the LAS code. **Index space
  decided here:** indices 0–255 are the LAS codes themselves; indices ≥ 256
  are reserved for deletion classes (plan 02). Plan 01 palettes have exactly
  256 entries.
- Standard classes always present: 1 Unclassified, 2 Ground, 3 Low
  Vegetation, 4 Medium Vegetation, 5 High Vegetation, 6 Building, 7 Low
  Noise, 18 High Noise. Code 0 displays under Unclassified and exports as 0.
- Source codes other than the standard ones are registered from the octree
  histogram, named from the LAS 1.4 R15 table for 0–22 and `Class N`
  otherwise. User classes take the lowest free code in 64–255.
- Toggling class visibility or colour must not reload or re-upload points.
- Visibility applies in every colour mode.
- Scene format version 2; version 1 files open with the default class table.
- **Spec deviation:** the octree `metadata.json` version stays `"2.0"`.
  Potree 2.0 already allows a `classification` attribute (Potree's own
  converter writes one), so its presence is the signal. Section 8 of the spec
  is amended in Task 1.
- Gate: `cargo fmt --all --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace`; GPU tests `#[ignore]`d, run with `-- --ignored`.

## Review Focus

1. LAS whose points are all class 0 → histogram has one bin, every point shows
   as Unclassified, no empty-table panic. (Task 1 and Task 3 tests.)
2. Octree converted before Round 03 (no attribute) → class index 0 for every
   point, Classification radio disabled with a hint to use **Rebuild cache**.
   (Task 3 test, Task 4 smoke.)
3. Merging a LAS with a PLY → classification dropped by `AttributeSet::intersect`,
   like RGB. (Task 1 test.)
4. All classes hidden → nothing drawn and picking returns no hit. (Task 2 GPU
   test.)
5. Scene v2 with a user class no loaded cloud uses → class kept on save and
   reopen. (Task 3 round-trip test.)

---

### Task 1: Classification through the converter and reader (`cirrus-core`)

**Files:**
- Modify: `crates/cirrus-core/src/source/mod.rs` (`SourceInfo`, `PointBatch`, `AttributeSet`)
- Modify: `crates/cirrus-core/src/source/las.rs:125-193`
- Modify: `crates/cirrus-core/src/format/layout.rs` (`RecordLayout`, test at :194)
- Modify: `crates/cirrus-core/src/convert/chunker.rs:244-361,526-554` (`AttrStats`, record write)
- Modify: `crates/cirrus-core/src/reader/node_data.rs` (`NodeData`, `decode`)
- Modify: literal sites listed by `cargo build` (prefer `..Default::default()` where the type derives `Default`)
- Modify: `docs/specs/done/round-03/editing-classes-design.md` section 8 (version stays `"2.0"`)
- Test: `crates/cirrus-core/tests/convert_roundtrip.rs`, `layout.rs` and `node_data.rs` unit tests

**Interfaces:**
- Produces:
  - `SourceInfo.has_classification: bool`
  - `PointBatch.classification: Option<Vec<u8>>`
  - `AttributeSet.classification: bool`; `to_attributes()` appends `Attribute::new("classification", AttributeType::Uint8, 1)` last when set
  - `RecordLayout.classification: Option<usize>` (byte offset)
  - `RecordLayout::set_classification(&self, record: &mut [u8], code: u8)` (no-op when `None`)
  - `NodeData.classification: Option<Vec<u8>>`
  - Metadata attribute `classification` with `min`/`max` and `histogram` of 256 counts

- [ ] **Step 1: Write failing tests**
  - `layout.rs`: rename `unknown_attribute_shifts_later_offsets_and_is_not_an_extra` to `classification_attribute_gets_an_offset`; assert `record_size == 21`, `classification == Some(18)`, `intensity == Some(19)`, `extras.is_empty()`. Add `other_uint8_attribute_is_still_skipped` using name `"return_number"`: offset advances, not an extra.
  - `node_data.rs`: `decode_reads_classification` — layout with classification, records written with codes `[2, 6, 18]` through `set_classification`, `decode` returns `Some(vec![2, 6, 18])`; a layout without it returns `None`.
  - `convert_roundtrip.rs`: `las_classification_survives_conversion` — write a LAS with the `las` crate, 4 points classes `[2, 6, 6, 18]`; convert; metadata has attribute `classification` with `histogram[2] == 1`, `histogram[6] == 2`, `histogram[18] == 1`, sum 4; decoding every node yields the same multiset of codes.
  - `convert_roundtrip.rs`: `merge_with_ply_drops_classification` — LAS plus PLY input, output metadata has no `classification` attribute.
  - `convert_roundtrip.rs`: `all_zero_classification_has_one_bin` — 3 points class 0; `histogram[0] == 3`, all other bins 0.

- [ ] **Step 2: Run and see them fail**
  Run: `cargo test -p cirrus-core classification`
  Expected: compile errors for the missing fields, then FAIL.

- [ ] **Step 3: Implement**
  - LAS reader: `has_classification: true`; push `u8::from(point.classification)` per point. E57 and PLY: `false`, `None`.
  - `AttributeSet::intersect` treats `classification` like `rgb` (all sources must have it); `apply` drops the vector when not kept.
  - Chunker: after `write_record`, call `set_classification`; `AttrStats` counts a 256-bin histogram and min/max, written into the attribute.
  - `RecordLayout::from_attributes`: new arm for `"classification"` `Uint8` × 1.
  - `decode`: read one byte at the offset.
  - Amend spec section 8: replace the version-bump sentence with the deviation note from Global Constraints.

- [ ] **Step 4: Run tests and gate**
  Run: `cargo test -p cirrus-core && cargo clippy --workspace --all-targets -- -D warnings`
  Expected: PASS (the two Potree fixture tests fail only when `lion.octree` is absent, as before).

- [ ] **Step 5: Commit**
  `git commit -m "feat: carry LAS classification into the octree"` with the PROGRESS row.

### Task 2: Class index and palette in the renderer (`cirrus-render`)

**Files:**
- Modify: `crates/cirrus-render/src/types.rs:52-58` (`ColorMode`), add `ClassStyle`
- Modify: `crates/cirrus-render/src/gpu.rs` (`GpuPoint` :1808, `pack_node_range` :1823, vertex attrs :464-481, bind group layout :448, `Uniforms::new` mode map :1698, `POINT_BYTES`)
- Modify: `crates/cirrus-render/src/points.wgsl` (vertex input, colour switch :75-92, fragment discard next to the clip test :121)
- Modify: `crates/cirrus-render/src/engine.rs` (new setter)
- Test: `gpu.rs` unit tests; `crates/cirrus-render/tests/gpu.rs` (ignored); `tests/common/mod.rs` helper

**Interfaces:**
- Consumes: `NodeData.classification` (Task 1).
- Produces:
  - `ColorMode::Classification` (flags.x = 4)
  - `pub struct ClassStyle { pub color: [u8; 3], pub visible: bool }` (re-exported from `cirrus_render`)
  - `ViewerEngine::set_class_styles(&mut self, styles: &[ClassStyle; 256])` — writes the palette buffer only
  - `GpuPoint.class_index: u32` (36-byte stride; `POINT_BYTES` follows `size_of`)
  - `tests/common`: `pub fn classified_octree(points: &[([f64; 3], u8)]) -> TestOctree`

- [ ] **Step 1: Write failing tests**
  - `pack_node_range_copies_class_index`: node data with classification `[2, 6]` packs `class_index` `[2, 6]`; no classification packs `[0, 0]`.
  - `classification_mode_sets_flag_four`: `Uniforms::new` with `ColorMode::Classification` has `flags[0] == 4`.
  - Ignored GPU test `class_palette_colours_and_hides_points`: `classified_octree` with one point class 2 left of centre and one class 6 right of centre; palette 2 → pure red, 6 → pure green; Classification mode renders a red pixel and a green pixel; `set_class_styles` with 6 hidden renders only red **without any new upload** (`RenderStats` pending uploads stay 0); in RGB mode with 6 hidden the right point is still absent; with every class hidden, a pick at either point returns `None`.

- [ ] **Step 2: Run and see them fail**
  Run: `cargo test -p cirrus-render class` and `cargo test -p cirrus-render --test gpu class_palette -- --ignored`
  Expected: FAIL (missing items).

- [ ] **Step 3: Implement**
  - Palette: storage buffer of 256 `u32`, each `0xVVBBGGRR` packed (visible flag in the top byte), bound in the existing uniform bind group as a new binding visible to vertex and fragment stages.
  - WGSL: `@location(3) class_index: u32`; mode 4 takes the palette colour (gamma-encoded like the other modes); hidden classes are discarded in the fragment shader by the same mechanism as the clip test, so the pick pass excludes them too.
  - Engine starts with all 256 entries visible and grey `[170, 170, 170]`.

- [ ] **Step 4: Run tests and gate**
  Run: `cargo test -p cirrus-render && cargo test -p cirrus-render -- --ignored && cargo clippy --workspace --all-targets -- -D warnings`
  Expected: PASS on WARP.

- [ ] **Step 5: Commit**
  `git commit -m "feat: render per-point classes with a palette"` with the PROGRESS row.

### Task 3: Class table and scene format 2 (`cirrus-app`)

**Files:**
- Create: `crates/cirrus-app/src/classes.rs`
- Modify: `crates/cirrus-app/src/lib.rs` (module)
- Modify: `crates/cirrus-app/src/scene.rs` (`Scene` gets `classes: ClassTable`; `color_supported` :45, `ColorAvailability` :646-664 gain `classification`)
- Modify: `crates/cirrus-app/src/scene_file.rs` (`SCENE_VERSION = 2`, accept 1 and 2, `classes` field with `#[serde(default)]`, `ColorDto::Classification`)
- Test: `classes.rs` unit tests, `crates/cirrus-app/tests/scene_roundtrip.rs`, `scene_file.rs` version tests

**Interfaces:**
- Consumes: `ClassStyle`, `ColorMode::Classification` (Task 2); metadata histogram (Task 1).
- Produces:
  - `pub struct ClassEntry { pub code: u8, pub name: String, pub color: [u8; 3], pub visible: bool, pub export: bool, pub user: bool }`
  - `pub struct ClassTable` with:
    - `ClassTable::standard() -> Self`
    - `fn register_histogram(&mut self, histogram: &[i64])` — adds an entry for every non-zero bin not already present (bin 0 maps to the Unclassified entry)
    - `fn add_user(&mut self, name: &str, color: [u8; 3]) -> Option<u8>` — lowest free code in 64–255, `None` when full
    - `fn entries(&self) -> impl Iterator<Item = &ClassEntry>` ordered by code
    - `fn entry_mut(&mut self, code: u8) -> Option<&mut ClassEntry>`
    - `fn styles(&self) -> [ClassStyle; 256]` — absent codes visible grey; code 0 uses the Unclassified entry's style
  - `pub fn las_class_name(code: u8) -> String` (R15 names 0–22, else `Class N`)

- [ ] **Step 1: Write failing tests**
  - `standard_table_has_eight_classes`: codes `[1, 2, 3, 4, 5, 6, 7, 18]`, all visible and exported, none `user`.
  - `histogram_registers_source_codes`: histogram with bins 0, 2, 9, 40 non-zero adds `9 "Water"` and `40 "Class 40"`, no duplicate 2, no entry 0.
  - `user_class_takes_lowest_free_code`: histogram registers 64; `add_user` returns 65, then 66; with 64–255 full returns `None`.
  - `styles_map_code_zero_to_unclassified`: hide Unclassified → `styles()[0].visible == false` and `styles()[1].visible == false`.
  - `color_availability_needs_classification_attribute`: metadata without the attribute → `classification == false`; with it → `true`.
  - Round trip: scene with a hidden class, a recoloured class and an unused user class `70 "Rubble"` saves as version 2 and reopens equal; a version 1 file opens with `ClassTable::standard()`; version 3 is rejected with the existing error text pattern.

- [ ] **Step 2: Run and see them fail**
  Run: `cargo test -p cirrus-app classes` and `cargo test -p cirrus-app --test scene_roundtrip`
  Expected: FAIL.

- [ ] **Step 3: Implement** the table, the serde DTO (`ClassDto` mirroring `ClassEntry`), version handling, and `register_histogram` on cloud open for every cloud whose metadata has the attribute. Push `styles()` to the engine whenever the table changes and after an engine rebuild.

- [ ] **Step 4: Run tests and gate**
  Run: `cargo test --workspace && cargo clippy --workspace --all-targets -- -D warnings`
  Expected: PASS.

- [ ] **Step 5: Commit**
  `git commit -m "feat: add the scene class table and scene format 2"` with the PROGRESS row.

### Task 4: Classes panel and Classification mode (`cirrus-app` UI)

**Files:**
- Modify: `crates/cirrus-app/src/app/panels.rs` (`color_choices` :881-909; new collapsible **Classes** section after **Display**)
- Test: none automated beyond Task 3; manual smoke below.

**Interfaces:**
- Consumes: `ClassTable` API (Task 3).

- [ ] **Step 1: Implement**
  - `color_choices`: radio `"Classification"` inside `add_enabled_ui(availability.classification)`; disabled hint: `"No classification in this cloud. Rebuild cache to import it from a LAS source."`
  - **Classes** section: one row per entry — visibility checkbox, colour button, code, name (text edit only for `user` entries), export checkbox; a `"+ Add class"` button opening name and colour fields; a full table shows `"No free class codes (64–255)."`
  - Every change marks the scene dirty and pushes styles to the engine.

- [ ] **Step 2: Gate**
  Run: `cargo fmt --all --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace`
  Expected: PASS.

- [ ] **Step 3: Manual smoke** (needs a display with working capture; WARP-over-RDP screenshots are stale)
  Convert `EXTERIOR_COMPLETO__REV02.las`; Classification mode shows class colours; hiding Ground hides it in RGB mode too, instantly; add user class "Rubble" → code 64 or next free; save, reopen, table unchanged; an old octree shows the disabled hint.

- [ ] **Step 4: Commit**
  `git commit -m "feat: add the classes panel"` with the PROGRESS row (status `smoke pending` until the manual check passes).
