# Round 06 Progress

```
Round 06  🟩🟩🟩🟩🟩🟩🟩🟩🟩🟩  71/71

Plan 01   🟩🟩🟩🟩🟩🟩🟩🟩🟩🟩  6/6
Plan 02   🟩🟩🟩🟩🟩🟩🟩🟩🟩🟩  6/6
Plan 03   🟩🟩🟩🟩🟩🟩🟩🟩🟩🟩  6/6
Plan 04   🟩🟩🟩🟩🟩🟩🟩🟩🟩🟩  4/4
Plan 05   🟩🟩🟩🟩🟩🟩🟩🟩🟩🟩  7/7
Plan 07   🟩🟩🟩🟩🟩🟩🟩🟩🟩🟩  6/6
Plan 08   🟩🟩🟩🟩🟩🟩🟩🟩🟩🟩  5/5
Plan 09   🟩🟩🟩🟩🟩🟩🟩🟩🟩🟩  7/7
Plan 10   🟩🟩🟩🟩🟩🟩🟩🟩🟩🟩  7/7
Plan 11   🟩🟩🟩🟩🟩🟩🟩🟩🟩🟩  8/8
Plan 12   🟩🟩🟩🟩🟩🟩🟩🟩🟩🟩  6/6
Plan 13   🟩🟩🟩🟩🟩🟩🟩🟩🟩🟩  3/3
```

Status: complete, 2026-12-15. Plans 01 to 05 and 07 to 13 are done (plan 13 in `3148acd`); owner real-app checks listed per plan are pending.

Specs: [toolbars.md](../../../specs/done/round-06/toolbars.md) (revision 2), [tool-icons.md](../../../design/tool-icons.md).
Plans are written one at a time: 01 transform handles and cloud selection
(the queued round 05 plan 07), then the tools and panels plan from
toolbars.md section 8.

Update the row's status and short SHA in the same commit as the task.

## Plan 01 — Transform handles and cloud selection

File: [01-handles-and-select.md](01-handles-and-select.md)

| # | Task | Status | Commit |
|---|---|---|---|
| 1 | Cloud selection set, Scene rows and the Inspector summary | done | 13f1fbe, 223abaf |
| 2 | Click-select in the viewport and the selection box | done | 976fcf6 |
| 3 | Group transform commands with Move and Rotate steps | done | d197c32 |
| 4 | Handle geometry and drag math | done | 672baf9 |
| 5 | Handles in the Transform tool | done | 0bbf944 |
| 6 | Design system, divergences and the viewer guide | done | 2e96f24, 15cdd17 |

### Plan 01 rulings and parked items (owner to review)

Rulings (what — why — cost if wrong):

- Ruling: Task 2 adds `SELECTION_BOX_WIDTH` to theme.rs; Task 4 adds the HANDLE_* constants — Task 2 uses it before Task 4 exists — cost if wrong: trivial constant move.
- Ruling: Task 5 may modify handles.rs (HandleState, Drag) though its Files list omits it — task text requires it — cost if wrong: none.
- Ruling: `escape_cancels_a_drag_and_keeps_inspector_edits` also stages a preview_transform after Esc and asserts preview.is_some() — makes the test prove "keeps inspector edits" — cost if wrong: one extra assert.
- Ruling: `Select a cloud to edit.` site near app.rs:1276 is the Lasso/Plane message and becomes `Select one cloud to edit.` — matches Global Constraints copy — cost if wrong: one string.
- Ruling: accept 15 snapshot PNGs that also gained the Register CROSSHAIR rail icon — baselines were stale since an earlier round (icon predates 223abaf), new render is correct — cost if wrong: re-refresh snapshots.
- Ruling: real-app hand check (drag, Ctrl snap, Esc, undo, History rows) parked for owner — --screenshot capture broken on this machine, unit tests cover logic — cost if wrong: an interaction bug found at hand test.
- Ruling: fix wave also adds one kittest pointer test of update_handles (press, drag, release, Esc) — only path with no test and no hand check on this machine — cost if wrong: one extra test to maintain.
- Ruling: leave the other 26 deferred minors for owner triage — final reviewer judged none merge-blocking — cost if wrong: small follow-up fixes.

Parked minor findings (left for owner triage; final review judged none merge-blocking):

