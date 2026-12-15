# Design divergence log

Every place where the app differs from [design-system.md](design-system.md) and the difference is not yet fixed. One row per difference a user would see. Pixel offsets of a few points are not divergences.

How rows are used (round 04 spec, section 5):

- The implementer adds a row when a rule cannot be followed, before committing the closest faithful version.
- The check phase adds a row for each visible difference between a snapshot and the board.
- The owner gives each row one decision at the plan's checkpoint. A plan is done when every row it created has a decision and every `fix app` and `revise design` row is closed with a commit.
- IDs are `D-001`, `D-002`, and are never reused. Rows are never deleted; closed rows keep their decision and commit.

Column values:

- Plan: the plan that owns the row (02 chrome, 03 viewport and tools, 04 dialogs and states, 05 reconciliation, release for release and packaging work outside round 04, later for work after round 04 that needs a missing feature such as a settings store).
- Cause: `egui` (the toolkit cannot draw it), `behaviour` (it breaks existing behaviour), `performance` (it costs frame time), `data` (the data cannot support it), `design error` (the design contradicts itself or asks for the impossible), `missing feature` (the app lacks the feature).
- Decision: `fix app`, `revise design`, `defer`, `won't fix`, or empty until the owner decides.
- Commit: short SHA of the commit that closed the row. Empty while open.

