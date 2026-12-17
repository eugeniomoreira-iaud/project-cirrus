# Round 04: design system adoption

Status: implemented by round 04 plans 01 to 05; owner acceptance at the GPU laptop pending (updated 2026-12-13). Supersedes the theme and layout
sections of [round-02 ui-redesign-design.md](../obsolete/round-02/ui-redesign-design.md)
(sections 5.1 and 5.4) once each plan of this round lands.

## 1. Intent

The owner approved a new visual identity and UX design for Cirrus as a set of
design boards (the "Cirrus: UX and visual identity" design artifact, private
to the owner). The boards define a ring-of-points mark, a Roboto Slab
wordmark, a light chrome around a dark viewport, one colour-token set, an
outline icon family, a menu bar plus tool rail plus options bar layout,
select-first editing, tool states, dialogs, and empty, progress and error
states.

The boards were drawn without running the app. Some of what they show will be
impossible or costly in egui 0.33, some will clash with behaviour the app
already has, and some will simply look wrong once real data is on screen.
This round adopts the design in slices, and after every slice it compares the
running app with the design and decides, item by item, whether the app or
the design changes. The design is a hypothesis; the app is the test.

## 2. Goals

- One canonical, text-form design system in the repository
  (`docs/design/design-system.md`) that the app follows and that later rounds
  extend. The artifact boards stay the visual reference; the repository file
  wins when they disagree.
- The app's chrome, tools, overlays, dialogs and states follow that design
  system, in four slices, each shippable on its own.
- A repeatable check that shows the app's screens next to the design rules,
  and a divergence log that records every difference and its decision.
- A design revision step in every slice, so the design system ends the round
  describing what the app really does.

## 3. Non-goals

- Registration screens (board 07). They arrive with the registration round,
  which uses the design system this round produces.
- A dark-chrome theme. The boards define a light chrome only; a dark variant
  is a later decision for the owner (see 9).
- Marketing assets, website, or installer artwork beyond the app and window
  icon.
- New features. A board element with no behaviour behind it in the app (for
  example a command that does not exist yet) is logged as a divergence with
  decision "defer", not built.

## 4. Constraints

- egui/eframe 0.33.3 and wgpu 27 pins stay. No other UI framework, no web
  view.
- Icons stay on `egui-phosphor` 0.11 (regular). The board's icon family is
  mapped onto phosphor glyphs; no SVG loader is added unless a slice shows a
  required glyph with no acceptable phosphor equivalent (logged, owner
  decides).
- Fonts are bundled into the binary: Inter (UI), JetBrains Mono (numbers),
  Roboto Slab Bold (wordmark only). Inter and JetBrains Mono are SIL OFL 1.1 and Roboto Slab is Apache License 2.0; their licence
  texts ship next to the font files. egui has no font-weight axis, so each
  weight used is its own named family; the design system keeps the number of
  weights to what egui can carry (expected: Inter Regular, Inter SemiBold,
  JetBrains Mono Regular, Roboto Slab Bold).
- No per-widget colour literals outside `theme.rs` (unchanged rule from
  round 02, now enforced by a test).
- Performance: the restyle may not add work per point or per frame beyond
  painter calls for chrome; frame time on the acceptance project stays within
  the round 02 budget.
- Work on `feat/filters` (round 03 plan 04) is open. Plan 01 of this round
  touches only theme, fonts, docs and tests, so it can land in parallel.
  Plans 02 and later start after `feat/filters` merges to `main`, so the
  filter dialog is restyled once, not twice.

## 4a. Starting point (app on `main`, 2026-12-11)

What the first check will find, so the plans size the work honestly:

- Dark `Visuals::dark()` chrome; five colour constants in `theme.rs`
  (`ACCENT` rgb 56,132,244; black viewport; yellow clip box; cyan pivot; pink
  measure). Almost no colour literals elsewhere, so tokens drop in cleanly.