- Task 1: row action on a row inside multi-selection collapses set to that row (select_only), undocumented
- Task 1: click_modifiers release path only tested via row test
- Task 1: TDD RED not captured
- Task 1: fit_selected allocates Vec via selected_states() to iterate
- Task 2: no RED run
- Task 2: viewport.rs dashed_line restarts dash phase per edge
- Task 2: click_modifiers replaces input.modifiers for Inspect/Measure/Plane/Register picks too (brief-mandated)
- Task 2: selection box stroke 1.0 not × pixels_per_point (matches existing slab/guide strokes)
- Task 3: no test for stage key-set/order mismatch fallback
- Task 3: stage merge arm nested if-let dense
- Task 3: removing_a_cloud_cancels_a_group_preview doesn't assert cloud 2 steps empty
- Task 3: undo.rs no direct test for Group touches/remove_cloud
- Task 4: rotate_about_at_survey_offsets also passes with naive formula; add discriminating case
- Task 4: no test pins behind-camera behaviour (handle_lines empty)
- Task 4: near-parallel rays allow huge Move amount (mitigated: arrows <20% length not hit)
- Task 4: "20 px away → None" test uses ~141 px point
- Task 4: no RED evidence
- Task 5: update_handles pointer pipeline (press/hold/release/captured) untested; add kittest pointer drag
- Task 5: Esc cancels drag even with popup open
- Task 5: viewport.rs magic LABEL_GAP*4.0 delta plate offset
- Task 5: tool_hint allocates Vec per frame via gizmo_group
- Task 6: desktop-viewer.md shortcut table "F Fit selected cloud" not updated for several clouds
- Task 6: D-119 says revise design but design-system Transform row still lists "Snap 0.01 m" checkbox
- Task 6: D-120 cites section 15 wrongly (only 6, 9)
- Task 6: desktop-viewer.md new lines unwrapped/over-long; design-system Transform cell very long
- Final: pivot cross missing when group shrinks to 1 visible cloud (app.rs:2385)
- Final: stale-key pick race (app.rs:1096)
- Final: Esc case in pointer test never releases button, doesn't check cancelled clears

## Plan 02 — Dock panels, grouped tool rail and tool icons

File: [02-dock-and-grouped-tools.md](02-dock-and-grouped-tools.md)

| # | Task | Status | Commit |
|---|---|---|---|
| 1 | Spike: egui_dock in a side panel | done | d91e9f7 |
| 2 | The dock | done | 1934eac |
| 3 | Floating and contextual panels, Window menu, icon strip | done | 38175f7 |
| 4 | Grouped rail, Shift cycling and icon swaps | done | d37f250 |
| 5 | Layout file | done | 27ad727, 2a9149a |
| 6 | Icon font, design system and guide | done | 81a3c10, 4573aa8 |

### Plan 02 rulings and parked items (owner to review)

Rulings (what — why — cost if wrong):