| ID | Plan | Board / section | Design says | App does | Cause | Decision | Commit |
|---|---|---|---|---|---|---|---|
| D-001 | 02 | Workspace, menu bar (design-system section 6 and 7) | Menu bar 36 high with File, Edit, Select, View, Classes, Filters, Tools, Help, scene name and unsaved dot, and the Search commands button. | No menu bar. A title bar holds icon buttons for open, save, undo and redo. | missing feature | fix app | ab50e82 |
| D-002 | 02 | Workspace, options bar (design-system section 6 and 9) | Options bar 40 high under the menu bar shows the active tool's settings and hints. | Options bar 40 high with the tool name and hint (task 3). Tool settings are still in the Inspector. | missing feature | fix app | `4c4cc78` |
| D-003 | 02 | Menus, command palette (design-system section 7) | Ctrl K opens a command palette that finds any command, with recent commands. | Ctrl K opens a palette that finds any menu command; no recent commands (D-089). | missing feature | fix app | `bb0e622` |
| D-004 | 02 | Icons, keyboard map (design-system section 13) | `T` (Transform), `C` (Clip box) and `I` (Inspect) select tools. | Not bound. Tools are chosen from the rail. | missing feature | fix app | 848ff8f |
| D-005 | 02 | Icons, keyboard map (design-system section 13) | `Ctrl K` opens the command palette. | Bound; it also works from a focused text field. | missing feature | fix app | `bb0e622` |
| D-006 | 03 | Colour tokens, Viewport (design-system section 2) | Viewport background is `VIEWPORT` #20252B. | The renderer cleared to a dark slate that measured #212730 in the plan 02 capture, not taken from the app's tokens. Plan 03 task 1: the app sets the clear colour from `theme::viewport_clear()` each frame (GPU test `background_uses_the_set_clear_colour`, EDL on and off). | behaviour | fix app | 1fd997b |
| D-007 | 03 | Colour tokens, Viewport (design-system section 2 and 9) | Pending selection points are drawn in `PENDING` #FB923C. | Row text was wrong: `points.wgsl` has no colour literal. The pending colour reaches the shader from `theme::PENDING` through the class palette (`Scene::select` in `scene.rs`). | behaviour | fix app | e836f87 |
| D-008 | later | Dialogs, Preferences (design-system section 10) | A Preferences dialog with pages General, Performance, Conversion, Navigation, New scene defaults, Keyboard, Diagnostics, Updates. | No preferences dialog. Settings live in the Properties panel. | missing feature | defer | |
| D-009 | later | Icons, keyboard map (design-system section 13) | `Ctrl E` opens the Export LAS/LAZ dialog and `Ctrl ,` opens Preferences. | `Ctrl E` opens the Export LAS/LAZ dialog; `Ctrl ,` is not bound. | missing feature | defer | |
| D-010 | 02 | Icons, icon map (design-system section 5) | Navigate tool icon is `GLOBE`. | Navigate tool uses `HAND`. | behaviour | revise design | b116794 |
| D-011 | 02 | Icons, icon map (design-system section 5) | Inspect tool icon is `INFO`. | Inspect tool uses `CROSSHAIR`. | behaviour | fix app | 15c18ac |
| D-012 | 02 | Icons, icon map (design-system section 5) | Eye-dome lighting toggle icon is `CIRCLE_HALF`. | EDL toggle uses `SUN`. | behaviour | fix app | 15c18ac |
| D-013 | 02 | Icons, icon map (design-system section 5) | Undo icon is `ARROW_U_UP_LEFT` and redo icon is `ARROW_U_UP_RIGHT`. | Undo uses `ARROW_COUNTER_CLOCKWISE` and redo uses `ARROW_CLOCKWISE`. | behaviour | fix app | 15c18ac |
| D-014 | 02 | Icons, icon map (design-system section 5) | Perspective icon is `CUBE`. | Perspective toggle uses `PERSPECTIVE`. | behaviour | revise design | b116794 |
| D-015 | release | 08 Brand (design-system section 14) | The mark is the app icon everywhere: window, taskbar, Windows .exe resource and installer. | Only the window icon is set (from the 256 px PNG). The .exe resource icon and installer icons are not embedded. | missing feature | defer | |
| D-016 | release | 08 Brand (design-system section 14) | The window and taskbar icon uses the 48 px cut. | The window icon is the p32 variant at 256 px (plan 01 reasoning: the OS shows window icons at 16 to 32 px, so the denser 48 px cut is not used). | design error | revise design | b116794 |
| D-017 | 02 | Status indicators (design-system section 12 and 11) | Section 12 says clicking the performance indicator opens Preferences > Performance. Section 11 says it opens the Performance popover in the status line. | Clicking the indicator opens the Performance popover (section 11); Preferences > Performance is not built. The popover's Open Preferences link is omitted until plan 04 and stays with D-008. | design error | fix app | `2d8f065` |
| D-018 | 05 | All boards | Boards use only the token colours in design-system section 2. | The boards use off-token colours #DDE1E6, #F6F7F9, #B4BCC6, #6B737C, #2E343B, #59626C and #FDE68A, which are not in the token set. The artifact boards need revision. | design error | revise design | b116794 |
| D-019 | 02 | Icons, icon rules (design-system section 4) | Icons are 16 px in chrome and 20 px on the tool rail. | Icons inside text buttons (`format!("{icon} Fit")` labels, class tree MINUS and PLUS) are drawn at the body size, 12 px. Icon-only buttons use 16 px. | egui | fix app | `7186bbc` |
| D-020 | 05 | Icons, keyboard map (design-system section 13) | Every shortcut in the table must be bound in the app, and a conformance test checks it. | Several shortcuts are deferred (D-004, D-005, D-009), so the rule cannot hold. Suggested wording: bound or listed as an open divergence. | design error | revise design | b116794 |
| D-021 | 02 | 08 Brand, wordmark (design-system section 14) | The title bar and menu bar show the ring mark (16 px cut) and the wordmark in Roboto Slab Bold 18. | The menu bar shows the 16 px ring mark and "Cirrus" in Roboto Slab Bold 18. | missing feature | fix app | ab50e82 |
| D-022 | 02 | Workspace, chrome sizes (design-system section 4) | Tool rail 48 wide, left panel 260, Inspector 280, status line 28 high, top bar 36 high. | Tool rail 48, menu bar 36, left panel 260 and Inspector 280 (resizable 220 to 420 and 280 to 420, fixed in 7186bbc). Status line 28 (task 5). All sizes match with a cloud open. | behaviour | fix app | `2d8f065` |
| D-023 | 02 | Icons, icon map (design-system section 5) | Dropdown and expanded use `CARET_DOWN`; collapsed uses `CARET_RIGHT`. | Collapsing headers and combo boxes use egui's built-in filled triangle glyphs. | egui | revise design | b116794 |
| D-024 | 02 | Type (design-system section 3) | Numbers, coordinates, counts and measurements use JetBrains Mono 12. | Drag values, Info values, measurement distances and cloud point counts are mono. The point-size, point-budget and EDL slider value boxes are mono (plan 04 task 8); the status line counters are mono (task 5). | behaviour | fix app | `7dc2187` |
| D-025 | 02 | Status indicators (design-system section 12 and 1) | Compact status line: message, Activity button, performance indicator with points, fps and a health badge. Debug mode and log folder live in Help > Diagnostics. | Status line shows message, Activity button (while jobs run), points, fps and the health badge; Debug mode and log folder live in Help > Diagnostics. | missing feature | fix app | `2d8f065` |
| D-026 | 02 | Layout regions, panels (design-system section 3 and 6) | Panel headings are label caps (Inter SemiBold 11, uppercase). | The Scene panel heading is "Scene" in 14 SemiBold sentence case, while "CLASSES" is label caps. | behaviour | fix app | 15c18ac |
| D-027 | 05 | Type (design-system section 3) | "Fonts are SIL OFL 1.1." | Roboto Slab is Apache License 2.0, as shipped (`LICENSE-RobotoSlab.txt`). The spec and plan 01 wording is corrected; this file still carries the old sentence. | design error | revise design | b116794 |
| D-028 | later | Icons, keyboard map (design-system section 13) | `R` selects the Register tool. | Bound: `R` selects the Register tool. | missing feature | fix app | `f6c2edc` |
| D-029 | later | File menu (design-system section 7) | New scene (Ctrl N), Open recent ▸, Export LAS/LAZ… (Ctrl E), Export processing report…, Close scene (Ctrl W). | Export LAS/LAZ… (Ctrl E) and Export processing report… exist; New scene, Open recent and Close scene do not. | missing feature | defer | |
| D-030 | later | Edit menu (design-system section 7) | Undo names its action ("Undo Delete “Lasso #3”"). Preferences… (Ctrl ,). | The undo stack holds no action names, so the item reads "Undo". No Preferences window. | missing feature | defer | |
| D-031 | later | Select menu (design-system section 7) | Points of class ▸, Points of deleted layer ▸, By filter ▸. | Not present. Filters run from the Filters menu; classes select from the class row context menu only. | missing feature | defer | |
| D-032 | later | View menu (design-system section 7) | Display options, Scene panel (Ctrl 1), Inspector (Ctrl 2), Full screen (F11). | Not present. Panels cannot be toggled and the display options live in the Inspector. | missing feature | defer | |
| D-033 | later | Classes menu (design-system section 7) | Rename…, Recolour…, Remove class, Show all, Hide all, Show only selected. | Rename, Recolour and Remove class exist only in the class row context menu. Show all, Hide all and Show only selected have no command. | missing feature | defer | |
| D-034 | later | Help menu (design-system section 7) | Keyboard shortcuts (Ctrl /), Check for updates…, About Cirrus. | Help holds Command palette, Keyboard shortcuts, Filters guide and Diagnostics. Check for updates… and About Cirrus are not present. | missing feature | defer | |
| D-035 | 02 | File menu (design-system section 7) | No "Open .octree folder…" item. | File menu keeps Open .octree folder…, the only way to open a converted cloud from the UI. | behaviour | revise design | `d60ad45` |
| D-036 | later | Workspace, tool rail (design-system section 6, row B) | Rail holds a Register button after the tools and a pinned Preferences button at the bottom. | The rail holds a Register button, last in the group with Measure and Inspect. The pinned Preferences button is not built; it stays with D-008. | missing feature | fix app | `f6c2edc` |
| D-037 | later | Workspace, options bar (design-system section 6, row C) | Navigate shows orbit and speed settings in the options bar. | Navigate shows only its name; the settings are not features yet. | missing feature | defer | |
| D-038 | later | Left panel (design-system section 6, row D) | A 6 px resizable split between the cloud list and Classes. | Clouds and Classes share one scroll area with no split. | missing feature | defer | |
| D-039 | later | Left panel rows (design-system section 6, row F) | Cloud row menu has Reveal cache folder. | Not present; the menu holds Fit, Show only this, Hide, Rebuild cache and Remove from scene. | missing feature | defer | |
| D-040 | later | Inspector (design-system section 6, row D) | The Inspector collapses to an icon strip. | It only resizes between 280 and 420. | missing feature | defer | |
| D-041 | later | Left panel rows (design-system section 6, row F) | Converting row reads "Converting · 62% · about 4 min left". | Reads "Converting · 62%"; the converter reports no time estimate. | data | defer | |
| D-042 | later | Activity popover (design-system section 11) | "Clear finished" and rows for finished jobs. | Jobs leave the list when they finish, so the popover shows running jobs only, with a cancel button. | missing feature | defer | |
| D-043 | later | Context menus (design-system section 7) | Class row and deleted layer row have "Select these points"; deleted layer row also has "Rename…". | Not present. Selection has no select-by-class or select-by-layer operation, and edit layers have no name. | missing feature | defer | |
| D-044 | 02 | Workspace, menu bar (design-system section 6, row A) | Right side of the menu bar has a "Search commands" button with the `Ctrl K` key cap. | The button and key cap sit on the right of the menu bar and open the palette. | missing feature | fix app | `bb0e622` |
| D-045 | 02 | Workspace, tool rail (design-system section 6, row C) | Groups separated by dividers, written "Navigate · Lasso, Plane · Transform, Clip box · Measure, Inspect · Register". | Dividers fall after Navigate, after Lasso and Plane, after Transform and Clip box, leaving Measure and Inspect last (groups of 1, 2, 2, 2). The design text can be read as pairs. | design error | revise design | `d60ad45` |
| D-046 | 02 | Workspace, Inspector (design-system section 4 and 6) | Inspector is 280 wide. | With no cloud open it renders about 247 wide (starts at x 1353 of 1600), because its width follows its content under `width_range(240..=420)`. With a cloud open it is 280. | egui | fix app | `d60ad45` |
| D-047 | 02 | Workspace, viewport (design-system section 6, row E) | The viewport fills the region between the left panel, Inspector, options bar and status line. | An 8 px margin of window colour surrounds the viewport on every side. | egui | fix app | `d60ad45` |
| D-048 | 03 | Left panel rows (design-system section 6, row F) | A collapsed "Deleted · N layers" group shows point counts. Class rows show a "last used" mark. | The Classes and Deleted groups are plain expandable headers with no layer count, and no row shows "last used". With no cloud open both groups show a hidden-eye icon. | missing feature | fix app | `40d3b82` |
| D-049 | 02 | Left panel rows (design-system section 6, row F) | Class rows hold swatch, ASPRS code, name and eye. | The Classes and Deleted groups and class rows carry an export icon button on the right, which the design does not list. | design error | revise design | `d60ad45` |
| D-050 | 04 | Inspector (design-system section 6, row F) | Sections are Info, Color, Transform and Clip box. | A fifth section, Conversion, follows Clip box. With no cloud open the panel shows Color, Conversion and the line "Open a cloud to view its properties"; Transform, Clip box and Info are hidden. | missing feature | fix app | `56db20f` |
| D-051 | 02 | Performance popover (design-system section 11) | Bars for points drawn and GPU memory in GB ("1.1 of 3.6 GB"), frame time p95, a tier select. | Memory shows in raw MiB ("0 / 131067 MiB") with no unit scaling, and adds a CPU memory row and a point-budget field. The budget stays in the Performance popover (design-system section 1). Plan 03 task 3 moved the Adaptive size checkbox to the Display popover. | behaviour | fix app | `d60ad45` `6669732` |
| D-052 | 04 | Empty state (design-system section 11) | Welcome card with wordmark lockup, "Drop scans here", formats line, Open cloud… and Open scene… buttons and Recent scenes. | A card centred in the viewport shows the lockup, "Drop scans here", the formats line and Open cloud… and Open scene… buttons. Recent scenes are logged as D-084. | missing feature | fix app | 8de3ec1 |
| D-053 | later | Inspector (design-system section 6, row F) | The Inspector shows a shape list for the pending selection, plus a by-class and by-cloud breakdown of its points. | The Inspector shows only the pending count, the refining line and "Not applied yet". | missing feature | defer | |
| D-054 | later | Selection bar (design-system section 8) | The Assign menu is searchable and suggests ASPRS classes. | The Assign menu is a plain list of the scene's classes. | missing feature | defer | |
| D-055 | 03 | Display popover (design-system section 6) | The header reads "Display · all clouds" and the popover edits every cloud. | The header reads "Display · <selected cloud name>" and edits the selected cloud, because colour mode and point size are per cloud today. | behaviour | revise design | fd25afb |
| D-056 | 03 | Inspector (design-system section 1) | Render settings live in the Display popover. | The Inspector has no Color section; per-cloud colour lives in the Display popover. | behaviour | revise design | fd25afb |
| D-057 | later | Display popover colour mode grid (design-system section 6) | The grid has a Normals mode. | No Normals colour mode; the renderer has none. | missing feature | defer | |
| D-058 | later | Display popover (design-system section 6) | A "Save as default for new scenes" link writes to Preferences. | No link; it needs Preferences, plan 04. | missing feature | defer | |
| D-059 | later | Workspace, viewport (design-system section 6, row E) | A scale bar sits at the bottom left with a mono label ("5 m · perspective"). | No scale bar. | missing feature | defer | |
| D-060 | later | Lasso options bar (design-system section 7) | A Depth choice, "All points inside" or "Front surface only", sits beside the mode radios. | No Depth choice; the lasso always selects every point inside the shape. | missing feature | defer | |
| D-061 | 03 | Lasso overlay (design-system section 9) | The lasso outline stays on screen after release. | The outline clears on release, because a screen-space outline is wrong once the view orbits. | behaviour | revise design | fd25afb |
| D-062 | later | Plane overlay (design-system section 9) | The dashed preview line follows the cursor, and the slab has a translucent fill. | The preview joins placed picks only, since following the cursor needs hover picking, and the slab is an outline with no fill. | missing feature | defer | |
| D-063 | later | Transform tool (design-system section 7) | The tool draws an axis gizmo with X, Y and Z letters and a delta label, and the options bar has Move/Rotate, Space and Snap settings. | Move arrows and Rotate rings with letters and a delta label, a Move / Rotate segmented control and Ctrl snap exist (round 06 plan 01); no Space setting and no Snap checkbox (D-118, D-119). The Inspector Move, Rotate, Scale and Pivot fields still work. | missing feature | defer | |
| D-064 | later | Clip box tool (design-system section 7) | Face handles with a "+X face · 0.84 m" label, clipped points dimmed while the tool is open, and a "Fit to selection" button. | Faces are dragged in the viewport (Shift for back faces) and the scene box turns by its vertical edges, but no drag label is shown, clipped points are hidden rather than dimmed, and Fit fits the visible clouds. A Clip box window, a world-space scene box and a Boxes tab were added (spec round-06/clip-box.md). | missing feature | defer | |
| D-065 | later | Measure labels and Measures list (design-system section 9) | Distances and deltas carry a unit: "#3 · 8.412 m". | Values show no unit suffix, because the cloud's unit is the source's and is not known. | data | defer | |
| D-066 | later | Measure tool (design-system section 9) | A "± 4 mm at this zoom" line, a live dashed length that follows the cursor, a Snap to setting, framing on a Measures row click, Del for the highlighted measure, and "Copy as CSV" and "Delete all" in the list. | None of these exist; a row click only highlights, and a measure is deleted with its row button. | missing feature | defer | |
| D-067 | later | Inspect card (design-system section 9) | The card has a Pin button and follows the picked point. | No Pin button; the card stays pinned at the viewport's bottom left. | missing feature | defer | |
| D-068 | later | Viewport context menu (design-system section 1) | The menu also offers "Set pivot here" and "Fit to this area". | Neither item exists; the menu has Inspect point, Measure from here and Clear selection. | missing feature | defer | |
| D-069 | 03 | View cube (design-system section 6) | The cube has faces TOP, FRONT, L, R and BTM. | The cube also draws a BACK face, which shows when the camera looks from behind; a cube has six faces. Found by reading `view_cube.rs`; not seen over a cloud. | design error | revise design | `635067a` |
| D-070 | 03 | View cube (plan 01 checklist, design-system section 2) | Cube outlines are `INK_2` with `SURFACE` labels. | Faces fill from `INK` to `INK_3` by how squarely they face the eye, outlines are `INK` (nearly the viewport colour), labels are `SURFACE`, the hovered face is `ACCENT`. Legibility over a cloud unchecked. | behaviour | revise design | `3374e59` |
| D-071 | 03 | Display popover (design-system section 6) | The sliders are named "EDL strength" and "EDL radius". | The sliders are named "Strength" and "Radius (px)" under a rule, with no EDL caption (parked minor from task 3). | behaviour | fix app | `3374e59` |
| D-072 | later | Display popover (design-system section 9) | Uniform colour shows a swatch row and a hex field. | Uniform shows egui's inline colour picker under the mode grid, not a swatch row; no hex field. | missing feature | defer | |
| D-073 | later | Plane and Clip box tools (design-system section 9) | Values carry a unit: "0.05 m" thickness, "+X face · 0.84 m". | The Plane thickness field reads "0.010" and Clip and Transform fields show bare numbers, because the cloud's unit is the source's and is not known (see D-065). | data | defer | |
| D-074 | 03 | Measure label (design-system section 11) | The viewport label shows "#3 · 8.412 m" and the "Δx · Δy · Δz" line together. | The delta line shows only under the highlighted measure; other labels show "#n · length". Chosen in task 6 to keep the viewport quiet. | behaviour | revise design | `3374e59` |
| D-075 | 03 | Inspect card (design-system section 9) | The card lists X Y Z, RGB, Intensity, Class, Cloud. | The card also lists Normal and every other attribute the hit has, a "Node r0 record 7" line and a note that picks use the loaded detail, not a full-resolution search. | behaviour | revise design | `3374e59` |
| D-076 | 03 | View bar (design-system section 6) | Buttons are named Fit all, Persp, Ortho, EDL, Display. | Buttons are 32 px icon buttons (corners-out, perspective, square, circle-half, palette) with the name and key in a tooltip. | behaviour | revise design | `3374e59` |
| D-077 | 03 | Selection bar (design-system section 8) | Actions are written with their keys: Delete (`Del`), Assign to <class> (`Enter`), Clear (`Esc`). | Buttons read "Delete", "Assign to <class>", "New class…", "Clear"; the keys show in tooltips only. | behaviour | revise design | `3374e59` |
| D-078 | later | Dialogs, Unsaved changes (design-system section 10) | The body counts the unsaved edits. | The body does not count them; the scene tracks a revision, not an edit count. | missing feature | defer | |
| D-079 | later | Dialogs, New class (design-system section 10) | Colours are picked from a swatch row. | The Colour field is egui's colour button and popup, not a swatch row. | missing feature | defer | |
| D-080 | later | Dialogs, Filters (design-system section 10) | An "Applies to" choice: Visible clouds or Current selection. | There is no choice; filters run on the selected cloud. | missing feature | defer | |
| D-081 | 04 | Dialogs, Filters (design-system section 10) | A modal with a dimmed backdrop; the primary applies the result. | The dialog is a non-modal window with no backdrop and stays open after "Find outliers" or "Find small clusters", so parameters can be tuned and re-run against the visible result. Enter keeps its global meaning (Assign last class) because the window is not modal. Esc closes the window first; a second Esc clears the pending selection. Shift and Alt still add and subtract; the primary shows that hint in a tooltip. | behaviour | revise design | `7dc2187` |
| D-082 | 04 | Dialogs, Open (design-system section 10) | Each file shows its size and a status (needs convert, cache ready); the primary can read "Convert 2 and open 3". | Each source shows its name only and the primary reads "Open N clouds". The UI thread never reads the disk, so it cannot know the size or whether a cache exists. | behaviour | revise design | `7dc2187` |
| D-083 | later | Dialogs, Open (design-system section 10) | A time and disk estimate for the conversion; a "Change…" button for the cache folder. | Neither exists. The cache folder reads "Next to each source", where the converter writes `<stem>.octree`. | missing feature | defer | |
| D-084 | later | Empty state (design-system section 11) | A Recent scenes list on the welcome card. | The app keeps no list of recent scenes. | missing feature | defer | |
| D-085 | later | First conversion (design-system section 11) | A coarse preview while the first cloud converts, a stage list (Read done, Sorting current, Index pending) and a time estimate. | A card shows the cloud name, a progress bar, the converter's one message and a note that the cloud appears when its cache is ready. No preview, stage list or estimate: the converter reports one message and a fraction. | missing feature | defer | |
| D-086 | 04 | Missing source (design-system section 11) | The banner reads "<file> was moved or renamed" and "Its cache and edits are kept." | The banner names the missing `.octree` folder, because a saved scene points at caches, not at source files, and its edits and measurements are kept only if the folder is relinked: "Relink its .octree folder to keep its edits and measurements." | data | revise design | `7dc2187` |
| D-087 | later | Stale cache (design-system section 11) | A warning banner "<name> source changed" with Rebuild cache and Keep old buttons when the source file is newer than its cache. | No banner. The app never compares a source file with its cache: `SourceIdentity::from_cache` fingerprints the cache's own files, to validate saved layers and measurements. Rebuild cache stays a cloud row action. | missing feature | defer | |
| D-088 | later | Toasts (design-system section 11) | An info toast with an Undo link after Delete; an error toast always offers a fix action ("Choose folder…"). | No info toast. The error toast offers "Choose destination…" for a failed destination and "Conversion settings…" for a memory error; other errors offer Dismiss only. | missing feature | defer | |
| D-089 | later | Command palette (design-system section 7) | A footer line lists recent commands. | No footer; the app keeps no command history. | missing feature | defer | |
| D-090 | 04 | Keyboard sheet (design-system section 7) | Not specified. | The sheet lists every menu command that has a key, including the menu-only Ctrl Q and Ctrl A, because it is generated from the command registry. | behaviour | revise design | `7dc2187` |
| D-091 | 04 | Command palette (design-system section 10) | Dialogs are 420 wide at most; the palette has no stated width. | The palette is 520 wide, to fit a label and its key cap on one row. | behaviour | revise design | `7dc2187` |
| D-092 | 04 | Dialogs, New class (design-system section 10) | The dialog is "New class from selection" and its primary reads "Create and assign". | The title is always "New class". The primary reads "Create and assign" only with a pending selection and "Create class" otherwise, because the class list's + button opens the same dialog. | behaviour | revise design | `7dc2187` |
| D-093 | 04 | First conversion (design-system section 11) | The card has a "Cancel" button. | The card has an icon-only X button with the tooltip "Cancel opening". | behaviour | revise design | `7dc2187` |
| D-094 | 04 | Dialogs, Filters (design-system section 10) | The Removes and Misses cards sit side by side. | They do, and both are as tall as the taller one (measured one frame, applied the next). | egui | fix app | `7dc2187` |
| D-095 | 04 | Command palette (design-system section 7) | Typing a class name or ASPRS code suggests "Assign selection to <class>". | The entry reads "Assign to <code> <name>", the Edit menu's wording, and matches on either. | behaviour | revise design | `7dc2187` |
| D-096 | 05 | Icons, Grid and sizes (design-system section 5 rules) | Icons are 16 px in chrome and 20 px on the tool rail. 12 px inline icons are not adopted. | The board shows a 12 px inline size with a 2 px stroke. | design error | revise design | `7d07103` |
| D-097 | 05 | Curl, Type (design-system section 14) | Dialog titles are Inter SemiBold 14, not Roboto Slab. | The Type panel lists "board and dialog titles" in Roboto Slab 700. | design error | revise design | `7d07103` |
| D-098 | 05 | Curl, Parameters (design-system section 14) | The Points column is the target N (520, 330, 170) and "rows" for the row layouts. | The table shows the drawn count, loose points included. | design error | revise design | `7d07103` |
| D-099 | 05 | Curl, Colour; Icons, Colour roles (design-system sections 2 and 14) | Point blue fills the focus ring, progress fill and handles. The primary button uses ACCENT_TEXT; the active tool is a SELECTED fill with an ACCENT_TEXT icon. | Both panels list Point blue for the active tool, the primary button or action, and focus. | design error | revise design | `7d07103` |
| D-100 | 05 | Tools, Measure; States, Measure and inspect (design-system section 9) | The highlighted measure (selected in the Measures list) is drawn in `SKY`; other measures stay `MEASURE`. | Both boards draw every measure line in `MEASURE`, including the highlighted #3. | design error | revise design | `7d07103` |
| D-101 | 05 | States, Missing source and stale cache (design-system section 11) | The stale-cache banner is a warning banner: `WARNING` text and icon on `WARNING_FILL`. | The board fills it with `ERROR_FILL` and sets the text in `INK`. | design error | revise design | `7d07103` |
| D-102 | 05 | States, Toasts (design-system section 11) | The error toast sets `ERROR` text and icon on `ERROR_FILL`. | The board shows a white card with only the icon in `ERROR`. | design error | revise design | `7d07103` |
| D-103 | 05 | Tools, Measure labels; States, measure label (design-system section 9) | Overlay text on the viewport is light text on `VIEWPORT`, never `INK`. The app draws measure labels in light text on a dark backing plate. | The boards draw measure labels as white chips with `INK` text. | design error | revise design | `7d07103` |
| D-104 | later | Dialogs, Export LAS / LAZ (design-system section 10) | Footer shows the size and file estimate. | LAZ exports show the file count only; LAZ size depends on the data. | data | defer | |
| D-105 | 05 | Registration (design-system section 15) | Board 07 shows the target and the moving cloud in two viewports side by side. | One viewport with a Show control (Both, Target, Moving; `Tab` cycles) and a camera per mode. The renderer draws one camera under one node budget, and a second view would double the streaming work (spec 7.3). | performance | defer | |
| D-106 | 05 | Registration (design-system section 15) | Four steps: Choose clouds, Pick point pairs, Refine (ICP), Apply. | Five steps: Clouds, Pairs, Region (optional), Refine, Review. Region limits the refine to the shared part; Review shows both results, the guard's verdict and the warnings before Apply. | behaviour | revise design | `d78702b` |
| D-107 | 05 | Registration (design-system section 15) | The primary button reads "Align (3 pairs)" and the panel has one title. | Each step has its own caps header ("Clouds", "Point pairs", "Region", "Refine", "Result"). Pairs ends with Next, with the pair RMSE and pick precision above it; Review ends with "Apply to {moving}". | behaviour | revise design | `d78702b` |
| D-108 | 05 | Registration (design-system section 15) | The Register panel is a panel of its own, apart from the Inspector (spec 7.5). | The Register panel takes the Inspector's place (280 wide) while the tool is active; leaving the tool restores the Inspector. | behaviour | revise design | `d78702b` |
| D-109 | 05 | Registration (design-system section 15) | Each pair row lists the target and moving coordinates beside its error (spec 7.2.2). | A row shows the pair number, its error and its error after refine. The coordinates are in the row's hover ("Target x y z · Moving x y z"), because six coordinates and two errors do not fit 280 px. | design error | revise design | `d78702b` |
| D-110 | 05 | Registration (design-system section 15) | A "Use as reference" button sits beside the Reference combo (spec 7.2.1). | No panel button. The Reference combo in the Clouds step and the cloud row's menu in the Scene panel set the reference. | behaviour | revise design | `d78702b` |
| D-111 | 05 | Registration (design-system section 15) | A pair row can be removed from the row. | `Del` (or Backspace) removes the selected pair. Rows have no remove control. | behaviour | revise design | `d78702b` |
| D-112 | 05 | Registration (design-system section 15) | Review puts each label and its Pairs and Refined values on one line, the Show radio and Colour by residual on one line, and Charts… and Export report… on the row with Discard and Apply (spec 7.2.5). | Each label takes its own line with the two values in columns below it, because two values beside a label do not fit 280 px. The Show radio and Colour by residual are on lines of their own and hidden without a current refinement (Colour by residual also while the map cannot show). Charts… and Export report… are on a row above Discard and Apply. | design error | revise design | `d78702b` |
| D-113 | 05 | Registration (design-system section 15) | `WARNING` marks slow, stale and missing states (section 2). | Review draws the guard's refusal, the "Refine is out of date" note, engine warnings ("! …") and the reasons the pairs do not solve in `WARNING`. | behaviour | revise design | `d78702b` |
| D-114 | 05 | Registration (design-system section 15) | The residual legend sits at the viewport's bottom left above the scale bar: the ramp, "−18 mm … +18 mm" and "grey: no value or beyond the range" (spec 8.10; reworded by D-135). | The legend sits at the bottom left with no scale bar under it, because the app has no scale bar (D-059). | missing feature | defer | |
| D-115 | 06 | Registration (design-system section 15) | Board 07 shows the point pairs as a panel section with the Pairs step, in the Register panel. | Align by pairs shows the pairs in a floating dialog at the viewport's top left, with a Residual column, an enable checkbox per pair, re-pick and remove buttons, and Clear all; the Inspector stays in place so History updates live. | behaviour | revise design | a909e7e |
| D-116 | 06 | Registration (design-system section 15) | One Register tool (`R`, `INTERSECT`) with a five-step bar: Clouds, Pairs, Region, Refine, Review. | Two tools: Align by pairs (`R`, `CROSSHAIR`, no step bar) and Fine align (ICP) (`Shift R`, `INTERSECT`, four steps: Clouds, Region, Refine, Review) that refines from the cloud's current transform with optional anchors. | behaviour | revise design | a909e7e, 32743eb |
| D-117 | 06 | Inspector (design-system section 15) | No board shows a transform history or a matrix editor. | The History panel (a dock tab beside the Inspector; rows, Copy, Revert to here, Apply inverse, Matrix…, Export CSV…) and a non-modal "Cloud matrix" dialog. | missing feature | revise design | 17a1afd |
| D-118 | 06 | Transform tool (design-system section 9) | A Space toggle (World, Cloud) in the options bar. | No Space toggle; the handles follow the scene X, Y and Z axes only. | missing feature | defer | |
| D-119 | 06 | Transform tool (design-system section 9) | A Snap checkbox "Snap 0.01 m". | Snap is Ctrl held while dragging, in steps of 0.1 and 5°; no checkbox. 0.01 m is sub-pixel at site zoom and would look like no snap, and Shift stays free for selection. | behaviour | revise design | |
| D-120 | 06 | Cloud selection (design-system sections 6 and 9) | No board shows a selection highlight in the viewport or an Inspector for several clouds. | Selected visible clouds get a dashed `SKY` box; with several clouds selected the Inspector shows a summary only. | missing feature | revise design | |
| D-121 | 06 | 10 Toolbars, grouped rail | One button per group with triangle, flyout and Shift cycling. | One button per tool, no groups. | missing feature | fix app | d37f250 |
| D-122 | 06 | 10 Toolbars, dock | Panels dock, float, collapse and close; right column only. | Fixed left and right side panels. | missing feature | fix app | 38175f7 |
| D-123 | 06 | 10 Toolbars, icon strip | Dock collapses to a 40 px icon strip with popovers. | No icon strip. | missing feature | fix app | 38175f7 |
| D-124 | 06 | 10 Toolbars, layout file | Layout and shown tools remembered per user; Reset layout. | Not built. | missing feature | fix app | 27ad727 |
| D-125 | 06 | 04 Icons, button states (DS §4) | A disabled button keeps its name and key in the tooltip and adds the reason. | The rail's tooltip shows only the reason. | behaviour | fix app | d37f250 |
| D-126 | 06 | 01 Workspace, view bar | View bar has Fit selected. | View bar starts at Fit all. | missing feature | fix app | d37f250 |
| D-127 | 06 | 10 Toolbars, dock | A Results panel (`LIST_CHECKS`) is a dock tab and a Window menu row. | No Results panel; the Window menu lists Scene, Classes, Measures, Inspector, History and Charts. | missing feature | fix app | 8f72756 |
| D-128 | 06 | Transform tool (design-system section 9) | One undo step per handle drag. | Drags and typed values preview inside a "Move and rotate" dialog session (Move/Rotate switch, X/Y/Z move and rotate fields, Undo, Reset, Cancel, Apply); Apply records one undo step and one `Transform` history step. Leaving the tool or changing the selection keeps the pending change. | behaviour | revise design | |
| D-129 | 06 | Clip box tool (design-system section 7) | One clip box per cloud, edited in the Inspector. | Two boxes: a world-space scene box with yaw that clips every cloud, and the cloud box. Each is Shown and Active on its own. A Clip box window types centre, size, yaw and steps, and aligns the scene box to a wall from two picks. Named boxes live in a Boxes dock tab. Box outlines are drawn without depth testing. | behaviour | revise design | |
| D-130 | 06 | Measure modes and labels (design-system section 9) | Labels "#3 · 8.412 m"; each finished measure is one undo step. | Labels carry no unit suffix (source units, D-065) and sit at the midpoint of the last drawn segment. A finished measure is not an undo step; delete is the row's trash button, as for Distance. | behaviour | revise design (agent, owner to confirm) | |
| D-131 | 06 | Results panel and Section tool (design-system sections 9 and 16) | Results rows show a registration metric such as "RMS 3.1 mm"; a section selects points. | Registration rows reuse the Inspector's metric text ("score 6.1 mm", "pair RMSE 6.1 mm"). The slab clips the view only: Lasso, Plane, filters and registration ignore it (extraction tests it, plan 10). The Inspector shows a Section header while the tool is on or a section is applied. Section rows toggle applied on click and ignore Ctrl/Shift multi-select. | behaviour | revise design (agent, owner to confirm) | |
| D-132 | 06 | Section output (design-system sections 7, 9 and 10) | A section is exported as DXF and PNG; fitted lines show with the section; Results rows select like the Registration rows. | Fitted lines draw only in the Section tool, on the applied section. Section rows join a multi-selection with Ctrl/Shift without changing the applied section. `Show chart` is on registration rows only; a section row's residual chart shows when it is selected and Charts is open. | behaviour | revise design (agent, owner to confirm) | |
| D-133 | 06 | Orthophoto export (design-system sections 7 and 10) | The export renders offscreen; a vertical section's frame runs along the line from its start. | Orthophoto export drives the viewport's own engine, so the viewport shows the export tiles while it runs and cannot be orbited. The vertical section frame runs left to right from the view side. Empty pixels are white. Section PNGs have no report of their own. | behaviour | revise design (agent, owner to confirm) | |
| D-134 | 06 | Georeference (design-system sections 5, 9, 15 and 16) | Control points belong to the scene's clouds. | Control picks may sit on any cloud, so each stores its cloud id beside the `PickRef`. The EPSG field writes the scene as typed, outside Apply and undo. Import CSV appends rows. The record stays after Ctrl Z. The LAS processing report and world files carry no CRS. | behaviour | revise design (agent, owner to confirm) | |
| D-135 | 08 | Scalar fields (design-system sections 6, 15 and 16) | The Display popover had no Scalar entry. | The popover gains Scalar, a Field chooser, Low and High and a histogram with handles. Points beyond the clamp draw grey, which also changes registration's residual map. Show chart and Export report… for analysis rows arrive with plan 02's first operation; Recompute is listed but disabled until an operation registers. The field file's node table is written first, with offsets computed from node counts. | behaviour | revise design (agent, owner to confirm) | |
| D-136 | 08 | Cloud-to-cloud distance (design-system sections 7, 10 and 16) | The design lists a Method row (Nearest point, M3C2), a tolerance in the Charts panel and statistics beside the chart. | No Method row until M3C2 ships. The tolerance is typed in the dialog and stored with the run. The Charts panel has no caption, so statistics sit in the chart legend and the tolerance is two vertical markers. | behaviour | revise design (agent, owner to confirm) | |

