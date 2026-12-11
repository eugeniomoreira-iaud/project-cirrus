# Design divergence log

Every place where the app differs from [design-system.md](design-system.md) and the difference is not yet fixed. One row per difference a user would see. Pixel offsets of a few points are not divergences.

How rows are used (round 04 spec, section 5):

- The implementer adds a row when a rule cannot be followed, before committing the closest faithful version.
- The check phase adds a row for each visible difference between a snapshot and the board.
- The owner gives each row one decision at the plan's checkpoint. A plan is done when every row it created has a decision and every `fix app` and `revise design` row is closed with a commit.
- IDs are `D-001`, `D-002`, and are never reused. Rows are never deleted; closed rows keep their decision and commit.

Column values:

- Plan: the plan that owns the row (02 chrome, 03 viewport and tools, 04 dialogs and states, release for release and packaging work outside round 04).
- Cause: `egui` (the toolkit cannot draw it), `behaviour` (it breaks existing behaviour), `performance` (it costs frame time), `data` (the data cannot support it), `design error` (the design contradicts itself or asks for the impossible), `missing feature` (the app lacks the feature).
- Decision: `fix app`, `revise design`, `defer`, `won't fix`, or empty until the owner decides.
- Commit: short SHA of the commit that closed the row. Empty while open.

| ID | Plan | Board / section | Design says | App does | Cause | Decision | Commit |
|---|---|---|---|---|---|---|---|
| D-001 | 02 | Workspace, menu bar (design-system section 6 and 7) | Menu bar 36 high with File, Edit, Select, View, Classes, Filters, Tools, Help, scene name and unsaved dot, and the Search commands button. | No menu bar. A title bar holds icon buttons for open, save, undo and redo. | missing feature | defer | |
| D-002 | 02 | Workspace, options bar (design-system section 6 and 9) | Options bar 40 high under the menu bar shows the active tool's settings and hints. | No options bar. Tool settings are in the Properties panel sections. | missing feature | defer | |
| D-003 | 02 | Menus, command palette (design-system section 7) | Ctrl K opens a command palette that finds any command, with recent commands. | No command palette. | missing feature | defer | |
| D-004 | 03 | Icons, keyboard map (design-system section 13) | Shortcuts T (Transform), C (Clip box), I (Inspect) and R (Register) select tools. | Not bound. Tools are chosen from the rail. | missing feature | defer | |
| D-005 | 02 | Icons, keyboard map (design-system section 13) | Ctrl K opens the command palette. | Not bound. | missing feature | defer | |
| D-006 | 03 | Colour tokens, Viewport (design-system section 2) | Viewport background is `VIEWPORT` #20252B. | The renderer clears to rgb 0.015, 0.02, 0.03 (`cirrus-render` `gpu.rs`), near black, not taken from the app's tokens. | behaviour | defer | |
| D-007 | 03 | Colour tokens, Viewport (design-system section 2 and 9) | Pending selection points are drawn in `PENDING` #FB923C. | The pending-selection highlight colour is hard-coded in `points.wgsl`, not taken from the app's tokens. | behaviour | defer | |
| D-008 | 04 | Dialogs, Preferences (design-system section 10) | A Preferences dialog with pages General, Performance, Conversion, Navigation, New scene defaults, Keyboard, Diagnostics, Updates. | No preferences dialog. Settings live in the Properties panel. | missing feature | defer | |
| D-009 | 04 | Icons, keyboard map (design-system section 13) | Ctrl E opens the Export LAS/LAZ dialog and Ctrl , opens Preferences. | Not bound. | missing feature | defer | |
| D-010 | 02 | Icons, icon map (design-system section 5) | Navigate tool icon is `GLOBE`. | Navigate tool uses `HAND`. | behaviour | | |
| D-011 | 02 | Icons, icon map (design-system section 5) | Inspect tool icon is `INFO`. | Inspect tool uses `CROSSHAIR`. | behaviour | | |
| D-012 | 02 | Icons, icon map (design-system section 5) | Eye-dome lighting toggle icon is `CIRCLE_HALF`. | EDL toggle uses `SUN`. | behaviour | | |
| D-013 | 02 | Icons, icon map (design-system section 5) | Undo icon is `ARROW_U_UP_LEFT` and redo icon is `ARROW_U_UP_RIGHT`. | Undo uses `ARROW_COUNTER_CLOCKWISE` and redo uses `ARROW_CLOCKWISE`. | behaviour | | |
| D-014 | 02 | Icons, icon map (design-system section 5) | Perspective icon is `CUBE`. | Perspective toggle uses `PERSPECTIVE`. | behaviour | | |
| D-015 | release | 08 Brand (design-system section 14) | The mark is the app icon everywhere: window, taskbar, Windows .exe resource and installer. | Only the window icon is set (from the 256 px PNG). The .exe resource icon and installer icons are not embedded. | missing feature | defer | |
