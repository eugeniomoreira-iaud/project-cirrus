# Round 04 Progress

```
Round 04  🟩🟩🟩🟩🟩🟩🟩🟩🟩⬜  39/40

Plan 01   🟩🟩🟩🟩🟩🟩🟩🟩🟩🟩  7/7
Plan 02   🟩🟩🟩🟩🟩🟩🟩🟩🟩🟩  8/8
Plan 03   🟩🟩🟩🟩🟩🟩🟩🟩🟩🟩  9/9
Plan 04   🟩🟩🟩🟩🟩🟩🟩🟩🟩🟩  8/8
Plan 05   🟩🟩🟩🟩🟩🟩🟩🟩⬜⬜  7/8
```

Spec: [design-system-adoption-design.md](../../specs/round-04/design-system-adoption-design.md).
Canonical design system: `docs/design/design-system.md` (created by plan 01
task 2); divergence log: `docs/design/divergences.md`.

Plans are written one at a time, each after the previous plan's owner
checkpoint: 01 foundation, 02 chrome, 03 viewport and tools, 04 dialogs and
states, 05 reconciliation. `feat/filters` merged to `main` in 1cd85ed.

Update the row's status and short SHA in the same commit as the task.

## Plan 01 — Design foundation and the check harness

File: [01-foundation.md](01-foundation.md)

| # | Task | Status | Commit |
|---|---|---|---|
| 1 | Snapshot harness and the "before" record | done | ae94fe7 |
| 2 | Canonical design system and divergence log | done | `53d8d2c` |
| 3 | Tokens, light visuals, conformance tests | done | `e836f87` |
| 4 | Bundled fonts, type scale, icon sizes | done | 13c9fba |
| 5 | Ring mark assets and the window icon | done | `fdd0946` |
| 6 | Check | done | `9418236` |
| 7 | Owner checkpoint and revision | done | `b116794` |

## Plan 02 — Chrome

File: [02-chrome.md](02-chrome.md)

| # | Task | Status | Commit |
|---|---|---|---|
| 1 | Command registry, dispatcher and shortcuts | done | `848ff8f` |
| 2 | Menu bar | done | `ab50e82` |
| 3 | Tool rail and options bar | done | `4c4cc78` |
| 4 | Left panel and Inspector | done (`long_names` snapshot shows the scene name only; no cloud row without data) | `7186bbc` |
| 5 | Status line, performance indicator and popovers | done | `2d8f065` |
| 6 | Context menus (viewport context menu moves to plan 03) | done | `0750fde` |
| 7 | Check | done | `e8f11bc` |
| 8 | Owner checkpoint | done | `d60ad45` |

## Plan 03 — Viewport and tools

File: [03-viewport-tools.md](03-viewport-tools.md)

| # | Task | Status | Commit |
|---|---|---|---|
| 1 | Viewport background and the capture flag | done | `1fd997b` |
| 2 | Pending selection bar and class rows | done | `40d3b82` |
| 3 | View bar and Display popover | done | `6669732` |
| 4 | Lasso and Plane | done | `30b5db9` |
| 5 | Transform and Clip box | done | `d45dd11` |
| 6 | Measure label and inspect card | done | `34bc4c7` |
| 7 | View cube and viewport context menu | done | `5588fc0` |
| 8 | Check (no real-app captures: display unavailable; see divergences.md checklist) | done | `635067a` |
| 9 | Checkpoint | done | `3374e59` |

## Plan 04 — Dialogs and states

File: [04-dialogs-states.md](04-dialogs-states.md)

| # | Task | Status | Commit |
|---|---|---|---|
| 1 | Dialog frame, footer and the unsaved changes dialog | done | `6d6bc24` |
| 2 | New class and filter dialogs | done | `6b60dc2` |
| 3 | Open dialog and conversion settings | done | `56db20f` |
| 4 | Welcome card and progress | done | `8de3ec1` |
| 5 | Error toast and missing-source banner | done | `e2c0965` |
| 6 | Command palette and keyboard sheet | done | `bb0e622` |
| 7 | Check | done | `cc21c96` |
| 8 | Checkpoint | done | `7dc2187` |

## Plan 05 — Reconciliation

File: [05-reconciliation.md](05-reconciliation.md)

| # | Task | Status | Commit |
|---|---|---|---|
| 1 | Divergence sweep | done | `fd25afb` |
| 2 | Plan 02 leftovers in the menu bar, rail and options bar | done | `7f14576` |
| 3 | Boards Main, Icons and Curl | done | `14e3f42` |
| 4 | Boards Workspace, Menus and Selection | done | `b3a1709` |
| 5 | Boards Tools, Dialogs and States | done | `35d380a` |
| 6 | Check and acceptance record | done | `b04eb75` |
| 7 | Checkpoint | done | `7d07103` |
| 8 | Owner acceptance and round close (owner at the GPU laptop) | pending | |

### Round 04 acceptance

| Criterion | Evidence | Status |
|---|---|---|
| Every board in scope has a snapshot or a recorded real-app check | Main and Icons: `empty_workspace`, `empty_workspace_150`, conformance tests. Workspace: `empty_workspace`, `long_names`, `performance_popover`. Menus: `menu_file_open`, `command_palette`, `keyboard_sheet`. Selection: `lasso_tool` plus the checklist's selection-bar items. Tools: `plane_tool`, `clip_tool` plus the checklist's measure, inspect and view-cube items. Dialogs: `unsaved_changes`, `new_class_dialog`, `filter_dialog`, `open_dialog`. States: `welcome_card`, `first_conversion`, `error_toast`, `missing_source`. Curl: the window and taskbar icon checklist item. Gate and all three snapshot suites pass. The real-app `--screenshot` capture timed out here (exit 124, no PNG). | pending owner |
| `divergences.md` has no row without a decision | Both Task 6 Step 4 commands print nothing. D-096 to D-103 were ruled `revise design` at Task 7 and the boards edited (artifact `1797031711-6539`). | done |
| No "fix app" or "revise design" row is open | None open. | done |
| `design-system.md` and the artifact boards agree | Board updates section: nine boards, one line each. No D-018 off-token chrome hex on any board. | done |
| Frame time on the acceptance project is unchanged within noise | Task 8. | pending owner |