| D-137 | 08 | M3C2 distance (design-system sections 7 and 10) | The design has one distance dialog titled by operation and a Tolerance for every method. | The dialog title follows the Method row (M3C2 distance), Tolerance is hidden for M3C2 and Max depth reuses the Cutoff value. The core points are a sidecar `<stem>.cores.csv` beside the field file, copied on Save and into exported report folders as `core_points.csv`; Visible part writes none. | behaviour | revise design (agent, owner to confirm) | |
| D-138 | 09 | Ground filter (round 09 classify spec section 4) | One cloth runs over all visible clouds in the world frame. | Ground runs on the selected cloud in its own file frame, like every filter. It reuses `FilterSpec`, edit jobs and layers, and the edit layer is per cloud. A multi-cloud site needs one run per cloud and keeps only the last ground model. | behaviour | defer | |
| D-139 | 09 | Ground filter (classify spec section 4) | The terrain raster is the mean height of the ground points (D4). | The raster is the cloth height, so the ground model job needs only the coarse level and no second full-resolution pass. Contours are smoothed by the cloth's rigidness. | performance | defer | |
| D-140 | 09 | Ground filter (classify spec section 4) | The cloth extent is the eligible points' box. | The extent is the octree's bounding box in plan, known before the raster pass. A clip box over a small part of a large cloud allocates unused cells and meets the 16 M cell cap sooner. | performance | defer | |
| D-141 | 09 | Ground filter (classify spec section 4) | A "Preview · coarse" pass shows a result before the full run. | No preview pass. The edit job's progress starts within the raster pass, because existing filters have no preview. The user waits for the full pass (about a minute at 2B points) to see the result. | missing feature | defer | |
| D-142 | 09 | Ground filter report (classify spec section 4) | Report counts and the residual histogram are full resolution. | They come from the coarse sample level and are labelled as such. The full-resolution ground count is the pending selection's, so shares differ slightly. | performance | defer | |
| D-143 | 09 | Contours (classify spec section 5) | Contours show in the viewport at any interval. | The viewport skips contours above 200,000 vertices and the dialog says so, because egui paints line segments on the CPU each frame; the DXF is still written. A GPU line pass in the renderer is the upgrade. | performance | defer | |
| D-144 | 09 | Contours (classify spec section 5) | Export contours settings are a dialog's own state. | Interval, index, range and the Show in viewport toggle live on the ground model and are saved with the scene, so a reopened scene shows its contours; a new ground run inherits the old settings, which the user may not expect. | behaviour | defer | |

