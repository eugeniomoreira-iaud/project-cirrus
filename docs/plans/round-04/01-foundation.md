# Plan 01 — Design foundation and the check harness

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Put the design system in the repository, make the app use its colour tokens, type and icon sizes in a light chrome, give it its window icon, and build the snapshot and conformance checks that every later plan of the round uses.

**Architecture:** `docs/design/design-system.md` is the canonical rule set; `theme.rs` mirrors its token tables as constants and a unit test keeps the two equal. `egui_kittest` renders the app headlessly to PNG snapshots for the check phase. A dev-time Python script generates the ring mark at each optical size from the board's parameters.

**Tech Stack:** Rust, eframe/egui 0.33.3, egui-phosphor 0.11, new dev-dependency `egui_kittest` 0.33; Python 3 with Pillow (dev-time only, already on the dev machine).

**Spec:** [design-system-adoption-design.md](../../specs/round-04/design-system-adoption-design.md)

## Global Constraints

- Colour tokens (name, hex). Code tokens, all in `theme.rs` as `pub const NAME: Color32`:
  - Neutrals: `INK` #1F2328, `INK_2` #3D444C, `INK_3` #4B535C, `MUTED` #8A939E, `LINE` #C9CED6, `DIVIDER` #E4E7EB, `HOVER` #EEF0F3, `CANVAS` #F4F5F7, `SURFACE` #FFFFFF.
  - Accent: `ACCENT` #2F6FED, `ACCENT_TEXT` #1D4FB8, `SELECTED` #DCE7FD, `SELECTED_LINE` #9DB8F5, `SKY` #8FB3FF, `CIRRUS_BLUE` #163C8C.
  - Status: `OK` #15803D, `WARNING` #B45309, `WARNING_FILL` #FFFBEB, `ERROR` #B91C1C, `ERROR_FILL` #FEF2F2.
  - Viewport: `VIEWPORT` #20252B, `PENDING` #FB923C, `GUIDE` #FDBA74, `MEASURE` #FACC15, `AXIS_X` #F87171, `AXIS_Y` #4ADE80, `AXIS_Z` #60A5FA.
