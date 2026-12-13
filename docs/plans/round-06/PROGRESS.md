# Round 06 Progress

Specs: [toolbars.md](../../specs/round-06/toolbars.md) (revision 2), [tool-icons.md](../../design/tool-icons.md).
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
| 6 | Icon font, design system and guide | done | |