## Plan 03 rulings

Owner autonomy, Task 9 checkpoint (2026-12-11).

Ruling: D-069 revise design (already edited) — six faces need six labels.
Ruling: D-070 revise design — shaded 3D cube with INK outlines was the owner's request (2026-12-11) — cost: none.
Ruling: D-071 fix app — rename sliders "EDL strength" / "EDL radius (px)" — cheapest match to design — cost: none.
Ruling: D-074 revise design — delta line only under the highlighted measure keeps the viewport readable — cost: none.
Ruling: D-075 revise design — extra attributes are useful; node line and disclaimer explain provenance — cost: none.
Ruling: D-076 revise design — icon buttons with name+shortcut tooltips, view bar too narrow for words — cost: none.
Ruling: D-077 revise design — keys live in tooltips, matching rail and view bar — cost: none.
Ruling: D-050 stays plan 04 defer (Open dialog Advanced arrives there).
Ruling: parked minors from tasks 1-7 fixed in task 9 along with D-071, before the final review.

## Plan 04 rulings

Owner autonomy, Task 8 checkpoint (2026-12-11).

Ruling: D-008 — defer — Preferences needs a settings store; Plan cell `later`. Controller, 2026-12-11; owner review pending.
Ruling: D-009 — defer — `Ctrl ,` and `Ctrl E` need Preferences and an export dialog; Plan cell `later`. Controller, 2026-12-11; owner review pending.
Ruling: D-024 — fix app — the last Inter number boxes were the point-budget and EDL sliders, fixed with the monospace drag style. Controller, 2026-12-11; owner review pending.
Ruling: D-030 — defer — Preferences… needs a settings store; Plan cell `later`. Controller, 2026-12-11; owner review pending.
Ruling: D-058 — defer — "Save as default for new scenes" needs Preferences; Plan cell `later`. Controller, 2026-12-11; owner review pending.
Ruling: D-078 — defer — the scene tracks a revision, not an edit count; Plan cell `later`. Controller, 2026-12-11; owner review pending.
Ruling: D-079 — defer — a swatch row is a new widget with no behaviour behind it; Plan cell `later`. Controller, 2026-12-11; owner review pending.
Ruling: D-080 — defer — filters run on the selected cloud only; Plan cell `later`. Controller, 2026-12-11; owner review pending.
Ruling: D-081 — revise design — a non-modal Filters window lets parameters be tuned and re-run; the primary also gets its "Shift adds, Alt subtracts" tooltip back. Controller, 2026-12-11; owner review pending.
Ruling: D-082 — revise design — the UI thread never reads the disk, so file size and cache status cannot be shown. Controller, 2026-12-11; owner review pending.
Ruling: D-083 — defer — conversion estimates and a cache-folder chooser need converter support; Plan cell `later`. Controller, 2026-12-11; owner review pending.
Ruling: D-084 — defer — the app keeps no list of recent scenes; Plan cell `later`. Controller, 2026-12-11; owner review pending.
Ruling: D-085 — defer — the converter reports one message and a fraction; Plan cell `later`. Controller, 2026-12-11; owner review pending.
Ruling: D-086 — revise design — a saved scene points at caches, so the banner asks to relink the .octree folder. Controller, 2026-12-11; owner review pending.
Ruling: D-087 — defer — comparing a source with its cache needs new identity checks; Plan cell `later`. Controller, 2026-12-11; owner review pending.
Ruling: D-088 — defer — an info toast with Undo needs action names in the undo stack; Plan cell `later`. Controller, 2026-12-11; owner review pending.
Ruling: D-089 — defer — recent commands need a command history; Plan cell `later`. Controller, 2026-12-11; owner review pending.
Ruling: D-090 — revise design — generating the sheet from the registry keeps it complete, menu-only keys included. Controller, 2026-12-11; owner review pending.
Ruling: D-091 — revise design — a label and its key cap need 520 points. Controller, 2026-12-11; owner review pending.
Ruling: D-092 — revise design — the class list's + button opens the same dialog, so the title and primary vary. Controller, 2026-12-11; owner review pending.
Ruling: D-093 — revise design — an icon button with a tooltip fits the card's title row. Controller, 2026-12-11; owner review pending.
Ruling: D-094 — fix app — equal card heights match the board. Controller, 2026-12-11; owner review pending.
Ruling: D-095 — revise design — the Edit menu's wording keeps menu and palette consistent. Controller, 2026-12-11; owner review pending.