- Data colours (registration pairs #4D7C0F, #DB2777, #0F766E; class swatches; annotation #6D28D9) are documented but are not code tokens.
- Text tokens on white must reach 4.5:1; `MUTED` and lighter are for borders, icons and disabled text only.
- Type: Inter Regular and Inter SemiBold (UI), JetBrains Mono Regular (numbers, coordinates), Roboto Slab Bold (wordmark only). Sizes: 11 small and label caps, 12 chrome (body, buttons, monospace), 13 help text, 14 dialog and section titles (SemiBold), 18 identity (Roboto Slab).
- Icon sizes: 16 px in chrome, 20 px on the tool rail.
- Radius: 4 fields, chips, keys; 6 buttons and tool buttons; 8 menus and popovers; 10 dialogs. Spacing grid 4 px.
- Inter and JetBrains Mono are SIL OFL 1.1, Roboto Slab is Apache License 2.0; each font file ships with its licence text.
- Downloads (font files) need the owner's yes in chat before they happen; state file names, source URL and sizes when asking.
- No colour literal in `crates/cirrus-app/src` outside `theme.rs` except the allow-list in Task 3.
- Divergence log row format: `| ID | Plan | Board / section | Design says | App does | Cause | Decision | Commit |`; causes `egui`, `behaviour`, `performance`, `data`, `design error`, `missing feature`; decisions `fix app`, `revise design`, `defer`, `won't fix`, or empty until the owner decides.
- Gate per AGENTS.md on every task; snapshot tests run with `cargo test -p cirrus-app --test ui_snapshots -- --ignored`.
- Update `docs/plans/round-04/PROGRESS.md` (status, short SHA) in each task's commit.

## Review Focus

- Light chrome around dark data: text painted on the viewport (view cube labels) must stay readable on `VIEWPORT`, not inherit dark `INK` from the light visuals. Task 3 test `viewport_text_uses_light_ink`.
- Selected state readability: `selectable_label` text on `SELECTED` must be `ACCENT_TEXT`, not white (egui's default selection stroke). Task 3 test `selection_reads_on_tint`.
- Missing glyphs: Inter lacks phosphor's private-use icons and some symbols the app prints ("—", "…", "≥", "⌄"). Icons and these symbols must still render. Task 4 test `fonts_cover_app_symbols`.
- HiDPI: snapshots at `pixels_per_point` 1.0 and 1.5 so blurry icons or clipped text at 150 % show up. Task 1 snapshot set.
- Disabled and error colours: `warn_fg_color` and `error_fg_color` now come from `WARNING` and `ERROR`; rows that relied on the dark theme's bright red and yellow must still be visible on white. Covered by the Task 6 check, rows logged.

---

### Task 1: Snapshot harness and the "before" record

**Files:**
- Modify: `crates/cirrus-app/Cargo.toml` (`[dev-dependencies] egui_kittest = { version = "0.33", features = ["wgpu", "snapshot", "eframe"] }`)
- Create: `crates/cirrus-app/tests/ui_snapshots.rs`, `crates/cirrus-app/tests/snapshots/*.png`
- Modify: `docs/plans/round-04/PROGRESS.md`

**Interfaces:**
- Produces: `fn harness(ppp: f32) -> egui_kittest::Harness<'static, CirrusApp>` in `ui_snapshots.rs`: `Harness::builder().with_size(egui::vec2(1440.0, 900.0)).with_pixels_per_point(ppp).build_eframe(|cc| CirrusApp::new(cc))`, then `run()`. Later plans add one `#[ignore]` test per screen state using it.

- [ ] **Step 1: Spike.** Add the dev-dependency and `#[test] #[ignore] fn empty_workspace()` that builds `harness(1.0)` and calls `harness.snapshot("empty_workspace")`, plus `empty_workspace_150` at 1.5. `egui_kittest` must resolve to the egui 0.33.3 line already in `Cargo.lock`; if it pulls a second egui, stop and log it.
- [ ] **Step 2: Run** `$env:UPDATE_SNAPSHOTS=1; cargo test -p cirrus-app --test ui_snapshots -- --ignored` — Expected: PASS and two PNGs under `crates/cirrus-app/tests/snapshots/`. Open them: the current dark chrome with the empty-scene text. A viewport showing the "could not initialize the wgpu renderer" message is acceptable (headless has no render state).
- [ ] **Step 3: Fallback, only if Step 1 cannot build `CirrusApp` headlessly.** Remove the dev-dependency; instead add a Debug-mode-only status-bar button "Save screenshot" that sends `egui::ViewportCommand::Screenshot` and writes the returned `ColorImage` as PNG to the dev log folder (`diagnostics` already knows the folder; `png` is already a workspace dependency of `cirrus-render`, add it to `cirrus-app`). Note the switch in the PROGRESS row. The check phase then uses real-app screenshots only.
- [ ] **Step 4: Gate.** Commit `test: add UI snapshot harness` with the PNGs (the "before" record) and the PROGRESS row.

### Task 2: Canonical design system and divergence log (primary agent)

This task needs the design artifact, which only the primary agent can read (artifact slug `fff3f9b1-4f4e-4f08-8091-befe5c8b3703`, files `project/*.dc.html`). Do not delegate it.

**Files:**
- Create: `docs/design/design-system.md`, `docs/design/divergences.md`

**Interfaces:**
- Produces: in `design-system.md`, the colour tokens as tables whose header row is exactly `| Token | Hex | Use |`, token cells in backticks with the `theme.rs` constant name (`` `INK_2` ``), hex cells `#RRGGBB`. Data colours use a table headed `| Data colour | Hex | Use |`, which the Task 3 test ignores.

- [ ] **Step 1:** Read each board and transcribe its rules into `design-system.md`, one section per board area, in this order: principles (00), colour tokens (Global Constraints values), type, spacing, radius and chrome sizes (04), icon map (04: design glyph id, label, phosphor constant from `egui_phosphor::regular`, shortcut; mark glyphs with no close phosphor match), layout regions (01), menus and context menus (03), select-first flow (02), tool states and viewport overlays (09: which token each overlay uses; clip box and pivot use `SKY`, lasso and plane use `PENDING`, highlighted measure uses `SKY`), dialogs (05), empty, progress and error states (06), status indicators (performance indicator: OK / Slow / Memory low with their shapes), keyboard map (04), brand (08: mark parameters per optical size, wordmark, lockups, clear space). Link each section to its board name. Write rules, not descriptions: "Tool buttons are 32 × 32, radius 6, icon 20" not "the rail looks tidy".
- [ ] **Step 2:** Create `divergences.md` with the header row and one seed row per difference already known from the spec's section 4a that a later plan owns (menu bar, options bar, command palette, unbound T/C/I/R/Ctrl K/Ctrl E/Ctrl ,, renderer clear colour, renderer highlight colour, preferences dialog), each with cause and decision `defer` and the owning plan.
- [ ] **Step 3:** Commit `docs: add design system and divergence log` with the PROGRESS row.

### Task 3: Tokens, light visuals, conformance tests

**Files:**
- Modify: `crates/cirrus-app/src/theme.rs`, `crates/cirrus-app/src/viewport.rs`, `crates/cirrus-app/src/view_cube.rs`
- Create: `crates/cirrus-app/tests/conformance.rs`

**Interfaces:**
- Consumes: Task 2 token tables.
- Produces:
  - Every code token as `pub const NAME: Color32` (Global Constraints), and `pub const TOKENS: &[(&str, Color32)]` listing them all by name.
  - Removes `VIEWPORT_BACKGROUND`, `CLIP_BOX`, `PIVOT`; callers use `VIEWPORT`, `SKY`, `SKY`. Lasso and plane strokes use `PENDING`; highlighted measures use `SKY`; measures use `MEASURE`.
  - `pub fn viewport_text() -> Color32` returning `SURFACE`, used for view cube face labels (the cube stops reading text colour from `visuals`). Measure labels keep their line colour (`MEASURE` or `SKY`).
  - `install(ctx)`: `ctx.set_theme(egui::Theme::Light)`, `ctx.style_mut_of(egui::Theme::Light, ...)` from `Visuals::light()` with: `panel_fill`, `window_fill`, `extreme_bg_color` = `SURFACE`; `faint_bg_color` = `CANVAS`; `code_bg_color` = `HOVER`; `hyperlink_color` = `ACCENT_TEXT`; `warn_fg_color` = `WARNING`; `error_fg_color` = `ERROR`; `selection.bg_fill` = `SELECTED`, `selection.stroke` = 1 px `ACCENT_TEXT`; `text_cursor` stroke `ACCENT`; widgets: noninteractive bg `SURFACE`, stroke `DIVIDER`, fg `INK_2`; inactive weak_bg `SURFACE`, bg `HOVER`, stroke `LINE`, fg `INK_2`; hovered weak_bg and bg `HOVER`, stroke `LINE`, fg `INK`; active weak_bg and bg `SELECTED`, stroke `SELECTED_LINE`, fg `ACCENT_TEXT`; open as hovered. Radii per Global Constraints (widgets 6, menus 8, windows 10).
- Allow-list for the literal scan (file, line substring): `viewport.rs` `Color32::WHITE` (texture tint); `class_tree.rs` `Color32::from_rgb(` (class colours are data); `classes.rs` and `class_tree.rs` `[170` (default class grey); `panels.rs` `[0.82` (uniform point colour default, data).

- [ ] **Step 1: Write failing tests.**
  - `theme.rs` unit test `tokens_match_design_system`: `include_str!("../../../docs/design/design-system.md")`; collect rows of tables headed `| Token | Hex | Use |` as `(name, Color32)`; assert the set equals `TOKENS` exactly (same names, same values, no extras either side).
  - `theme.rs` unit test `selection_reads_on_tint`: after `install` on a fresh `egui::Context`, `style.visuals.selection.bg_fill == SELECTED` and `selection.stroke.color == ACCENT_TEXT`.
  - `theme.rs` unit test `viewport_text_uses_light_ink`: `viewport_text() == SURFACE` and contrast ratio of `SURFACE` on `VIEWPORT` ≥ 4.5 (WCAG relative luminance, written in the test).
  - `tests/conformance.rs` `no_colour_literals_outside_theme`: walk `crates/cirrus-app/src` (`std::fs`), for every `.rs` file except `theme.rs`, every line containing `Color32::from_rgb`, `Color32::from_rgba`, `Color32::from_gray`, `Color32::WHITE`, `Color32::BLACK`, `Color32::RED`, `Color32::YELLOW`, `[170` or `[0.82` must match an allow-list entry; fail listing `file:line`.
  - `tests/conformance.rs` `icon_buttons_have_tooltips`: in `panels.rs` and `class_tree.rs`, every line that calls `icon_button(` passes a non-empty hint literal, and every `selectable_label(` whose label is an `icons::` constant is followed within 3 lines by `on_hover_text`. (A text check; precise enough for this codebase, `ponytail:` comment naming that ceiling.)
- [ ] **Step 2: Run** `cargo test -p cirrus-app tokens_match_design_system selection_reads_on_tint viewport_text_uses_light_ink` and `cargo test -p cirrus-app --test conformance` — Expected: FAIL (constants and functions missing).
- [ ] **Step 3: Implement** the Produces list. Fix any real hit the scan finds by moving the colour into `theme.rs`.
- [ ] **Step 4: Run** the tests and the gate — Expected: PASS.
- [ ] **Step 5: Snapshots.** `UPDATE_SNAPSHOTS=1` run of `ui_snapshots`; open the PNGs and confirm light chrome. Commit `feat: adopt design colour tokens and light chrome` with PNGs and the PROGRESS row.

### Task 4: Bundled fonts, type scale, icon sizes

**Files:**
- Create: `crates/cirrus-app/assets/fonts/Inter-Regular.ttf`, `Inter-SemiBold.ttf`, `JetBrainsMono-Regular.ttf`, `RobotoSlab-Bold.ttf`, and `OFL-Inter.txt`, `OFL-JetBrainsMono.txt`, `OFL-RobotoSlab.txt`
- Modify: `crates/cirrus-app/src/theme.rs`, `crates/cirrus-app/src/app/panels.rs` (`icon_text`, empty-state icon size), `crates/cirrus-app/src/viewport.rs` (measure label font), `crates/cirrus-app/src/view_cube.rs` (label font)

**Interfaces:**
- Produces in `theme.rs`:
  - `pub const SEMIBOLD: &str = "inter-semibold"`, `pub const SLAB: &str = "roboto-slab"` (egui `FontFamily::Name` keys).
  - `pub const ICON_CHROME: f32 = 16.0`, `pub const ICON_RAIL: f32 = 20.0`, `pub const ICON_EMPTY: f32 = 32.0`.
  - `pub fn label_caps(text: &str) -> egui::RichText` (11 px, `SEMIBOLD`, uppercase, `INK_3`) for section labels such as the class tree's "CLASSES".
  - `install` font setup: Proportional = [Inter Regular, then egui defaults]; Monospace = [JetBrains Mono, then egui defaults]; `SEMIBOLD` = [Inter SemiBold, Inter Regular]; `SLAB` = [Roboto Slab Bold]; then `egui_phosphor::add_to_fonts` (it appends phosphor to Proportional, so icons keep working). Text styles: Small 11, Body 12, Button 12, Monospace 12, Heading 14 in `SEMIBOLD`.
  - `icon_text(icon)` takes a size: `icon_text(icon, size: f32)`; the tool rail passes `ICON_RAIL`, everything else `ICON_CHROME`.
  - Measure labels and view cube labels use `FontId::monospace(12.0)` and `FontId::proportional(11.0)`.

- [ ] **Step 1: Ask the owner** to approve the downloads: the four static TTFs and three OFL texts from the `google/fonts` GitHub repository (`ofl/inter`, `ofl/jetbrainsmono`, `ofl/robotoslab`; static instances from each family's `static/` folder, or the variable font instanced at the weights above if no static file exists), about 1.2 MB total. Download only after a yes.
- [ ] **Step 2: Write failing tests** in `theme.rs`:
  - `fonts_cover_app_symbols`: after `install`, `ctx.fonts(|f| f.has_glyphs(&FontId::proportional(12.0), "—…≥⌄×·"))` is true, and so is every phosphor constant used by `panels.rs` and `class_tree.rs` (list them in the test; Task 2's icon map has them).
  - `type_scale_matches`: `style.text_styles[&TextStyle::Body].size == 12.0`, Small 11, Heading 14 with family `Name(SEMIBOLD)`, Monospace family is `Monospace` at 12.
- [ ] **Step 3: Run** `cargo test -p cirrus-app fonts_cover_app_symbols type_scale_matches` — Expected: FAIL.
- [ ] **Step 4: Implement** with `include_bytes!` and `egui::FontData::from_static`.
- [ ] **Step 5: Run** the tests, the gate, and the snapshot update — Expected: PASS; PNGs show Inter and JetBrains Mono, icons intact at 1.0 and 1.5.
- [ ] **Step 6: Commit** `feat: bundle design fonts and type scale` with font files, OFL texts, PNGs and the PROGRESS row. Add the fonts and their licence to the third-party notice section of `README.md` if one exists; otherwise one line under its licence heading.

### Task 5: Ring mark assets and the window icon

**Files:**
- Create: `docs/design/brand/make_brand.py`, `docs/design/brand/ring-{512,128,64,48,32,24,16}.svg`, `docs/design/brand/cirrus.ico`, `crates/cirrus-app/assets/icon-256.png`
- Modify: `crates/cirrus-app/src/main.rs`

**Interfaces:**
- Produces: `make_brand.py` with `ring(p: dict, drift=1.0, sector_deg=-45.0, density=1.0) -> list[tuple[float, float, float]]` (x, y, r in a 100 × 100 box), a port of the brand board's `ring()` including its hash `rnd(i) = frac(sin(i * 12.9898 + 4.1) * 43758.5453)` and rounding to 2 decimals. Parameters, copied from the board:

  | key | R | inner | n / rows | gap | dot | drift | shrink | extra |
  |---|---|---|---|---|---|---|---|---|
  | master | 33 | 0.62 | n 520 | | 1.9 | 11 | 0.5 | 34 |
  | p128 | 32 | 0.6 | n 330 | | 2.4 | 10 | 0.45 | 22 |
  | p64 | 31 | 0.58 | n 170 | | 3.3 | 10 | 0.4 | 12 |
  | p48 | 30 | 0.6 | rows 3 | 8.4 | 3.1 | 11 | 0.35 | 7 |
  | p32 | 29 | 0.66 | rows 2 | 10.5 | 4.2 | 9 | 0.3 | 4 |
  | p24 | 28 | 0.7 | rows 1 | 11 | 5.4 | 8 | 0.25 | 3 |
  | p16 | 27 | 0.7 | rows 1 | 14.5 | 6.6 | 7 | 0.15 | 2 |

  Tile: rounded square `rx = 22` in the 100 box, fill `CIRRUS_BLUE` #163C8C, dots #FFFFFF. Raster: draw at 4× with Pillow, downsample with `LANCZOS`.
  - SVGs: one per size from its own variant (512 from master).
  - `cirrus.ico`: 16 p16, 24 p24, 32 p32, 48 p48, 64 p64, 128 p128, 256 master, via Pillow `save(..., format="ICO", append_images=...)`.
  - `icon-256.png`: the p32 variant drawn at 256 px (operating systems show the window icon at 16 to 32 px, where the 32 px tuning reads best).
  - `main.rs`: `NativeOptions { viewport: egui::ViewportBuilder::default().with_title("Cirrus").with_icon(eframe::icon_data::from_png_bytes(include_bytes!("../assets/icon-256.png")).expect("bundled icon is a valid PNG")), .. }`.

- [ ] **Step 1: Write the failing self-check** at the bottom of `make_brand.py` under `if __name__ == "__main__":` before generating: `assert len(ring(P["p32"])) == 32` and `ring(P["p32"])[0] == (69.5, 50.0, 4.13)` (values the board produces with default settings).
- [ ] **Step 2: Run** `python docs/design/brand/make_brand.py` — Expected: FAIL (`ring` not defined).
- [ ] **Step 3: Implement** `ring` and the writers.
- [ ] **Step 4: Run** it — Expected: self-check passes, files written. Open `ring-16.svg`, `ring-32.svg` and `icon-256.png` and compare with the brand board's optical-size row.
- [ ] **Step 5:** Wire `main.rs`; gate; run the app once and confirm the title-bar and taskbar icon. Commit `feat: add ring mark assets and window icon` with the PROGRESS row. The Windows `.exe` resource icon and installer icons are out of scope (release work); log a `defer` divergence row.

### Task 6: Check

**Files:**
- Modify: `docs/design/divergences.md`, `crates/cirrus-app/tests/snapshots/*.png`

- [ ] **Step 1:** Run `cargo test -p cirrus-app --test ui_snapshots -- --ignored` and the full gate — Expected: PASS.
- [ ] **Step 2:** Compare the snapshots with boards 00, 04 and 08 and with `design-system.md` sections colour, type, icons, brand. Add a row per visible difference this plan was meant to deliver (not the layout differences plans 02–04 own, already seeded).
- [ ] **Step 3:** Run the real app on the fixture project (the TJA drone cloud or any cloud on the dev machine) at 100 % and 150 % scaling. Check: viewport text readable, measure and lasso colours, selected tool, warning and error rows visible on white, icon crispness. Add rows.
- [ ] **Step 4:** Commit `docs: record plan 01 check` with the PROGRESS row.

### Task 7: Owner checkpoint and revision

- [ ] **Step 1:** Present to the owner: the snapshot PNGs (before and after), the window icon, and the open rows of `divergences.md` created by this plan. Ask for a decision per row (`fix app`, `revise design`, `defer`, `won't fix`). Wait.
- [ ] **Step 2:** Apply decisions: `fix app` rows small enough for this plan get a fix and a commit each (gate, snapshots); larger ones become `defer` to plan 02. `revise design` rows: edit `design-system.md` (and `theme.rs` if a token changes, keeping `tokens_match_design_system` green), then update the affected artifact board (primary agent, artifact tools). Fill each row's Commit cell.
- [ ] **Step 3:** Commit `docs: close plan 01 review` with the PROGRESS row. Plan 02 (chrome) is written next, from the revised design system, after `feat/filters` is merged to `main`.