- R1: Real-app `--screenshot` and restart hand checks were not attempted and are parked — capture does not work on this machine — the dock, floating windows, hover-only close glyph, the strip's Expand path and layout restore are unverified in the real window until the owner runs the app.
- R2: The `icons_are_unique` test covers `TogglePanel` icons only for panels in the Window menu (Scene to Charts); the contextual Fine align panel shares `MAGNET` with the Fine align tool — same concept, and contextual panels have no Window row — one icon swap if distinct icons are wanted.
- R3: The board check (boards 00, 04, 10) compared spec and tool-icons.md text only; the image-level comparison is parked for the owner — the boards artifact was not reachable — a missed visual difference.
- R4: PROGRESS rows were set to `done` in each task commit with the Commit column filled in the final docs commit — a commit cannot contain its own SHA — none.
- R5: The spike's float test drops the tab on a dock leaf body, not over the viewport; no fallback was applied — egui_dock 0.18 resolves drops only over its own leaves, and the tab menu's Float also floats — users must drop on the dock or use Float; add a divergence row if drop-over-viewport is wanted.
- R6: The tab close glyph is transparent at rest and `INK` on hover, instead of `INK_3` / `INK` shown on hover only — egui_dock 0.18 has no hover-only close — one style tweak.
- R7: The active tab's `ACCENT` underline is painted by the app in `on_tab_button` — egui_dock has no underline style — small paint duplication.
- R8: Float and Close tab-menu labels are applied by a shared `translate()` in `default_dock` and in `layout::parse` — a parsed dock would otherwise lose them — none.
- R9: Floating window rects are read from egui memory by window id — egui_dock 0.18 never sets `WindowState::rect` — an egui_dock id change would break it; `align_pairs_adds_and_removes_pairs` would catch it.
- R10: The menu-bar scene title shifts right when it would run into the menus (`long_names` refreshed) — the Window menu made it overlap Help — an unrequested layout tweak.
- R11: Shift cycling with no enabled member shows the next member's disabled reason — the spec is silent — wording only.
- R12: Test helpers that pressed Shift R for Fine align now run the command directly — Shift R now cycles the Register group — none.
- R13: `Rect::NOTHING` is saved as a finite zero rect — egui_dock serialises it as null and cannot read it back — none visible.
- R14: Real window rects are patched into the JSON through serde before saving and applied on load by `clamp_windows` — egui_dock has no `screen_rect` setter — couples the layout file to egui_dock's JSON shape.
- R15: `reset_width` means one frame of exact `dock_width` (on Reset layout and on leaving icon mode); the width readback skips those frames and icon mode (completed in 4573aa8 for the strip's Expand button) — egui keeps panel widths in its own memory — none.
- R16: A Charts window loaded from the layout file is moved into the session's last place and reopens there on the next "Charts…" — Charts is tied to a live session, so it cannot be open at startup — fixed in the dock polish commit: the place and minimised state are kept and saved while Charts is closed.
- R17: Only a missing layout file is silent; any other read error keeps the default layout, shows `Layout reset: {error}` and never overwrites the file that session — prevents data loss — none.
- R18: The final fix wave overrides `WidgetInfo` only on icon menu rows — egui 0.33.3 `Button` reports no selected state, so check rows expose none, as on main — screen readers do not announce check rows as toggled.
- D-127 (no Results panel) was added as `defer` by Task 6 — the feature has not shipped — owner may decide otherwise.

Parked items:

- Spike test name `a_tab_dragged_out_of_a_side_dock_floats` overstates it (the drop is on a leaf body); no negative test pins "drop over the viewport stays docked"; magic offset (12, -48); `egui_dock` sits after `egui_plot` in Cargo.toml.
- Dock tests hard-code `NodeIndex(2)` and `NodeIndex(5)`; the hovered tab text keeps the default colour, not `INK`.
- `session_charts` runs twice per frame while Charts is open.
- Icon-mode popovers see the empty stand-in dock (nothing reads it today).
- No test removes a non-last floating surface; Task 3 tests were written after the code.
- Task 3 left 20 snapshots stale; Task 4 refreshed them (marked in d37f250's body).
- No test that Reset layout resets the rail's shown members; flyouts have no keyboard open path (members are reachable from menus and the palette); Fit selected appears in no snapshot (the view bar is not drawn in the harness).
- A non-bool `icons` or bad `dock_width` in the layout file falls back silently; `clamp_windows` runs after the first draw (one-frame flash); no test for a non-NotFound read error.
- No tests for the final fix wave's widget-info, strip-drop and `layout_dirty` changes.
- Commit 2a9149a's trailer names Sonnet 5.5.

## Plan 03 — Clip boxes

File: [03-clip-box.md](03-clip-box.md)

| # | Task | Status | Commit |
|---|---|---|---|
| 1 | Clip math in core and the shader | done | 3055c36 |
| 2 | Scene box model | done | 3055c36 |
| 3 | Viewport editing | done | 3055c36 |
| 4 | Clip window | done | 3055c36 |
| 5 | Boxes tab | done | 3055c36 |
| 6 | Docs and gate | done | 3055c36 |

## Plan 04 — Native menus on macOS

File: [04-macos-menus.md](04-macos-menus.md)

| # | Task | Status | Commit |
|---|---|---|---|
| 1 | Menu model | done | `75154c0` |
| 2 | Native events, shortcut routing, in-window bar | done | `7424287`, `0caad49` |
| 3 | macOS menu bar with muda | done; real-app checks pending | `c0ff2c9`, `9f7517d` |
| 4 | Docs | done | 9c3b833 |

## Plan 05 — Cloud tree: quick remove and folders

File: [05-cloud-tree.md](05-cloud-tree.md)

| # | Task | Status | Commit |
|---|---|---|---|
| 1 | Remove confirmation dialog | done | `6f369e2` |
| 2 | Clouds panel focus and the Delete key | done | `93cdbab` |
| 3 | Tree model and effective visibility | done | `d1c6b21` |
| 4 | Scene file | done | `a3eb78d` |
| 5 | Folders in the Clouds panel | done | `d291667`, `af9e89a` |
| 6 | Drag and drop | done | `e291373`, `c79a9b8` |
| 7 | Snapshot and docs | done | `88fb518`, `6ef5ece` |

## Plan 07 — Clip box drafts and cloud box yaw

File: [07-clip-box-drafts.md](07-clip-box-drafts.md)

| # | Task | Status | Commit |
|---|---|---|---|
| 1 | Cloud box yaw in selections, filters and registration | done | d951db2 |
| 2 | Draft steps in the undo history | done | e450de8 |
| 3 | Clip draft lifecycle | done | d2ca2df |
| 4 | Clip window: Save, Cancel and cloud box turning | done | 51a7850 |
| 5 | Boxes panel: applied and unsaved boxes | done | 38ff58d |
| 6 | Docs and snapshots | done | 2b3716c |

GPU and fixture tests (`--ignored`) ran on a real adapter; only the known
failures remain (`performance_popover`; Potree tests needing
`lion.octree`), plus `real_adapter_upload_at_a_full_gpu_budget_drains` and
`real_engine_streams_uploads_draws_and_reaches_idle`, which fail the same way
on 7075c0d. Owner real-app check pending: draw a box, close without saving,
nothing remains; draw, Save, the box clips without an outline and its row
toggles it.

### Plan 07 rulings

- Ruling: the Commit cell of task N is filled in task N+1's commit, task 6's in the final docs commit — a commit cannot hold its own SHA — none.
- Ruling: `clip_draft_changed` counts draft ops (`UndoStack::draft_ops`), not draft length — undoing the opening Fit then editing read as unchanged, so a selection change could drop the edit — one getter.
- Ruling: Save on an unchanged draft discards it, then sets Active on and Shown off as one step only if needed — the fold pushed a net-zero Group, against "no steps, no undo step" — small.
- Ruling: scene replace also clears `clip_edit.drag` — leftover drag state — none.
- Ruling: redo during a draft may pull pre-draft redo entries into the draft (discard undoes them, Save folds them) — follows the plan's redo rule, state stays consistent — an odd redo edge case.
- Ruling: the unsaved-changes prompt's Save (before a scene replace) is not blocked during a draft — the replace drops the draft anyway — a dirty-flag edge case.
- Ruling: during a draft every undoable edit joins it (other targets' Boxes rows, Inspector, Reset clip), so Cancel reverts them too and Save folds them in — matches spec 3B "undo every step since then"; spec 8's "other rows work" holds for the click itself — if unwanted, disable other rows' Toggle/eye/Unsaved during a draft.
- Ruling: parked minors — `keeps()` compares in unit-box space (1 ulp at faces), no-op Save still marks dirty, blocked Edit keeps its label with the hint as hover, closed-cloud hover wins over the draft hint, `dragging()` duplicates `drag`, an Unsaved-box save during a draft can reuse the draft's `Box N`; untested: Esc mid-drag, pinned cloud target with another cloud selected, close prompt after an outside change — judged not merge-blocking by the final review — small follow-ups.

## Plan 08 — Measures: polyline, area, height

File: [08-measures.md](08-measures.md)

| # | Task | Status | Commit |
|---|---|---|---|
| 1 | Measurement model and scene file compatibility | done | `7034d84` |
| 2 | Length, area and height maths and labels | done | `7ea2980` |
| 3 | Measure modes, commands and picking | done | `990bf22` |
| 4 | Viewport paths, labels and Measures rows | done | `db13a60` |
| 5 | Design system, divergence, manual and snapshots | done | `360d68b` |

GPU and fixture tests (`--ignored`) ran on a real adapter; only the known failures remain (`performance_popover`, two Potree tests needing `lion.octree`, `real_adapter_upload_at_a_full_gpu_budget_drains`, `real_engine_streams_uploads_draws_and_reaches_idle`). Owner real-app check pending: floor area by corners and double-click, storey Height, Polyline with Backspace and Enter; save, reopen, all three listed.

### Plan 08 rulings

- Ruling: the Commit cell of task N is filled in task N+1's commit, task 5's in a final docs commit — a commit cannot hold its own SHA — none.
- Ruling: a scene saved here always writes `kind` and `"more": []`, even for plain distances — older readers ignore unknown fields (no `deny_unknown_fields`), and skipping them adds serde attributes for no reader — slightly larger files.
- Ruling: Enter finishes a measure only while vertices are pending, checked before the keyed commands — Enter is also bound to Assign last class; with vertices pending in Distance or Height it does nothing and is not passed on — a swallowed Assign last class mid-measure.
- Ruling: switching Measure mode also clears the "No displayed point there" hint — a stale hint stayed after a mode switch — none.
- Ruling: parked minors — `validate`'s Polyline ≥ 2 arm is always true; no test for a Height/Distance with extra `more` vertices; `paint_measurements`' leg and label-midpoint logic has no unit test; the Measures rows test has no Distance row asserting the Δx line — judged not merge-blocking — small follow-ups.
- Ruling: design-system §13 lists Enter for Measure but not Backspace — the conformance test `keyboard_map_is_bound_or_logged` needs every §13 key bound in `commands.rs`, and Backspace is handled in `handle_shortcuts`; §9 and the manual document it — a keyboard-map gap.
- Ruling: `world_distance` now measures first to last vertex (a chord for Polyline and Area) and only tests call it — kept per the plan's interface — misleading if reused.

## Plan 09 — Results panel and Section tool

File: [09-results-and-section.md](09-results-and-section.md)

| # | Task | Status | Commit |
|---|---|---|---|
| 1 | Results panel with registration rows | done | 8f72756 |
| 2 | Section model, scene file and Results rows | done | 1405133 |
| 3 | Third clip slot and dim bit | done | 8dd3a5f |
| 4 | Section tool: picks, options bar, handle, status | done | 1485008 |
| 5 | Series | done | 2f0c598 |
| 6 | Look along section and the Inspector | done | a1d6e8d |
| 7 | Design system, manual and snapshots | done | `531807c` |

GPU and fixture tests (`--ignored`) ran on a real adapter; snapshots of the dock, rail and menus refreshed for the Results tab and the Section tool; only the known failures remain (`performance_popover`, two Potree tests needing `lion.octree`, `real_adapter_upload_at_a_full_gpu_budget_drains`, `real_engine_streams_uploads_draws_and_reaches_idle`). Owner real-app check pending: cut a plan at 1.10 m, a vertical section along a wall, a series of five plans; toggle each from Results; Look along section; switch Show to dimmed and confirm measures snap only to the cut.

### Plan 09 rulings

- Ruling: the Commit cell of task N is filled in task N+1's commit, task 7's in a final docs commit — a commit cannot hold its own SHA — none.
- Ruling: Task 1 declares only `ResultRow::Registration`; Task 2 adds `Section` — an unconstructed variant fails clippy `-D warnings` — none.
- Ruling: Results rows stay enabled when their cloud is closed; a click then only changes the Results selection — a disabled row could not open Export report… or join a multi-selection — none.
- Ruling: section rows toggle applied on click and ignore Ctrl/Shift multi-select — Export section, its only user, is plan 10 — plan 10 adds multi-select to section rows.
- Ruling: `validate` also rejects duplicate section ids, and load keeps only the first `applied` section — keeps the one-applied invariant on hand-edited files — slightly more code.
- Ruling: the dim scales the encoded (sRGB) colour by 0.25, not the linear colour — linear 0.25 shows about 54 % on an sRGB target and fails the 25 % brightness constraint — darker context than intended if the owner meant linear.
- Ruling: `SectionView` carries a `captured` flag (plus a `label` for the height / offset text); a press that began on the handle never reaches `section_pick` — otherwise a handle drag would orbit and re-place — none.
- Ruling: `series`, `step`, `count` join the tool state in Task 5, not Task 4 — never-read fields fail clippy — none.
- Ruling: replacing the scene resets the Section tool's pending pick and leaves the tool, like Clip — a stale pick across scenes — an odd first click.
- Ruling: Look along section in the Results menu only moves the camera; it does not apply the section — the brief names a camera action — one extra click to apply.
- Ruling: the `results_panel` snapshot is an in-crate ignored test (the scene and `test_support` are private to the crate) — `tests/ui_snapshots.rs` cannot build the scene — none.
- Ruling: parked minors — section ids reuse max+1 after removing the highest; `update_section` does not enforce one-applied (no caller passes it); re-placing keeps `flip` across a kind change; Esc does not cancel a handle drag; dimmed context writes depth, so a click through it picks the slab point behind; untested: handle drag, vertical re-place, rename, duplicate ids, horizontal look-along framing — judged not merge-blocking — small follow-ups.
- Ruling: the Inspector and the Thickness field show thickness with 3 decimals; Results rows keep 2 per the plan's copy — the 0.001 m minimum read 0.00 m — a one-digit mismatch between Results and Inspector.

## Plan 10 — Section extraction, line fitting and DXF

File: [10-section-output.md](10-section-output.md)

| # | Task | Status | Commit |
|---|---|---|---|
| 1 | RANSAC line fit in core, with bench | done | 91b0423 |
| 2 | Slab extraction job and Fit lines | done | a6cf85c |
| 3 | Fitted lines display and click removal | done | a1721a8 |
| 4 | DXF R12 writer | done | 82f9241 |
| 5 | Export section dialog, files and report | done | a696c9b, 39eec42 |
| 6 | Charts panel shows Results charts | done | ad33d81, fb1d667 |
| 7 | Design system, manual and snapshots | done | 2d7c48c |

Benches (`--quick`, median): Task 1 `fit_lines/room_1m` 17.4 ms (target 1 s); Task 2 `slab_extract/ply_10m` 25.5 ms (0.05 m slab through 10M points).

GPU and fixture tests (`--ignored`) ran on a real adapter; snapshots refreshed (`menu_file_open`, `results_panel`, new `export_section_dialog`); only the known failures remain (`performance_popover`, two Potree tests needing `lion.octree`, `real_adapter_upload_at_a_full_gpu_budget_drains`, `real_engine_streams_uploads_draws_and_reaches_idle`). Owner real-app check pending: cut a section, Fit lines, click a line away, Export section to DXF and open it in a CAD program; Show chart on a registration row.

### Plan 10 rulings

- Ruling: geometry edits clear a section's fitted lines and point count — they describe the old slab — a re-fit after every nudge.
- Ruling: the DXF section comment reads `Section: <name>`, not `Section <name>` — names already start with "Section", and it matches `Frame: ` — a reader keyed on the bare form.
- Ruling: the report's `Write` time covers the DXF only — the report cannot time its own writing — report-write time is not shown.
- Ruling: a section row's context-menu `Export section…` exports the current targets when the row is among them, else that row alone — right-clicking an unselected row must still export it — none.
- Ruling: Export section checks every section's files for a clash before writing any — a clash on the third section must not leave the first two written or deleted — none.
- Ruling: `live_session_wins_over_the_row` lives in register_panel.rs tests, not results_panel.rs — the Fine align harness helpers are private there — none.
- Ruling: the Commit cell of task N is filled in task N+1's commit, task 7's in a final docs commit — a commit cannot hold its own SHA — none.
- Ruling: parked minors — a fit job finishing after a geometry edit writes old-slab lines; a line is removed on press, so a drag starting on a line deletes it; fitted lines draw only in the Section tool; thin() runs before the cancel checks (about 1 s on 10M+ slabs); the report's Write time omits the report itself and the Activity text stays "Extracting" through fit and write; with other sections selected, the Inspector's Export section exports the selection; Charts shows the last-selected row on multi-select — judged not merge-blocking — small follow-ups.

## Plan 11 — Orthophoto export

File: [11-orthophoto-export.md](11-orthophoto-export.md)

| # | Task | Status | Commit |
|---|---|---|---|
| 1 | Section frame runs left to right from the view side | done | a498fd8 |
| 2 | Offscreen tile render and readback | done | 9b08bf8 |
| 3 | LOD rule and lifted budget for export tiles | done | 9d482be |
| 4 | Assembly, hole fill, coverage mask, size cap | done | 213bcdd |
| 5 | Ortho frame and world file writer | done | 48ef8fa |
| 6 | Export orthophoto dialog, preview, job and report | done | 2adfab9 |
| 7 | Section PNG option | done | cd85065, 6d7aead |
| 8 | Design system, manual and snapshots | done | 334fd15 |

GPU and fixture tests (`--ignored`) ran on a real adapter; snapshots refreshed (`menu_file_open`, `export_section_dialog`, new `export_ortho_dialog`); only the known failures remain (`performance_popover`, two Potree tests needing `lion.octree`, `real_adapter_upload_at_a_full_gpu_budget_drains`, `real_engine_streams_uploads_draws_and_reaches_idle`). The app screenshot run exits 2 on this disconnected desktop, so the GPU export path is unverified in the real app. Owner real-app check pending: export a top-plan orthophoto and insert it in CAD with its world file; export a vertical section with PNG and check the PNG overlays the DXF; Beyond the plane facade.

### Plan 11 rulings

- Ruling: `fill_holes` keeps one i8 row offset per pixel and scans the 2r+1 rows above and below each empty pixel, instead of a u32 source index per pixel or a bare (2r+1)² window scan — the index added 800 MB at the 200 Mpx cap, and a window scan costs 16,641 probes per empty pixel at the 64 px maximum; the row scan is exact Euclidean (the two-pass propagation was approximate) at 1 byte a pixel — at a 64 px radius on a 200 Mpx image the fill takes tens of seconds.
- Ruling: parked minors — a vertical section saved with fitted lines before a498fd8 shows them mirrored along the line (the frame origin moved from A to B); a failure in a later queued orthophoto removes the earlier finished ones too; a partly written coverage.png is left only inside the report folder, which the run removes; an area thinner than 1e-9 px gives a 0 px image (no tiles) — judged not merge-blocking — small follow-ups.
- Ruling: the Commit cell of task N is filled in task N+1's commit, task 8's in a final docs commit — a commit cannot hold its own SHA — none.
- Ruling: parked minors — vertical sections fitted before a498fd8 show mirrored lines until re-fitted; a failed queued orthophoto also removes earlier finished ones in the same run; EDL and splats can seam at 2048 px render-tile edges; an ortho export started during a section job takes over its done message; the file picker adds no default name or .png; truncated is flagged whenever the budget fills — judged not merge-blocking — small follow-ups.

## Plan 12 — Georeference and EPSG

File: [12-georeference.md](12-georeference.md)

| # | Task | Status | Commit |
|---|---|---|---|
| 1 | Control points panel, picking and CSV import | done | 8f1b1f1 |
| 2 | Live solve | done | 6278447 |
| 3 | Apply to all clouds with undo and history | done | a9d02b5 |
| 4 | Record, scene file and EPSG | done | 1c0d916 |
| 5 | Results row, report and EPSG in DXF and reports | done | b1ef853, 0c2bd21, 73fb78a |
| 6 | Design system, manual and snapshots | done | b533052 |

Ignored tests ran (`cargo test --workspace --no-fail-fast -- --ignored`) and the snapshots are refreshed (`control_points_panel` new, `results_panel` with a georeference row); known failures only: `performance_popover`, `our_converter_matches_potreeconverter`, `reads_a_potree_converter_octree`, `gpu::tests::real_adapter_upload_at_a_full_gpu_budget_drains`, `real_engine_streams_uploads_draws_and_reaches_idle`. This machine has no hardware GPU (WARP only), so the two GPU budget tests fail for that environmental reason, not as a regression. The Control points window default width grew from 600 to 780 px because its grid clipped the Apply button. Owner real-app check pending: import five control points from CSV, pick them, Apply to all clouds, Ctrl Z restores every cloud; EPSG shows in the Results row, a section DXF and the reports; orbit at national coordinates without jitter.

### Plan 12 rulings

- Ruling: the Commit cell of task N is filled in task N+1's commit, task 6's in a final docs commit — a commit cannot hold its own SHA — none.
- Ruling: parked minors — the registration report's CRS row has no test; on an Apply error the session rebuilds from the old record and drops unsaved rows (Apply is disabled until a solve succeeds); the EPSG field writes Scene.crs outside undo; strict TDD red runs were skipped in tasks 2–5 — judged not merge-blocking — small follow-ups.
- Ruling: Results moved to the Inspector | History leaf — its title was cut to "Res" in the middle leaf — cost if wrong: one dock default.


## Plan 13 — Align by pairs side by side

File: [13-pairs-side-by-side.md](13-pairs-side-by-side.md)

| # | Task | Status | Commit |
|---|---|---|---|
| 1 | Two clouds only | done | 3148acd |
| 2 | Renderer panes | done | 3148acd |
| 3 | Split view, full height, pairs column | done; layout checked in the real app; picking there is the owner's check | 3148acd |