## Plan 05 rulings

Task 1 rulings confirmed at the Task 7 checkpoint.

Ruling: D-028, D-029, D-031, D-032, D-033, D-034, D-036, D-037, D-038, D-039, D-040, D-042, D-043, D-053, D-054, D-057, D-059, D-060, D-062, D-063, D-064, D-066, D-067, D-068, D-072 — defer — each needs a feature round 04 does not build; Plan cell `later`. Controller, 2026-12-11; owner review pending.
Ruling: D-041, D-065, D-073 — defer — the converter gives no time estimate and the cloud's unit is not known; Plan cell `later`. Controller, 2026-12-11; owner review pending.
Ruling: D-055 — revise design — colour mode and point size are per cloud, so the popover edits the selected cloud and reads "Display · <cloud name>". Controller, 2026-12-11; owner review pending.
Ruling: D-056 — revise design — uniform colour is set per cloud in the Display popover, so the Inspector has no Color section. Controller, 2026-12-11; owner review pending.
Ruling: D-061 — revise design — a screen-space outline is wrong once the view orbits; the `PENDING` points carry the selection. Controller, 2026-12-11; owner review pending.
Ruling: D-096 — revise design — the board drops the 12 px inline size; section 5 keeps 16 and 20; board edited. Controller, 2026-12-11; owner review pending.
Ruling: D-097 — revise design — the Type panel keeps Roboto Slab for the wordmark and board titles; dialog titles are Inter SemiBold 14; board edited. Controller, 2026-12-11; owner review pending.
Ruling: D-098 — revise design — the Parameters table shows the target N; board edited. Controller, 2026-12-11; owner review pending.
Ruling: D-099 — revise design — the Curl and Icons colour panels give Point blue the roles in sections 2 and 14; board edited. Controller, 2026-12-11; owner review pending.
Ruling: D-100 — revise design — the highlighted measure is SKY on Tools and States, as the app draws it; board edited. Controller, 2026-12-11; owner review pending.
Ruling: D-101 — revise design — the stale-cache banner is a warning banner; board edited. Controller, 2026-12-11; owner review pending.
Ruling: D-102 — revise design — the error toast is ERROR on ERROR_FILL; board edited. Controller, 2026-12-11; owner review pending.
Ruling: D-103 — revise design — measure labels are light text on a dark plate, as the app draws them; board edited. Controller, 2026-12-11; owner review pending.