- The viewport clear colour lives in the renderer (`cirrus-render`
  `gpu.rs`, rgb 0.015/0.02/0.03) and the pending-selection highlight colour
  in `points.wgsl`; both must take their value from the app's tokens.
- egui default fonts; ad hoc sizes (icons 18 px, measure label 13 px, view
  cube labels 9 px). No window icon, no window title set.
- Layout: title bar with icon buttons, 40 px tool rail (7 tools), scene
  panel 200 px with the class tree, properties panel 260 px of collapsing
  sections, a status bar holding the message, progress bars, render
  counters, an open-log button and a Debug mode checkbox. Floating viewport
  pill (fit, projection, EDL, colour menu), floating selection bar, inspect
  card. No menu bar, no options bar, no command palette.
- One modal (unsaved changes); native file pickers; no preferences dialog.
- Shortcuts: Ctrl O/S/Shift S/Z/Y, F, Shift F, 1/3/7, 5, E, M, L, P,
  Ctrl I, Delete, Enter, Esc. The board's T, C, I, R and Ctrl K, Ctrl E,
  Ctrl , are not bound.
- No UI rendering tests.

## 5. The feedback cycle

Every plan in this round has the same three phases. The plan's tasks are
ordered so the phases happen in this order.

### 5.1 Apply

Implement the slice as the design system describes it. When the implementer
finds, while coding, that a rule cannot be followed (egui cannot draw it,
it breaks existing behaviour, it costs frame time, it contradicts another
rule), they do not improvise silently: they implement the closest faithful
version and add a row to the divergence log before committing.

### 5.2 Check

After the slice's apply tasks:

1. Run the UI snapshot tests (section 6.3). They render the app's chrome in
   fixed states to PNG files under `crates/cirrus-app/tests/snapshots/`.
2. Run the conformance tests (section 6.2): token values, no stray colour
   literals, every icon button has a tooltip, every shortcut in the keyboard
   map is bound.
3. Compare each snapshot with the board and the design-system section it
   implements. Add one divergence row per difference that a user would see
   (layout, colour, type, icon, wording, state, behaviour). Pixel offsets of
   a few points are not divergences.
4. Launch the real app on the fixture project and check what snapshots
   cannot show: the point cloud viewport, overlays on real data, hover and
   drag states, DPI scaling at 100 % and 150 %.

### 5.3 Revise (owner checkpoint)

The plan stops at a checkpoint task. The owner reviews the snapshots, the
boards and the open divergence rows, and gives each row one decision:

| Decision | Meaning | Follow-up |
|---|---|---|
| fix app | The design is right; the app is wrong. | A fix task inside the same plan if small, else the next plan. |
| revise design | The app is right, or the design asks for the impossible. | Edit `docs/design/design-system.md`; update the affected artifact board. |
| defer | Correct but out of this slice. | Row stays open with the plan that will take it. |
| won't fix | Accepted difference. | Row closed with the reason. |

A plan is done when every row it created has a decision and every "fix app"
and "revise design" row for that plan is closed with a commit. The next plan
is written only after that (AGENTS.md: one plan at a time), and it starts
from the revised design system.

## 6. Design

### 6.1 Canonical design system (`docs/design/`)

- `design-system.md`: the rules, in the order of the boards: principles,
  colour tokens (name, hex, use, where allowed), type (family, size, use),
  spacing and radius scale, chrome sizes, icon map (design glyph id to
  phosphor constant, tooltip text, shortcut), layout regions, menus, tool
  states, overlays, dialogs, states, status indicators, keyboard map,
  brand (mark, optical sizes, wordmark, lockups, clear space). Each section
  links to its board.
- `divergences.md`: the divergence log, one table:
  `| ID | Plan | Board / section | Design says | App does | Cause | Decision | Commit |`
  with causes `egui`, `behaviour`, `performance`, `data`, `design error`,
  `missing feature`. IDs are `D-001`, `D-002`, and never reused.