## Round 05 plan 06 rulings

Ruling: D-115 — revise design — pairs sit in a floating dialog so the Inspector's History stays visible while picking; board 07 to be edited. Controller, 2026-12-13; owner review pending.
Ruling: D-116 — revise design — pair picking and ICP are two tools with their own keys and sessions; board 07 to be edited. Controller, 2026-12-13; owner review pending.
Ruling: D-117 — revise design — the History section and matrix dialog are on no board; boards to gain them. Controller, 2026-12-13; owner review pending.

## Round 06 plan 02 rulings

Ruling: D-121 to D-126 — fix app — grouped rail, dock, floating panels, icon strip, layout file, tooltips with name and key, and Fit selected on the view bar are built. Plan 02.
Ruling: D-127 — defer — the Results list belongs to a later round; its panel is added with it. Plan 02, owner review pending.
Ruling: board check — the image-level comparison of `dock_default`, `rail_groups`, `rail_flyout_measure` and `dock_icon_strip` with boards 00 and 10 was not made (boards unreachable to the implementer); the rows above record the differences found against the spec. Parked for the owner.

## Board updates (plan 05)

Main: applied D-055, D-056, D-045; already on board none; new rows none; artifact version 1797030981-b914. Also matched design-system sections 1 and 6 (nine principles, options bar Navigate note).
Icons: applied D-020, D-017; already on board D-010, D-014; new rows D-096; artifact version 1797030981-b914. D-023 and D-027 have no element on the board. Also matched section 2 (Surface token) and section 4 (radius list).
Curl: applied D-016; already on board none; new rows D-097, D-098, D-099 (also Icons); artifact version 1797030981-b914. D-027: the board states no font licences.
Workspace: applied D-055, D-056, D-045, D-069, D-070, D-076; already on board D-049; new rows none; artifact version 1797031216-c524. Also dropped the extra divider before Register (section 6 row C, last group).
Menus: applied D-035, D-091, D-095; already on board D-090 menu-only keys (Quit Ctrl Q, Select all Ctrl A); new rows none; artifact version 1797031222-31c7. D-090: the board has no keyboard sheet, so the Help menu note says the sheet lists every keyed command. Also matched section 7 item padding 6 x 10.
Selection: applied D-061, D-077; already on board none; new rows none; artifact version 1797031236-465a. Also dropped the extra divider before Register.
Tools: applied D-074; already on board none; new rows D-100; artifact version 1797031436-ca6b. D-075, D-069, D-070, D-076: no element on the board (the Inspect card is on States, the view cube and bar are not shown). Also matched section 12 (compact status line).
Dialogs: applied D-081, D-082, D-092; already on board none; new rows none; artifact version 1797031446-11dd. D-092: the board shows both variants (with a selection, from the class list).
States: applied D-075, D-086, D-093; already on board D-074 (measure label); new rows D-100 (also Tools), D-101, D-102; artifact version 1797031452-8833. Also set the Performance popover link to "Open Preferences" (sections 11 and 12, D-017).
Polish and Task 7: Selection, Menus, Workspace and Dialogs review fixes (artifact version 1797031615-3443); D-096 to D-103 applied (artifact version 1797031711-6539).

## Round 05 plan 05 rulings

Task 7 (2026-12-12). Board 07 was not compared with the app: the real-app capture did not run on this machine (PROGRESS.md, plan 05), so "Design says" comes from the spec and the design system, and the comparison is on the owner list.

Ruling: D-028, D-036 — fix app — `R` and the rail button exist (`f6c2edc`); the pinned Preferences button stays with D-008. Controller, 2026-12-12; owner review pending.
Ruling: D-105 — defer — a second viewport doubles the streaming work (spec 7.3); it returns if Show switching is too slow on real data. Controller, 2026-12-12; owner review pending.
Ruling: D-106 — revise design — Region and Review are steps the spec added to the board's four. Controller, 2026-12-12; owner review pending.
Ruling: D-107 — revise design — each step names its own panel and the primary names the cloud it moves. Controller, 2026-12-12; owner review pending.
Ruling: D-108 — revise design — the panel takes the Inspector's place, so the right column never holds two panels. Controller, 2026-12-12; owner review pending.
Ruling: D-109 — revise design — the hover keeps the coordinates without widening the row. Controller, 2026-12-12; owner review pending.
Ruling: D-110 — revise design — the Reference combo and the cloud row menu already set it, so a button repeats them. Controller, 2026-12-12; owner review pending.
Ruling: D-111 — revise design — `Del` follows every other list in the app. Controller, 2026-12-12; owner review pending.
Ruling: D-112 — revise design — label above values fits 280 px; the controls that depend on a current refinement hide without one. Controller, 2026-12-12; owner review pending.
Ruling: D-113 — revise design — guard, stale and warning sentences are warnings, so they use `WARNING`. Controller, 2026-12-12; owner review pending.
Ruling: D-114 — defer — the legend has no scale bar to sit above until D-059 is built. Controller, 2026-12-12; owner review pending.
Ruling: D-063 — wording only — "App does" now names Move, Rotate, Scale and Pivot, since Scale arrived in plan 01; the decision stays defer. Controller, 2026-12-12; owner review pending.