- `brand/`: the ring mark as SVG at each optical size (512, 128, 64, 48, 32,
  24, 16) generated from the board's parameters, plus the PNG and ICO files
  the app and the installers use.
- The artifact link is recorded in `design-system.md`; the artifact is
  private, so the repository file must be readable without it.

### 6.2 Tokens in code

`theme.rs` holds every token as a `pub const Color32` named after the
design-system token (`INK`, `INK_2`, `ACCENT`, `ACCENT_TEXT`, `SELECTED`,
`VIEWPORT`, `PENDING`, `MEASURE`, and so on) and the spacing, radius and
chrome-size scales. `install` builds light `Visuals` from them. A unit test
parses the token table in `design-system.md` and asserts each `theme.rs`
constant equals its row, so the document and the code cannot drift. A second
test scans `crates/cirrus-app/src` for `Color32::from_rgb`, `from_rgba`,
`from_gray` and hex literals outside `theme.rs` and fails on any hit not on
an explicit allow-list (renderer data palettes such as class colours).

### 6.3 UI snapshots

`egui_kittest` (the egui project's test harness, 0.33 line, `wgpu` and
`snapshot` features) as a dev-dependency renders the app's egui chrome
headlessly to PNG. Snapshot tests are `#[ignore]` like the other GPU tests
and run locally with `--ignored` (WARP is enough). The viewport's point
rendering is out of scope for snapshots; it is checked in the real app
(5.2 step 4). Plan 01 starts with a spike that proves the harness can build
`CirrusApp` (or the panels it needs) headlessly; if it cannot, the fallback
is a debug-only screenshot command (`ViewportCommand::Screenshot`, saved to
the dev log folder) and the check runs on the real app only.

### 6.4 Slices

| Plan | Slice | Boards | Checkpoint shows |
|---|---|---|---|
| 01 | Foundation: design-system.md and divergence log, tokens and light visuals, bundled fonts, app and window icon, conformance tests, snapshot harness | 00, 04, 08 | Current layout in the new tokens, type and icon |
| 02 | Chrome: menu bar and menus, tool rail, options bar, scene and properties panels, status line with performance indicator, context menus | 01, 02, 03 | Every chrome region against the workspace boards |
| 03 | Viewport and tools: viewport background, pending selection, lasso, plane, clip box, measure, transform gizmo, inspect card, view cube, tool states | 02, 09 | Each tool in its states on the fixture project |
| 04 | Dialogs and states: dialog frame and buttons, open and convert, filters, unsaved changes, preferences, empty states, progress, errors and warnings, command palette, keyboard sheet | 05, 06 | Each dialog and state |

A fifth, short plan closes the round: final divergence sweep, artifact
boards updated to match the shipped app, round acceptance.

## 7. Error handling

- A bundled font that fails to load is a build-time error (fonts are
  `include_bytes!`), not a runtime fallback.
- The app keeps working when a snapshot or conformance test is not run; they
  are development checks, not runtime code.

## 8. Testing and acceptance

- Gate per AGENTS.md on every task.
- Conformance tests (6.2) run in the normal gate.
- Snapshot tests (6.3) run with `--ignored` at every check phase; their PNGs
  are committed so a later diff shows what changed.
- Round acceptance: every board in scope has a snapshot or a recorded
  real-app check; `divergences.md` has no row without a decision; no "fix
  app" or "revise design" row is open; `design-system.md` and the artifact
  boards agree; frame time on the acceptance project is unchanged within
  noise.

## 9. Decisions for the owner

Claude's calls, correct if wrong:

- Light chrome as the boards show; dark viewport `#20252B` instead of black.
  The current app is dark; the change is the most visible one of the round.
- Phosphor stays as the icon source; the board's custom glyphs are a
  reference for which phosphor glyph to pick.
- Round number 04, before registration, because registration should be
  built in the new design.
- Plans 02 to 04 wait for `feat/filters` to merge.