## Round 06 plan 01 rulings

Ruling: D-063 — wording only — "App does" now names the Move and Rotate handles, the two modes and the Ctrl snap; the decision (defer) is left to the owner. Controller, 2026-12-13; owner review pending.
Ruling: D-118 — defer — world axes cover the registration and site work the handles were asked for. Controller, 2026-12-13; owner review pending.
Ruling: D-119 — revise design — Ctrl snap with 0.1 and 5° replaces the 0.01 m checkbox. Controller, 2026-12-13; owner review pending.
Ruling: D-120 — revise design — the selection box and multi-cloud summary are in design-system sections 6 and 9. Controller, 2026-12-13; owner review pending.

Ruling: D-130 — revise design (agent, owner to confirm) — Measure modes, labels without unit suffix at the last segment's midpoint, and no undo step per measure are in design-system section 9. Plan 08.
Ruling: D-127 — fix app — the Results panel (registration and section rows) is a dock tab and a Window menu row. Plan 09.
Ruling: D-131 — revise design (agent, owner to confirm) — Results metric text reuses the registration metric, the section slab clips the view only and is ignored by selections, and the Inspector shows a Section header. Plan 09.
Ruling: D-132 — revise design (agent, owner to confirm) — fitted lines only in the Section tool, Ctrl/Shift multi-select on section rows, Show chart on registration rows only. Plan 10.
Ruling: D-133 — revise design (agent, owner to confirm) — the viewport shows the export tiles while an orthophoto runs, the vertical section frame runs left to right from the view side, empty pixels are white, section PNGs have no report of their own. Plan 11.
Ruling: D-134 — revise design (agent, owner to confirm) — control picks may sit on any cloud, so each stores its cloud id beside the `PickRef`; the EPSG field writes the scene as typed, outside Apply and undo; Import CSV appends rows; the record stays after Ctrl Z; the LAS processing report and world files carry no CRS. Plan 12.
Ruling: D-135 — revise design (agent, owner to confirm) — Scalar entry in Display, grey beyond the clamp (registration's residual map too), Show chart and Export report… for analysis rows from plan 02, Recompute disabled until an operation registers, field node table written first. Round 08 plan 01.
Ruling: D-136 — revise design (agent, owner to confirm) — no Method row until M3C2, tolerance typed in the dialog, statistics in the chart legend. Round 08 plan 02.
Ruling: D-137 — revise design (agent, owner to confirm) — dialog title follows the method, Tolerance hidden for M3C2, core CSV as a sidecar beside the field file. Round 08 plan 04.

## Owner real-app checklist

Status: open. Plan 03 task 8 could not capture the app (no display; `--screenshot` saves nothing), so the items under "Plan 03" were never seen in the real app. Open a cloud (`C:/Users/eugenio.moreira/cirrus-data/tja-drone.octree`) at 100 % and 150 % scaling, check each item against design-system sections 2, 6, 8, 9 and 11, and add a row for every difference.

Plan 01 and 02 items (owner ran these on 2026-12-11; findings pending):

- Viewport background is `VIEWPORT` #20252B (see D-006, fixed in plan 03 task 1).
- View cube faces: outlines and `SURFACE` labels are readable (see D-070).
- Measure, lasso, plane, clip box and pivot overlay colours on real data against the design-system section 2 and 9 colours.
- Warning and error rows are visible on white.
- Icons are crisp at 150 %.
- Window title-bar icon and taskbar icon show the ring mark.

Plan 03, needs a person at the mouse:

- Lasso drag and release: outline in `PENDING`, Shift adds, Alt subtracts, mode radios follow the held key.
- Plane: three picks as numbered discs, dashed `GUIDE` lines between them, then the slab; a straight-line third pick is refused with a reason.
- A pending selection with the selection bar refining: "≥ 1,284,330 selected", "refining · 74% · 2 shapes", the progress bar, the bar floating above the view bar, the Inspector Pending block, and survival across orbit and tool switches.
- Selection bar over a cloud: Delete, Assign to <last class>, the class menu, New class…, Clear; the Deleted group and the "last used" row in the class list.
- Transform and Clip box over a cloud: `SKY` clip edges and pivot cross; Inspector Min and Max fields move the box.
- Measure: picks and lines in `MEASURE`, label plate legible over bright points, delta line under the highlighted measure (`SKY`) and in the Measures list; labels with long names.
- Inspect: the card on a hit (X Y Z, RGB, Intensity, Class, Cloud, footer), card width with long cloud and class names, "No displayed point there." on a miss.
- Display popover: header, colour mode grid, Uniform colour picker inside the popover, Point size, Adaptive size, EDL sliders; opens above the view bar and closes on an outside click; with no cloud selected, "Select a cloud first".
- View bar: Fit all, Perspective and Orthographic selection state, EDL on and off, hover and pressed states on the dark container (1 px border, radius 8, 3 px padding).
- Viewport background with a cloud, EDL on and off, against #20252B.
- Right click versus right drag in the viewport: a right drag orbits and opens no menu; a right click without drag opens the menu (Inspect point, Measure from here, Clear selection); right click over the view cube.
- Hover on the view cube: hovered face turns `ACCENT`, pointer becomes a hand; cube is 74 × 74, 14 px from the top right, labels TOP, FRONT, L, R, BTM, BACK upright.
- 150 % scaling: the view bar, selection bar, popover, inspect card and cube keep their sizes and stay inside the viewport.

Plan 04, needs a person at the mouse (snapshots cannot show these; `--screenshot` saves nothing without a display):

- Dropping files onto the window: the Open dialog appears for sources, `.octree` folders open at once, and a second drop joins the list.
- The first-conversion card over the dark viewport, its indeterminate bar, and the card giving way to the cloud.
- The error toast over a cloud, beside the view bar, and its "Choose destination…" retry.
- Ctrl K and Ctrl / from the viewport and from a focused text field; Enter and Esc in every dialog; the backdrop over the viewport.
- 150 % scaling of every dialog and card.
- Filter dialog with a cloud selected: Parameters rows, the spacing note and Reset link (kinds 2 and 3), cards at equal height (D-094), the primary enabled; the filter window stays above the Welcome card if the last cloud is removed while it is open (the `filter_dialog` snapshot shows the card painted over the window).
- Missing-source banner and Open dialog with real files; the palette's matched-letter emphasis and disabled rows on a cloud.
- Round 08 plan 01, scalar fields in the real app: Scalar ramp and grey beyond the clamp, the legend, the histogram handles live, "Not current" after a nudge, Remove and Ctrl Z, and a LAS export read back in CloudCompare with the extra-bytes field and NaN as no-data. The plan's task 8 machine had no GPU.

Test tooling notes (not divergences):

- The snapshots contain machine-specific numbers (RAM in the performance combo, MiB counters in the status line). Regenerate with `UPDATE_SNAPSHOTS=1` on a new machine.
- The headless harness has no wgpu adapter, so snapshots clear `startup_error` (`CirrusApp::clear_startup_error`) to show the workspace, and the viewport is the flat `VIEWPORT` fill. The viewport cannot be checked from snapshots.
