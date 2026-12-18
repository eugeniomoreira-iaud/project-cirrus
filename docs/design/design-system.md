# Cirrus design system

Status: Canonical. Wins over the artifact boards when they disagree.

Artifact (design boards, private to the owner): https://claude.ai/artifact/YcAAGhkZRjwrCC4nM4YdS2

This file is readable without the artifact. Every rule below is written out in full.

## How to change this file

- Do not edit a rule silently to match the app. If the app and this file disagree, add a row to [divergences.md](divergences.md).
- The owner decides each row: `fix app`, `revise design`, `defer`, `won't fix`. Only a `revise design` decision edits this file, together with the affected artifact board.
- The process is described in section 5 of the round 04 spec: [design-system-adoption-design.md](../specs/round-04/design-system-adoption-design.md).
- The token tables in section 2 are mirrored by constants in `crates/cirrus-app/src/theme.rs`. A unit test keeps the two equal. Change both in the same commit.

Board names used in the section links: Main = 00 Overview, Workspace = 01, Selection = 02, Menus = 03, Icons = 04, Dialogs = 05, States = 06, Registration = 07, Curl = 08 (brand), Tools = 09.

## 1. Principles

Board: Main (00 Overview and principles).

1. Select first, act second. Any tool or filter builds a pending selection. Delete, Assign and New class act on it from one floating selection bar. Nothing commits on mouse-up.
2. One home per control. Each setting lives in exactly one panel or popover. Menus and shortcuts only point to it.
3. Context, not greyed-out fields. The options bar shows the active tool's settings. Transform and Clip values stay editable in the Inspector at all times.
4. Never silent. Every refused action says why in the status line. Errors become toasts with a fix action, not a stuck status bar.
5. Honest progress. Cached, counting and computing read differently. A counting pass shows an indeterminate bar. A lower bound stays a lower bound: "≥ N selected, refining".
6. Keyboard parity. Every command is in a menu with its shortcut shown, and in the Ctrl K command palette. Tooltips name the shortcut.
7. Light chrome around dark data. Chrome is grey and light. The viewport is neutral dark so scan colour stays true.
8. Status is never colour alone. Each status has its own shape and word.
9. Data colours (classes, scalar ramps, scan RGB) belong to the cloud and never style chrome.

Control homes: render settings (colour mode, point size, EDL) in the Display popover; performance tier and budget in the Performance popover; conversion memory and threads in the Open dialog > Advanced; Transform and Clip values in the Inspector; Lasso and Plane tolerance in the options bar; measurements in the Measures tab; undo, redo and save in the Edit and File menus; debug mode and log folder in Help > Diagnostics.

## 2. Colour tokens

Board: Icons (Colour tokens, Colour roles).

Boards were revised to these tokens (D-018).

- Every colour in chrome comes from the tables below. No colour literal outside `theme.rs` (allow-list in plan 01 task 3).
- Text tokens on white reach 4.5:1. `MUTED` and lighter are for borders, icons and disabled text only.
- Selection orange (`PENDING`) and accent blue (`ACCENT`) differ in lightness as well as hue, so they stay distinct for colour-blind users and on RGB scans.
- Purple numbered circles on the boards (`#6D28D9`) are annotations, never UI.

### Neutrals

| Token | Hex | Use |
|---|---|---|
| `INK` | #1F2328 | Primary text. One-colour wordmark. |
| `INK_2` | #3D444C | Body text, icons. |
| `INK_3` | #4B535C | Secondary text, label caps, key-cap text. |
| `MUTED` | #8A939E | Borders, disabled text and icons. |
| `LINE` | #C9CED6 | Control borders, key-cap border. |
| `DIVIDER` | #E4E7EB | Rules between panels, cards, progress track. |
| `HOVER` | #EEF0F3 | Hover fill. |
| `CANVAS` | #F4F5F7 | Window and page background. |
| `SURFACE` | #FFFFFF | Panels, menus, dialogs, fields. |

### Accent

| Token | Hex | Use |
|---|---|---|
| `ACCENT` | #2F6FED | Focus ring, progress fill, on-canvas handles. Called "Point blue" on the boards. |
| `ACCENT_TEXT` | #1D4FB8 | Links, primary button fill, text on `SELECTED`. Called "Accent text" or "Deep point". |
| `SELECTED` | #DCE7FD | Selected fill: active tool button, selected row. |
| `SELECTED_LINE` | #9DB8F5 | Selected border. |
| `SKY` | #8FB3FF | Accent on the dark viewport: handles, clip box edges, pivot, links on dark, highlighted measure. |
| `CIRRUS_BLUE` | #163C8C | App icon tile only. |

### Status

| Token | Hex | Use |
|---|---|---|
| `OK` | #15803D | Success, ready. |
| `WARNING` | #B45309 | Slow, stale cache, missing source. |
| `WARNING_FILL` | #FFFBEB | Warning banner background. |
| `ERROR` | #B91C1C | Failure, destructive actions, Memory low. |
| `ERROR_FILL` | #FEF2F2 | Error banner background. |

### Viewport

| Token | Hex | Use |
|---|---|---|
| `VIEWPORT` | #20252B | Viewport background. Neutral dark. |
| `PENDING` | #FB923C | Pending selection points, lasso outline, plane picks. |
| `GUIDE` | #FDBA74 | Snap and alignment guides, plane preview lines. |
| `MEASURE` | #FACC15 | Measure lines and picks. Viewport only. |
| `AXIS_X` | #F87171 | Transform X axis. Always with the letter X. |
| `AXIS_Y` | #4ADE80 | Transform Y axis. Always with the letter Y. |
| `AXIS_Z` | #60A5FA | Transform Z axis. Always with the letter Z. |

### Data and annotation colours

Documented, not code tokens. They never style chrome.

| Data colour | Hex | Use |
|---|---|---|
| Registration pair 1 | #4D7C0F | Registration point pair, always numbered. |
| Registration pair 2 | #DB2777 | Registration point pair, always numbered. |
| Registration pair 3 | #0F766E | Registration point pair, always numbered. |
| Registration tint, target | #D4D4D8 | Target cloud while registering, Tint on. |
| Registration tint, moving | #A78BFA | Moving cloud while registering, Tint on. |
| Residual ramp, −limit | #2C7BB6 | Moving cloud with Colour by residual; interpolated, clamped at ±d_final. |
| Residual ramp, −limit / 2 | #ABD9E9 | Moving cloud with Colour by residual; interpolated, clamped at ±d_final. |
| Residual ramp, 0 | #FFFFBF | Moving cloud with Colour by residual; interpolated, clamped at ±d_final. |
| Residual ramp, +limit / 2 | #FDAE61 | Moving cloud with Colour by residual; interpolated, clamped at ±d_final. |
| Residual ramp, +limit | #D7191C | Moving cloud with Colour by residual; interpolated, clamped at ±d_final. |
| Residual, no match | #8A939E | Moving point with no planar target sample within the score cut (d_eval), with Colour by residual. |
| Chart series 1 | #0072B2 | Report and chart window series, by order. |
| Chart series 2 | #D55E00 | Report and chart window series, by order. |
| Chart series 3 | #009E73 | Report and chart window series, by order. |
| Class swatches | #A16207 (example) | ASPRS class swatches. User-editable per class. |
| Annotation | #6D28D9 | Board callouts. Never UI. |

## 3. Type

Board: Icons (Type scale), Curl (Type).

| Size | Family and weight | Use |
|---|---|---|
| 11 | Inter SemiBold (600), uppercase, 0.06 em tracking | Label caps: panel headings, group names. |
| 11 | Inter Regular | Small text: counts, secondary lines. |
| 12 | Inter Regular | Chrome: menus, panels, fields, buttons. |
| 12 | JetBrains Mono Regular | Numbers, coordinates, counts, measurements. Also egui monospace. |
| 13 | Inter Regular | Body and help text. |
| 14 | Inter SemiBold (600) | Dialog titles, section titles. |
| 18 | Roboto Slab Bold (700) | Identity only: wordmark. |

Rules:

- Inter Regular and Inter SemiBold carry all UI text. JetBrains Mono Regular carries numbers and coordinates. Roboto Slab Bold carries the wordmark only.
- egui has no weight axis. Each weight is its own named font family. No other weights are bundled (the boards use weight 500 in places; render it as Regular).
- Dense UI stays in Inter so 12 px labels remain legible. The slab is for identity only.
- Inter and JetBrains Mono: SIL OFL 1.1. Roboto Slab: Apache License 2.0. Inter is bundled with its private-use character mappings removed so the Phosphor icon font is not shadowed.
- Key caps (`kbd`): JetBrains Mono 10, 1 px `LINE` border, radius 4, `SURFACE` fill, `INK_3` text, padding 1 px 5 px.

## 4. Spacing, radius, elevation and chrome sizes

Board: Icons (Shape and space, Grid and sizes).

Spacing:

- Grid is 4 px. Scale: 4, 8, 12, 16, 24, 32.

Radius:

| Radius | Applies to |
|---|---|
| 4 | Fields, chips, key caps, menu items |
| 6 | Buttons, tool buttons |
| 8 | Menus, popovers, cards |
| 10 | Dialogs |

Elevation:

- Menus and popovers use one shadow.
- Dialogs use a deeper shadow plus a dimmed backdrop.

Chrome sizes:

| Region | Size |
|---|---|
| Menu bar | 36 high |
| Options bar | 40 high |
| Tool rail | 48 wide |
| Status line | 28 high |
| Dock | 320 wide, resizable 280 to 480 (`DOCK_WIDTH`, `INSPECTOR_WIDTH`, `PANEL_MAX`) |
| Dock icon strip | 40 wide (`DOCK_STRIP_WIDTH`) |
| Dock tab bar | 28 high (`DOCK_TAB_HEIGHT`) |
| Group triangle | Right triangle, legs 4 (`GROUP_TRIANGLE`) |
| Group flyout hold | 300 ms (`GROUP_HOLD`) |
| Tool button | 32 × 32, radius 6, icon 20 |
| Chrome icon button | 32 × 32 minimum hit target, icon 16 |
| Touch hit target | 44 × 44 |

Icon rules:

- One outline family: 24 px design grid, 1.6 px stroke, round caps and joins, no fills, colour from text.
- Live area is 20 × 20 inside 2 px padding.
- Icon size is 16 px in chrome and 20 px on the tool rail. Phosphor regular is used at these sizes.
- Icon colour follows the text colour of its context. Active tool icon uses `ACCENT_TEXT` on `SELECTED`.
- Every icon-only button has a tooltip with its name and shortcut: "Lasso select  L". Tool icons never change meaning between rail, menu and palette.
- A disabled button keeps its tooltip and adds the reason: "Select a cloud first".

Button states: default transparent fill with `INK_2` icon; hover `HOVER` fill; active tool `SELECTED` fill with `ACCENT_TEXT` icon; focus 2 px `ACCENT` ring; disabled `MUTED` icon with a reason tooltip.

## 5. Icon map

Board: Icons (Icon set, 40 glyphs in five groups).

Constants are `egui_phosphor::regular::NAME` (egui-phosphor 0.11). Every name below exists in egui-phosphor 0.11.0 `regular.rs`.

### Tools

| Design glyph id | Label | Phosphor constant | Shortcut | Note |
|---|---|---|---|---|
| `nav` | Navigate | `egui_phosphor::regular::HAND` | Esc | Board glyph revised to a hand. |
| `lasso` | Lasso | `egui_phosphor::regular::LASSO` | L | |
| `plane` | Plane | `egui_phosphor::regular::PARALLELOGRAM` | P | A plane in perspective; the board glyph is a slab (parallelogram with two posts). |
| `move` | Transform | `egui_phosphor::regular::ARROWS_OUT_CARDINAL` | T | |
| `box` | Clip box | `egui_phosphor::regular::CUBE_TRANSPARENT` | C | A 3D box, not a 2D frame. |
| `ruler` | Measure, Distance | `egui_phosphor::regular::RULER` | M | |
| `polyline` | Polyline | `egui_phosphor::regular::LINE_SEGMENTS` | Shift M | Member of the Measure group; no own key. |
| `area` | Area | `egui_phosphor::regular::POLYGON` | Shift M | Member of the Measure group; no own key. |
| `height` | Height | `egui_phosphor::regular::ARROWS_VERTICAL` | Shift M | Member of the Measure group; no own key. |
| `info` | Inspect | `egui_phosphor::regular::INFO` | I | Board glyph is an info circle. |
| `pairs` | Align by pairs | `egui_phosphor::regular::CROSSHAIR` | R | A crosshair: picking matching points. |
| `reg` | Fine align (ICP) | `egui_phosphor::regular::MAGNET` | Shift R (next Register tool) | ICP pulls the moving cloud onto the reference; the Fine align panel uses the same glyph. |
| `rotate` | Rotate | `egui_phosphor::regular::ARROW_CLOCKWISE` | | Transform member. |
| `section` | Section | `icons::SECTION` (custom, U+F000) | S | Clip group member (shown with Clip box); Shift C cycles. |

Group members and one-shot commands added by round 06 (icon rev 2, [tool-icons.md](tool-icons.md); "icon new" means the glyph differs from the board's list above):

| Member | Constant | Note |
|---|---|---|
| Polyline | `LINE_SEGMENTS` | Icon new. Straight legs with vertices. |
| Area | `POLYGON` | Icon new. Picked vertices closing a shape. |
| Height | `ARROWS_VERTICAL` | Icon new. A vertical dimension. |
| Georeference | `MAP_PIN_AREA` | Icon new. A control point on the ground. |
| Thin overlaps | `INTERSECT` | Icon new. |
| Detect planes | `POLYGON` | Shares the Area measure icon (D-140). |
| Segment planes | `BUILDINGS` | Icon new. |
| Find clutter | `BROOM` | Icon new. |
| Export section | `BLUEPRINT` | Icon new. |
| Export orthophoto | `IMAGE_SQUARE` | Icon new. |
| Compute normals | `NORMALS` | Custom, U+F001. |
| Height above ground | `HEIGHT_ABOVE_GROUND` | Custom, U+F002. |
| Height above ground and Vegetation | The filter window, no Removes / Misses cards, both disabled with "Run Ground first" without a ground model; a stale-model line when the cloud changed since the ground run. Height above ground: From and To (m) rows, primary "Find points". Vegetation: Band (Low, Medium, High, All) setting the height range, Scatter over 0.15 and Planarity under 0.7 rows, primary "Find vegetation" and "Export report…" after a run; the Enter class becomes 3, 4 or 5 (created if missing). |
| Cloud-to-cloud distance | `CLOUD_DISTANCE` | Custom, U+F003. |
| M3C2 distance | `M3C2` | Custom, U+F004. |
| Flatness and verticality | `LEVEL` | Custom, U+F005. |

Panel icons (dock icon strip and Window menu): Scene `STACK`, Classes `SWATCHES`, Measures `CLIPBOARD_TEXT`, Inspector `SLIDERS_HORIZONTAL`, History `CLOCK_COUNTER_CLOCKWISE`, Charts `CHART_LINE`, Pairs `LIST_NUMBERS`, Fine align `MAGNET`; Results `LIST_CHECKS`. Strip toggle `CARET_DOUBLE_RIGHT` and `CARET_DOUBLE_LEFT`.

Custom glyphs: the six glyphs above are drawn on Phosphor's 256 grid (16-unit stroke, round caps and joins, dots of radius 12) and ship as a second icon font, `crates/cirrus-app/assets/fonts/cirrus-icons.ttf` (family "Cirrus Icons", code points U+F000 to U+F005). `theme::font_definitions` adds it to the Proportional family right after Phosphor, so the constants in `crates/cirrus-app/src/icons.rs` (`pub use egui_phosphor::regular::*` plus the six) draw like any Phosphor glyph. Sources are `crates/cirrus-app/assets/icons/*.svg`; `scripts/build-icon-font.py` rebuilds the font by hand (`pip install picosvg fonttools`).

### View

| Design glyph id | Label | Phosphor constant | Shortcut | Note |
|---|---|---|---|---|
| `fit` | Fit | `egui_phosphor::regular::CORNERS_OUT` | F | |
| `cube` | Perspective | `egui_phosphor::regular::PERSPECTIVE` | 5 toggles | Board glyph revised. |
| `ortho` | Orthographic | `egui_phosphor::regular::SQUARE` | 5 toggles | |
| `edl` | Eye-dome light | `egui_phosphor::regular::CIRCLE_HALF` | E | Board glyph is a circle with shading lines on one side. |
| `palette` | Color by | `egui_phosphor::regular::PALETTE` | | |
| `eye` | Visible | `egui_phosphor::regular::EYE` | | |
| `eyeoff` | Hidden | `egui_phosphor::regular::EYE_SLASH` | | |
| `pivot` | Pivot | `egui_phosphor::regular::CROSSHAIR_SIMPLE` | | |

### Selection and classes

| Design glyph id | Label | Phosphor constant | Shortcut | Note |
|---|---|---|---|---|
| `target` | Select points | `egui_phosphor::regular::TARGET` | | |
| `invert` | Invert | `egui_phosphor::regular::SELECTION_INVERSE` | Ctrl I | |
| `plus` | Add | `egui_phosphor::regular::PLUS` | Shift | Modifier held while selecting. |
| `minus` | Subtract | `egui_phosphor::regular::MINUS` | Alt | Modifier held while selecting. |
| `tag` | Class | `egui_phosphor::regular::TAG` | Enter | Enter assigns to the last used class. |
| `trash` | Delete | `egui_phosphor::regular::TRASH` | Del | |
| `restore` | Restore | `egui_phosphor::regular::ARROW_COUNTER_CLOCKWISE` | | Keep distinct from Undo. See Undo. |
| `filter` | Filter | `egui_phosphor::regular::FUNNEL` | | |

### Files and data

| Design glyph id | Label | Phosphor constant | Shortcut | Note |
|---|---|---|---|---|
| `open` | Open | `egui_phosphor::regular::FOLDER_OPEN` | Ctrl O | |
| `save` | Save | `egui_phosphor::regular::FLOPPY_DISK` | Ctrl S | |
| `import` | Convert / import | `egui_phosphor::regular::DOWNLOAD_SIMPLE` | | |
| `export` | Export / include | `egui_phosphor::regular::EXPORT` | Ctrl E | |
| `layers` | Layers | `egui_phosphor::regular::STACK` | | |
| `unlink` | Missing source | `egui_phosphor::regular::LINK_BREAK` | | |
| `log` | Report / log | `egui_phosphor::regular::FILE_TEXT` | | |
| `copy` | Copy | `egui_phosphor::regular::COPY` | Ctrl C | |

### Edit and system

| Design glyph id | Label | Phosphor constant | Shortcut | Note |
|---|---|---|---|---|
| `undo` | Undo | `egui_phosphor::regular::ARROW_U_UP_LEFT` | Ctrl Z | Board glyph is a U-turn arrow, distinct from Restore. |
| `redo` | Redo | `egui_phosphor::regular::ARROW_U_UP_RIGHT` | Ctrl Y | Board glyph is a U-turn arrow. |
| `search` | Commands | `egui_phosphor::regular::MAGNIFYING_GLASS` | Ctrl K | |
| `gear` | Preferences | `egui_phosphor::regular::GEAR` | Ctrl , | |
| `activity` | Activity | `egui_phosphor::regular::ACTIVITY` | | |
| `gauge` | Performance | `egui_phosphor::regular::GAUGE` | | |
| `warn` | Warning | `egui_phosphor::regular::WARNING` | | Also the "Slow" status shape. |
| `help` | Help | `egui_phosphor::regular::QUESTION` | | |

### Chrome glyphs used on the boards without a library entry

| Board glyph | Use | Phosphor constant |
|---|---|---|
| close (x) | Close, clear, remove | `egui_phosphor::regular::X` |
| chevron down | Dropdown, expanded | `egui_phosphor::regular::CARET_DOWN` |
| chevron right | Submenu, collapsed | `egui_phosphor::regular::CARET_RIGHT` |
| points | Cloud row in the Scene panel | `egui_phosphor::regular::FILE_CLOUD` |
| tick in circle | Status OK | `egui_phosphor::regular::CHECK_CIRCLE` |
| octagon with cross | Status Memory low | `egui_phosphor::regular::WARNING_OCTAGON` |

App glyphs with no board counterpart stay as they are until a slice replaces them: `FILE`, `FOLDER`, `FLOPPY_DISK_BACK`, `ARROWS_CLOCKWISE` (rebuild), `LINK_SIMPLE` (relinked).

Rules:

- A menu item shows an icon only where the same icon appears on the tool rail or a bar.
- 12 px inline icons are not adopted (D-096). The app uses 16 and 20 only.
- Collapsing headers and combo boxes keep egui's built-in triangle markers; Phosphor carets are used only in custom controls.

## 6. Layout regions

Board: Workspace (01), Main (window anatomy).

Window, top to bottom: menu bar (A), options bar (B), main row, status line (G). Main row, left to right: tool rail (C), viewport (E), dock (D, on the right).

| Region | Rules |
|---|---|
| A. Menu bar | 36 high. File, Edit, Select, View, Classes, Filters, Analyse, Tools, Window, Help. Centred scene name with "· N clouds" in `INK_3`; unsaved dot in `ACCENT_TEXT`. Right side: "Search commands" button with the `Ctrl K` key cap. |
| B. Options bar | 40 high, below the menu bar. Left: active tool icon and name. Then the tool's hint and settings. Empty for Navigate except the orbit and speed settings. Fill is a light neutral, separated by 1 px rules. |
| C. Tool rail | 48 wide. One 32 × 32 button per group (radius 6, 2 px gap, 8 px padding); a corner triangle marks a group with two or more members and its flyout lists them (section 16). Tool groups first (Navigate, Select, Clip, Transform, Measure, Register), one divider, then one-shot command groups (Filters, Classify, Analyse, Export). Preferences button pinned at the bottom. Order matches the Tools menu. |
| D. Dock | Right column, 320 wide by default (280 to 480), tabbed panels in leaves that split, float, collapse and close (section 16). Default leaves top to bottom: Scene; Classes, Measures and Boxes; Inspector and History. The Scene panel has a "+" add-clouds button on its tab row, its clouds on top and Classes below with a "+" New class button. The icon strip (40 wide) replaces the column when collapsed. |
| E. Viewport | `VIEWPORT` background. View cube top right, 74 × 74, 14 px inset. Scale bar bottom left with a mono label ("5 m · perspective"). View bar floating bottom centre. Selection bar floating above the view bar. Inspect card pinned or following the pick. |
| F. Inspector panel | A dock tab. Header: cloud name (13, SemiBold) and a source line in `INK_3`. Sections: Info, Transform, Clip box, and Registration on a cloud with a registration record. While the selected Results row is a Flatness run, a "Plane fit · N points" section (label caps) sits first: five lines (wall or floor with tilt, lean or fall with direction, RMS p95 max, low and high, worst gap and windows), a Straightedge field (m, default 2.00), "Colour by deviation" and "Export report…". Transform and Clip box are always editable. With several clouds selected the Inspector shows only a summary: "{n} clouds selected", each name, then "Move or rotate them together with the Transform tool (T). Select one cloud to edit its values." While the Section tool is on or a section is applied, a "Section" header sits first ("Section 2 · vertical · 0.050 m · —" and a "Look along section" button). With none selected and clouds open it reads "Select a cloud to view its properties". Lives in the dock like every panel. |
| G. Status line | 28 high. Last message, then the Activity button ("1 job · 62%"), then the performance indicator. A compact readout holds two numbers (points, fps) and the health badge. |

Scene panel rows:

- Cloud row: icon, name (flex), point count in mono 11 (`INK_3`). Selected row uses `SELECTED` fill, radius 5, name in SemiBold. Plain click selects only that row; Shift or Ctrl click adds or removes it, and every selected row is filled. The row hover ends with "Shift or Ctrl click adds or removes · double-click fits · right-click for more".
- Hidden cloud row: dimmed text. Missing-source row: `WARNING` text with a "Relink…" link.
- Converting row: inline 4 px progress bar (`DIVIDER` track, `ACCENT` fill, radius 2) with "Converting · 62% · about 4 min left" and a cancel button.
- Class row: swatch, ASPRS code, name, visibility eye, export toggle ("Export"). Last used class is marked "last used". A collapsed "Deleted · N layers" group shows point counts.

View bar (viewport bottom centre):

- Buttons: 32 px icon buttons for Fit all, Perspective, Orthographic, EDL and Display (colour mode). The name and key show in a tooltip ("Fit all  Shift F", "Perspective  5").
- Container: dark neutral, 1 px border, radius 8, 3 px padding.
- View-only toggles only. Nothing else lives here.

Display popover (opens above the view bar):

- 260 wide, `SURFACE`, radius 8, popover shadow, 12 px padding.
- Contents: "Display · <cloud name>" (with no cloud selected it reads "Select a cloud first"), colour mode grid (RGB, Intensity, Class, Elevation, Normals, Uniform, Scalar), Point size slider, Adaptive size checkbox, EDL strength, EDL radius, link "Save as default for new scenes".
- The popover edits the selected cloud, because colour mode and point size are per cloud. "Save as default for new scenes" writes to Preferences > New scene defaults.
- Uniform mode shows a colour field. Uniform colour is set per cloud.
- Scalar mode (D-135) is greyed with the hover "No scalar fields: run an Analyse command" while the cloud has no field. Otherwise its block shows a `Field` chooser (newest first), `Low` and `High` number fields and a 48 high histogram of 64 bins over the field's default clamp widened by half its span each side, with two draggable handles in `ACCENT`. Values from loaded nodes only, rebuilt at most every 250 ms. Low and High that would meet or cross are refused and keep the last valid pair. Points beyond the clamp, without a value, or in a field whose file is missing draw `SCALAR_NONE` grey. The chooser also lists "Height above ground" while a ground model exists (diverging ramp, clamp −10 to 10 m, not exported).
- Scalar legend: at the viewport's bottom left while a field shows, in the view bar's container: the field name, the ramp as a 160 × 10 bar, "−0.100 … +0.100 m" in mono (three decimals, then the unit), "grey: no value or beyond the range", then in `WARNING` "Not current: Scan 3 moved since" when a cloud has moved since the run, and "LoD95 4.2 mm" when the run has a level of detection.
- Adaptive size on: size follows point spacing and zoom, the slider sets the minimum. Off: a fixed-size slider.

View cube:

- Faces TOP, BTM, FRONT, BACK, L, R. BACK shows when the camera looks from behind. Click a face to set the view. `1`, `3`, `7` still work.
- The cube is shaded: each face fills from `INK` to `INK_3` by how squarely it faces the eye, with `INK` outlines and `SURFACE` labels. The hovered face turns `ACCENT`.
- Labels sit on `VIEWPORT` and use light text, not `INK`.

## 7. Menus and context menus

Board: Menus (03).

Rules:

- Every command lives in exactly one menu.
- Shortcuts are right-aligned in `INK_3`. A trailing `▸` opens a submenu. A trailing `…` opens a dialog.
- Greyed items say why on hover.
- Menu radius 8, item radius 4, item padding 6 × 10, text 12.
- Destructive items (Remove class, Remove from scene) use `ERROR` text.
- Reset items use `MUTED` text when there is nothing to reset.
- Undo item names its action: "Undo Delete “Lasso #3”".

| Menu | Items (shortcut) |
|---|---|
| File | New scene (Ctrl N) · Open cloud… (Ctrl O) · Open .octree folder… · Open scene… (Ctrl Shift O) · Open recent ▸ · Save scene (Ctrl S) · Save scene as… (Ctrl Shift S) · Export LAS/LAZ… (Ctrl E) · Export section… · Export orthophoto… · Export processing report… · Export contours… (disabled, "Run Ground first", without a ground model) · Close scene (Ctrl W) · Quit (Ctrl Q) |
| Edit | Undo (Ctrl Z) · Redo (Ctrl Y) · Delete selection (Del) · Assign to Building (Enter) · Assign to ▸ · New class from selection… (Ctrl Shift N) · Thin overlaps… (icon `INTERSECT`; dialog; disabled with the hover "Select a cloud first", "Choose another cloud to compare" or "Overlap thinning is running") · Reset transform · Reset clip box · Preferences… (Ctrl ,) |
| Select | Select all (Ctrl A) · Invert (Ctrl I) · Clear (Esc) · Points of class ▸ · Points of deleted layer ▸ · By filter ▸. Note: "builds a pending selection". |
| View | Fit selected (F) · Fit all (Shift F) · Front (1) · Side (3) · Top (7) · Perspective / orthographic (5) · Color by ▸ · Eye-dome lighting (E). Panels open and close from the Window menu; none has a default key. |
| Classes | New class… · Rename… · Recolour… · Remove class · Show all · Hide all · Show only selected (Alt click) · Restore all deleted |
| Filters | Statistical outlier (SOR)… · Radius outlier (ROR)… · Small clusters… · Ground (cloth simulation)… · Height above ground… · Vegetation… · Run adds to selection (Shift Run) · Run subtracts (Alt Run) · About these filters. Note: "result = pending selection". |
| Analyse | Cloud-to-cloud distance… (icon `CLOUD_DISTANCE`; disabled with the hover "Open two clouds first"). M3C2 distance… (icon `M3C2`, same enabling rule). Flatness and verticality (icon `LEVEL`; no dialog; runs on the pending selection; disabled with the hover "Select points first", "Wait for the selection to finish" or "A plane fit is running"). Detect planes… (icon `POLYGON`; dialog; disabled with the hover "Select a cloud first", "Select points on <cloud> first", "Wait for the selection to finish", "Set a clip box first" or "A plane detection is running"). Segment planes… (icon `BUILDINGS`; dialog; disabled with the hover "Detect planes first"). Find clutter… (icon `BROOM`; dialog; disabled with the hover "Run Detect planes first", "Select a cloud first", "A clutter search is running", "Wait for running edits" or "Planes are not current: run Detect planes again"). Later operations join it. |
| Tools | Every tool member in rail group order, a separator between groups: Navigate (Esc) · Lasso (L), Plane (P) · Clip box (C), Section (S) · Transform (T), Move, Rotate · Measure (M), Inspect (I) · Align by pairs (R), Fine align (ICP), Georeference. |
| Window | One check row per closable panel with its icon (Scene, Classes, Measures, Boxes, Inspector, History, Charts, Results) · Collapse panels to icons · Reset layout. |
| Help | Command palette (Ctrl K) · Keyboard shortcuts (Ctrl /) · Filters guide · Diagnostics ▸ · Check for updates… · About Cirrus |

Context menus (right-click without drag):

| Target | Items |
|---|---|
| Cloud row (Scene panel) | Fit (F) · Show only this · Hide · Rebuild cache · Reveal cache folder · Remove from scene (Del, `ERROR`) |
| Class row (Classes) | Assign selection here (Enter) · Select these points · Show only this (Alt click) · Rename… · Recolour… · Remove class (`ERROR`) |
| Deleted layer row | Show · Select these points · Restore to source class · Rename… · Restore all deleted |
| Viewport | Set pivot here · Inspect point (I) · Measure from here (M) · Fit to this area · Clear selection (Esc) |

Command palette:

- Opens with `Ctrl K` from anywhere. Search field with a magnifier icon.
- Results highlight the matched prefix in bold. Each result shows its shortcut or menu on the right.
- Footer line lists recent commands.
- Typing a class name or ASPRS code lists "Assign to <code> <name>", the Edit menu's wording.

## 8. Select-first flow

Board: Selection (02).

- Lasso, Plane and filters build a pending selection. Nothing commits on mouse-up.
- Pending points draw in `PENDING`. The lasso outline clears on release; the `PENDING` points carry the selection, because a screen-space outline is wrong once the view orbits.
- The pending selection survives orbit and tool switches.
- Options bar (Lasso): mode radio group Replace, Add (Shift), Subtract (Alt). Mode is visible, not only held keys. Depth: "All points inside" or "Front surface only". Invert button (`Ctrl I`). Hint: "Draw with left drag · orbit with right drag · release to add the shape".
- Selection bar (floating in the viewport): count, progress, then actions Delete, Assign to <last class>, a class chooser, New class…, Clear. The keys (`Del`, `Enter`, `Esc`) show in the tooltips, not on the buttons.
- Count is a lower bound while refining: "≥ 1,284,330 selected" with "refining · 74% · 2 shapes". It keeps its lower bound until the pass ends.
- Assign menu is searchable. Typing an ASPRS name suggests its code. The last used class is marked "last used". Enter assigns to it.
- Inspector shows "Pending selection · Not applied yet · survives orbit and tool switches". It lists shapes (remove one without redrawing) and a breakdown by class and by cloud, each as a lower bound.
- Deleted layers restore from a right-click. Points leave the file only on export.
- Delete moves points to a named "Deleted" layer ("Lasso #4"), with a toast offering Undo.
- Status line explains each step: "Lasso 2 added. Shift adds, Alt subtracts, Ctrl+I inverts."

## 9. Tool states and viewport overlays

Board: Tools (09).

Overlay colour assignments:

| Overlay | Token |
|---|---|
| Clip box edges and face handles | `SKY` (handles on the board are `ACCENT` fill with a 2 px `SURFACE` border) |
| Pivot marker | `SKY` |
| Lasso outline | `PENDING` |
| Fitted section lines | `GUIDE` (shown only in the Section tool on the applied section; a click removes the line) |
| Section slab outline and picks | `PENDING` (the slab handle is an arrow along its normal; with Slab + context dimmed the rest of the cloud draws at 25 % brightness) |
| Plane picks and slab | `PENDING` (picks are numbered discs, slab fill and outline) |
| Plane live preview lines | `GUIDE` (dashed) |
| Detected plane outlines | `GUIDE` (solid; only while the Planes run or one of its plane rows is selected in Results, D-140) |
| Snap and alignment guides | `GUIDE` |
| Ground contours | `GUIDE` at `GUIDE_WIDTH`, index lines twice as wide; drawn while Export contours is open or its "Show in viewport" is ticked, after measurements; skipped above 200,000 vertices |
| Pending selection points | `PENDING` |
| Measure lines and picks | `MEASURE` |
| Highlighted measure (selected in the Measures list) | `SKY` |
| Registration pair markers | Pair data colours by (n − 1) mod 3; selected pair `SKY` |
| Awaited pair slot | Dashed ring in the pair colour with "Click the match for pair n" |
| Transform X axis | `AXIS_X`, letter X |
| Transform Y axis | `AXIS_Y`, letter Y |
| Transform Z axis | `AXIS_Z`, letter Z |
| Overlay text on the viewport | Light text on `VIEWPORT`, never `INK` |

Per tool (options bar contents, on-canvas behaviour):

| Tool | Options bar | On canvas |
|---|---|---|
| Navigate | Orbit around (Point under cursor, Scene centre, Pivot), speed slider. Hint: "Click selects · drag orbits · Shift or middle drag pans · wheel zooms". | A click on a cloud selects only it; Shift or Ctrl click adds or removes it; a click on empty space clears; Shift or Ctrl click on empty space does nothing. Each selected visible cloud gets a dashed 1 px `SKY` box (its bounding box under its transform), drawn in Navigate and Transform. The same click rules hold in Transform when the click is not on a handle. |
| Lasso | Mode, depth, invert (section 8). | Outline in `PENDING`. |
| Plane | "N of 3 points", thickness ± (field, "0.05 m"). | Numbered picks, live dashed preview line, then the slab. Hint: "Click a third point off this line". Picks in a straight line are refused with the reason in the status line. |
| Transform | Move / Rotate segmented control, Space (World, Cloud). | Axis gizmo with letters. Delta label ("Δx +0.250 m"). Drags preview inside the "Move and rotate" dialog session; Apply records one undo step and one `Transform` history step (D-128). Typed values in the Inspector are the same transform. As built (round 06 plan 01, see D-063, D-118, D-119): Move shows three arrows (90 px) and Rotate three rings (radius 70 px), in `AXIS_X`, `AXIS_Y`, `AXIS_Z` with the letters X, Y, Z; 2 px wide, 4 px when hovered or dragged (width, not colour, changes); hit radius 6 px; an arrow pointing nearly at the eye (projected length under 20 % of 90 px) is neither drawn nor hit. Delta label: Move `Δx +0.250`, `Δy −1.300` (three decimals); Rotate `Rz +12.5°` (one decimal); zero prints `+0.000` / `+0.0°`. Ctrl held snaps the drag amount to 0.1 or 5°; Esc cancels. Hints: "Drag an arrow to move · Ctrl snaps to 0.1 · Esc cancels", "Drag a ring to rotate · Ctrl snaps to 5° · Esc cancels", with no visible selected cloud "Select a cloud first to transform it". With several clouds selected a drag moves or rotates every visible selected cloud as a group about the mean of their pivots (one undo step, one history step per cloud); hidden selected clouds stay out. The `SKY` pivot cross marks that group centre. |
| Clip box | Keep inside / Keep outside, Fit to selection, Reset. | Face handles. Drag a face to move it. Label "+X face · 0.84 m". Clipped points dim instead of vanishing while the tool is open. Min and Max fields in the Inspector. |
| Section | Horizontal / Vertical, Thickness ("0.05 m"), Flip, Show (Slab only, Slab + context dimmed), Series (Step, Count), New section. Hints: "Click a point to cut a plan", "Click the start of the section line", "Click the end of the section line". | Slab outline in `PENDING`, an arrow handle along its normal (drag to move), a height or offset label. Only one section is applied; with one applied and New section not pressed a canvas click re-places it. The slab clips the view only: selections, filters and measures ignore it (D-131); dimmed context is never picked. Results rows "Section 1 · horizontal 3.200 m", metric "—" until extracted. |
| Measure | Snap to (Nearest point, Plane, Plane intersection) and, unless Nearest point, Radius (m, default 0.250, 0.010 to 1.000), "Esc cancels". A snapped pick flashes a `GUIDE` square per fitted plane and a cross at the result for one second; its label reads "Snap: corner of 3 planes · nearest point". Settings are not saved with the scene. | Picks and lines in `MEASURE`. Live length follows the cursor (dashed). Modes Distance, Polyline, Area, Height. Polyline and Area: a click adds a vertex; a double-click or Enter finishes; Backspace removes the last vertex; Esc drops the unfinished measure. Area needs three vertices and is drawn closed. Height: two clicks, drawn as a vertical and a horizontal elbow. Labels "#3 · 8.412" (Height "#6 · Δz 3.204"), in source units, at the midpoint of the last drawn segment; the "Δx · Δy · Δz" line shows only under the highlighted Distance measure. Click a row in Measures to select and frame that measure. Delete removes it. |
| Inspect | | Inspect card: X Y Z, RGB, Intensity, Class, Cloud, then Normal and any other attribute the hit has, a footer "Node r0 record 7" and a note that picks use the loaded detail. Pin button. |
| Align by pairs | Tool icon (`CROSSHAIR`), name, hint (section 15). | Pair markers, Show control, the Point pairs column on the right. |
| Fine align (ICP) | Tool icon (`INTERSECT`), name, step bar, hint (section 15). | Pair markers (anchors), Show control, lasso in Region, residual legend in Review. |
| Georeference | Tool icon (`MAP_PIN_AREA`), name, hint "Click the point for CP04 · Esc leaves" (section 15). | Control-point markers drawn and numbered as pair markers, on whichever cloud was picked. |

Measures list (Measures dock tab): rows "#1 3.210", "#4 23.418 · 5 legs", "#5 41.206 · perimeter 27.100", "#6 Δz 3.204 · horizontal 1.250", mono. Footer links "Copy as CSV" and "Delete all".

Display options states: Uniform colour shows a swatch row and a hex field. Adaptive size off shows a fixed size slider. Both popovers end with "Save as default for new scenes".

## 10. Dialogs

Board: Dialogs (05).

Rules:

- Dialogs only for decisions that need several inputs at once.
- Keyboard-complete: Enter runs the primary button, Esc cancels.
- The primary button is rightmost and names the action: "Convert 3 files", not "OK".
- Order of footer buttons: secondary actions, Cancel, primary. Destructive dialogs: "Don’t save", Cancel, Save.
- Dialog radius 10, title 14 SemiBold with an icon, body 12 or 13, deeper shadow, dimmed backdrop.
- Dialogs are sized to content. Max widths on the board: Preferences 760, Unsaved changes 360, New class 360. Other dialogs are sized to content, 420 at most. The command palette is 520 wide, to fit a label and its key cap on one row.

| Dialog | Content |
|---|---|
| Open clouds ("Open N clouds") | File list with each file's name (size and status need disk reads the UI thread avoids). Explanation of the cache: time and disk estimate, clouds appear as they are ready. Cache folder field (default "Next to each source") with Change…. Advanced section: Memory limit, Threads. Buttons: Cancel, "Open N clouds". |
| Filter (e.g. Statistical outlier removal) | A non-modal window that stays open after a run, so parameters can be tuned and re-run against the visible result; Esc closes it. One-line description. Removes / Misses cards, equally tall. Parameters: Neighbours, Std-dev multiplier, Applies to (Visible clouds, Current selection). Note on spacing-tuned defaults, Reset link. Reference and Filters guide link. Footer: "Result becomes a pending selection", Cancel, "Find outliers" (tooltip "Shift adds, Alt subtracts"). |
| Detect planes | A non-modal window, icon `POLYGON` in the title; Esc closes it. Rows: Cloud (name), Min area (m², 1.00), Max distance (m, 0.010), Normal tolerance (°, 10), Applies to (Selection, Clip box, Visible part; default Selection when a complete selection exists, else Visible part). Footer: Cancel and "Detect planes". |
| Segment planes | A non-modal window, icon `BUILDINGS` in the title "Segment planes · N planes"; Esc closes it. One row per label (Wall, Floor, Ceiling, Roof): "k planes · points points" and Select (disabled with "No <label> planes"); then a scroll list of planes by area, "Plane i · area m²" (click frames it) with a label combo box. Footer: secondary "Export report…" and primary "Close". Labels are not saved (D-156). |
| Find clutter | A non-modal window, icon `BROOM` in the title "Find clutter"; Esc closes it. Rows: Cloud (name), Tolerance (m, 0.030), Plane margin (m, 0.100), Cluster distance (m, 0.050), Min points (100). "Structure planes" (label caps): one checkbox per plane of the Planes run, largest first, "Plane i · Label · area m²", all ticked. "Objects" (label caps, after a search): a scroll list, one row per object, largest first, with a "Clutter" checkbox (ticked) and a frameless button "Object N · P points · H m" (click frames the object); then Assign, disabled with the reason on hover ("Find clutter first", "Already assigned", "Tick at least one object", or "find clutter again" when the cloud moved or was edited since the search). While a search runs a progress bar shows and Cancel stops it. Footer: Cancel (closes the window when idle) and "Find". Objects are outlined in the viewport by their boxes in `GUIDE`, solid when ticked and dashed when not, only while the dialog is open. Find writes the field Object (every object, ticked or not); Assign writes only the class Clutter. The found objects are not saved. |
| Thin overlaps | A non-modal window, icon `INTERSECT` in the title; Esc closes it. Rows: Thin (the selected cloud), Against (a check per other cloud, default every visible one), Voxel size (mm, default the finest spacing involved). Footer: Cancel and "Select overlaps", disabled with the reason on hover. |
| Ground filter (cloth simulation) | The filter window with Terrain (Flat, Gentle slope, Steep slope), Cloth cell (m) and Max distance (m) rows and no Removes / Misses cards. Footer: "Result becomes a pending selection", Cancel, primary "Find ground", and "Export report…" once a ground model exists. The run keeps the cloth as the scene's ground model, saved as `<scene>.cirrus-edits/ground.raster`. |
| Cloud-to-cloud distance | A non-modal window, icon `CLOUD_DISTANCE` in the title; Esc closes it. Rows: Compared and Reference (cloud combos) with a Swap button, Cutoff (m, 0.100), Tolerance (mm, 5.0), Applies to (Visible part, Selection, Whole cloud; default Whole cloud). Cost line "Writes 1.6 GB" for Selection and Whole cloud, "Preview of loaded nodes, not saved" for Visible part. Footer: "Result becomes a scalar field", Cancel, primary "Compute distances". Disabled hovers: "Choose two different clouds", "Select points on {compared} first", "Wait for the selection to finish", "A distance job is running". Method row (Nearest point, M3C2) below Swap. M3C2 retitles the window "M3C2 distance", relabels Cutoff as Max depth (same value) and swaps Tolerance for Normal scale (m, 0.200), Cylinder diameter (m, 0.100), Core spacing (m, 0.050) and Registration error (mm, 0.0, typed by hand). Disabled hover adds "Sizes must be positive". |
| Export section | Width 420. Sections (name, or "3 sections"), DXF (Points, one per 0.010 m; Fitted lines), Folder with Choose…. Footer: Cancel and "Export 3 sections", disabled with a reason for no folder, nothing checked, a clash ("Section 1.dxf already exists there. Choose another folder.") or a running job. PNG row (Orthophoto, one per 2.0 mm/px) also writes `<name>.png` and `<name>.pgw` per section. Writes `<name>.dxf` and a `<name>-report` folder per section. |
| Export contours | Width 420. Interval (m, 0.50), Index every (th, 5), Range with two fields and an Auto link, checkbox "Show in viewport". Footer note "12 contours · 4,210 vertices" ("Too many vertices to draw; raise the interval" above 200,000), Cancel and primary "Export…" (disabled "Interval must be positive"). Writes a DXF of 3D POLYLINEs in world coordinates, index lines on their own layer; the message reads "Contours saved: 12 contours.". Settings live on the ground model. |
| Export orthophoto | Width 420. View (Top plan, Section with a section picker), Section depth (Slab only, Beyond the plane; sections only), Area (Visible extent, Current view) with the size in metres, Resolution (mm/px) with a line "2,000 x 2,000 px · 1 file · about 12 MB", Gaps (Fill holes up to N px), Output (Split into tiles of 8192 px; forced and disabled above 200 Mpx), File with Choose…. Note: the level of detail read. Footer: Cancel and "Export orthophoto", disabled with a reason for no cloud, no file, an empty area, a clash or a running export. Writes `<file>.png`, `<file>.pgw` and a report folder. While the dialog is open the viewport shows the view; while the export runs it shows the tile being rendered. |
| Export LAS / LAZ | Clouds (N visible · change), Files (One per cloud, Merged), Format (LAS 1.4 PDRF 7 (RGB), PDRF 6) with LAZ checkbox, then Include scalar fields (default on; disabled with the hover "No current whole-cloud scalar fields" when the checked clouds have none). Classes to include (checkbox, swatch, code, name). Note: deleted layers are left out. Processing report checkbox. Folder with Choose…. Footer: size and file estimate, Cancel, "Export 4 files". |
| Preferences | Page list left: General, Performance, Conversion, Navigation, New scene defaults, Keyboard, Diagnostics, Updates. Performance page: detected hardware line, Detail level radio group (Auto, High 2 M, Medium 1 M, Low 250 k no EDL), Point budget, GPU memory limit, CPU cache sliders, "Keep orbit smooth" checkbox. "Changes apply immediately." Buttons: Restore defaults, Done. |
| Unsaved changes | Title "Save changes to <scene>?". Body counts the unsaved edits and says point data is never changed. Buttons: Don’t save, Cancel, Save. |
| New class | Name, Code (ASPRS standard hint), Colour swatches. Buttons: Cancel, then "Create and assign" with a pending selection, or "Create class" when the dialog opens from the class list with none. The title is always "New class". |

## 11. Empty, progress and error states

Board: States (06).

Rules: each state says what is happening, what it costs, and what to do next. Long work never blocks the window.

| State | Rules |
|---|---|
| Welcome (empty scene) | Centred card: wordmark lockup, "Drop scans here", formats line ("LAS, LAZ, E57, PLY or a converted .octree folder"), buttons Open cloud… and Open scene…, then "Recent scenes" links (name · clouds · date). |
| First conversion | Coarse preview draws early. Card: "<name> · building cache", Cancel (an icon button with a "Cancel opening" tooltip), progress bar, stage line ("✓ Read 2.8 GB", "● Sorting · 38%", "○ Index", "≈ 3 min"), note "Preview shows a coarse sample. Detail fills in when the cache is ready." |
| Missing source | Warning banner: "<cloud name> was moved or renamed" (the saved .octree path on hover), "Relink its .octree folder to keep its edits and measurements." (a saved scene points at caches, not source files), buttons Relink…, Remove from scene. `WARNING` text and icon on `WARNING_FILL`. |
| Stale cache | Warning banner: "<name> source changed", the file is newer than its cache, "Showing the old cache.", buttons Rebuild cache, Keep old. |
| Toast (info) | "Deleted 1,284,330 points into “Lasso #4”." with an Undo link. |
| Toast (error) | `ERROR` text and icon on `ERROR_FILL`, a reason ("Can’t write the cache to D:\scans (read-only)."), and a fix action ("Choose folder…"). |
| Status-line reasons | A refused action always says why: "Plane needs 3 points that are not on one line.", "Lasso needs at least 3 corners. Drag further.", "Select a cloud first to transform it." |
| Activity popover | Opens from the status line. Rows: job name, percent, bar. Counting passes use an indeterminate bar (`SKY` segment) and "no estimate yet". Finished rows: tick, name, "instant" or a Show link. "Clear finished" link. |
| Performance popover | Opens from the status line. Header "Performance" and "Auto · High". Bars: Points drawn (1.84 M of 2 M), GPU memory (1.1 of 3.6 GB). Rows: Frame time p95, "Moving: detail lowered to keep 30 fps". Tier select and "Open Preferences". |
| Measure label and Inspect card | Measure label: "#3 · 8.412 m"; under the highlighted measure also "Δx 4.10 · Δy 0.22 · Δz 7.34"; "± 4 mm at this zoom · zoom in to refine". Inspect card: see section 9. |

## 12. Status indicators

Board: Icons (Performance indicator, Status never colour alone), Tools (Compact status line).

The performance indicator sits after the point count in the status line. Shape, colour and word change together. Click opens the Performance popover in the status line, which shows the live numbers and has an "Open Preferences" link to Preferences > Performance.

| State | Shape | Token | When |
|---|---|---|---|
| OK | Circle with tick | `OK` | Frame time under budget, cache has room. |
| Slow | Triangle | `WARNING` | Frame time over budget for 2 s. Point budget drops first. |
| Memory low | Octagon with cross | `ERROR` | Cache cannot hold the visible set. Detail stays coarse until memory frees. |

Compact status line: "Ready", after a section is applied "Section 1 applied" (`PENDING`), "1.8 M pts", "58 fps", then the health badge. Tier, budget and memory live in the Performance popover. Do not show "1.84 M / 2 M pts · GPU 1.1 GB · High · 58 fps" in the line.

Other rules:

- Transform axes add the letters X, Y, Z to red, green, blue.
- Registration pairs add numbers to their colours.
- Tooltip on the badge: "Performance: good" for OK.

## 13. Keyboard map

Board: Icons (Keyboard map).

| Command | Key |
|---|---|
| Command palette | Ctrl K |
| Open cloud | Ctrl O |
| Save scene | Ctrl S |
| Save as | Ctrl Shift S |
| Export LAS/LAZ | Ctrl E |
| Undo | Ctrl Z |
| Redo | Ctrl Y |
| Preferences | Ctrl , |
| Navigate / cancel | Esc |
| Lasso | L |
| Plane | P |
| Transform | T |
| Clip box | C |
| Section | S |
| Measure | M |
| Inspect | I |
| Align by pairs | R |
| Next Select tool | Shift L |
| Next Clip tool | Shift C |
| Next Transform tool | Shift T |
| Next Measure tool | Shift M |
| Next Register tool | Shift R |
| Fit selected | F |
| Fit all | Shift F |
| Front / side / top | 1 3 7 |
| Perspective / ortho | 5 |
| Eye-dome lighting | E |
| Invert selection | Ctrl I |
| Delete selection | Del |
| Assign last class | Enter |
| Finish polyline or area (Measure, vertices pending) | Enter |

Rules:

- Single-letter keys are ignored while a text field has focus.
- `Ctrl /` opens the shortcut sheet. The sheet lists every menu command that has a key, generated from the command registry, so it also shows the menu-only Quit Ctrl Q and Select all Ctrl A.
- Menu-only shortcuts (not in the sheet map above): New scene Ctrl N, Open scene Ctrl Shift O, Close scene Ctrl W, Quit Ctrl Q, Select all Ctrl A, New class from selection Ctrl Shift N, Show only selected Alt click.
- Modifier keys while selecting: Shift adds, Alt subtracts.
- `Tab` toggles the Show control in Align by pairs (Split, Overlay) and cycles it in Fine align (Both, Target, Moving); it is a tool key, not a command, so the sheet does not list it.
- Esc cancels the current tool operation, clears the pending selection and returns to Navigate. The boards do not define the order when several apply; open item for the owner.
- Every shortcut in this table is bound in the app, or listed as an open divergence. Plan 02 adds a conformance test for this.

## 14. Brand

Board: Curl (08 Brand: ring mark and wordmark).

### Mark construction

- The mark is a complete ring of white points on a rounded `CIRRUS_BLUE` tile (tile 100 units, radius 22).
- Ring is centred on the tile. Points spread evenly by the golden-angle rule (2.39996 rad per point), largest mid-stroke, smaller at both edges (feather).
- Cloud sector: centred at 45° above the horizontal to the right (top right), ±60° wide. Inside it, points drift outward and shrink. The effect fades smoothly to zero at the sector edges (cosine weight).
- Loose points: a few extra points float beyond the ring in the sector (the "vapour").
- Optical sizes: each size has its own parameters. The master is never scaled down.
- Below 64 px the ring switches from scattered points to neat rows, with fewer and larger points and a gentler drift, so it stays a ring.

### Optical-size parameters

Units are a 100-unit tile. `R` is the ring outer radius, `inner` the inner radius as a fraction of `R`. "Rows" layouts place points in concentric rows (`gap` is the point spacing along a row). Drift, point size and `shrink` are at the board defaults (drift 1, density 1, sector -45°).

| Size | Layout | R | inner | Points | Point size (dot) | Drift | Shrink | Extra loose points |
|---|---|---|---|---|---|---|---|---|
| 512 and up (master) | scatter | 33 | 0.62 | 520 | 1.9 | 11 | 0.5 | 34 |
| 128 | scatter | 32 | 0.60 | 330 | 2.4 | 10 | 0.45 | 22 |
| 64 | scatter | 31 | 0.58 | 170 | 3.3 | 10 | 0.4 | 12 |
| 48 | 3 rows (gap 8.4) | 30 | 0.60 | rows | 3.1 | 11 | 0.35 | 7 |
| 32 | 2 rows (gap 10.5) | 29 | 0.66 | rows | 4.2 | 9 | 0.3 | 4 |
| 24 | 1 row (gap 11) | 28 | 0.70 | rows | 5.4 | 8 | 0.25 | 3 |
| 16 | 1 row (gap 14.5) | 27 | 0.70 | rows | 6.6 | 7 | 0.15 | 2 |

Generator (copied from the board's `ring(p, drift, sectorRad, density)`; the artifact is not needed to rebuild the mark):

- Defaults: `drift` 1, `density` 1, `sectorDeg` −45, so `sectorRad = sectorDeg · π / 180` (screen y points down, so −45° is top right). `HALF = π / 3`. Tile is 100 × 100, centre (50, 50).
- Rounding: every output `x`, `y` and `r` is `round(v · 100) / 100` (2 decimals).
- Hash: `rnd(i) = frac(sin(i · 12.9898 + 4.1) · 43758.5453)`, where `frac(v) = v − floor(v)`.
- Sector weight: `d = a − sectorRad`, wrapped with `d = atan2(sin d, cos d)`; `w(a) = 0.5 + 0.5 · cos(π · d / HALF)` if `|d| < HALF`, else 0.
- `R = p.R`, `inner = p.inner · R`.
- `place(r, a, u, i)`: `w = w(a)`, `rr = rnd(i)`; `r2 = r + drift · p.drift · w · (rr · 1.1 − 0.15)`; `feather = 1` if the layout is rows, else `1 − |2u − 1|`; `rad = p.dot · (rows ? 1 : 0.55 + 0.6 · feather) · (1 − p.shrink · w · rr)`; emit a point at `(50 + r2 · cos a, 50 + r2 · sin a)` with radius `rad`.
- Rows layout (`p.rows` set): for `k = 0 .. rows − 1`: `r = (inner + R) / 2` if `rows = 1`, else `inner + (k / (rows − 1)) · (R − inner)`. `n = max(6, round((2π r / p.gap) · density))`. For `j = 0 .. n − 1`: `place(r, (j + k · 0.5) / n · 2π, 0.5, k · 97 + j)`. The 1-row cuts (24 and 16 px) therefore sit at the mid radius `(inner · R + R) / 2`.
- Scatter layout (`p.rows` unset): `N = round(p.n · density)`. For `i = 0 .. N − 1`: `r = R · sqrt((i + 0.5) / N)`; skip the point if `r < inner`; else `place(r, i · 2.39996, (r − inner) / (R − inner), i)`. The Points column is the target `N`, not the drawn count: the skipped inner points are not drawn.
- Loose points (the vapour), for `j = 0 .. p.extra − 1`: `a = sectorRad + (rnd(j + 500) − 0.5) · HALF · 1.2`; `r = R + 1 + rnd(j + 700) · drift · p.drift · 0.9`; emit a point at `(50 + r · cos a, 50 + r · sin a)` with radius `p.dot · (0.35 + 0.3 · rnd(j + 900))`.
- Output order: ring points first, loose points last. Fill is `#FFFFFF` on the `CIRRUS_BLUE` tile (rect 100 × 100, `rx` 22).

Notes:

- Generate SVG and PNG assets from these numbers with the dev-time script (plan 01 task 5). Do not redraw by hand.
- A scaled-down master blurs into a grey disc and the sector turns to noise. Use the tuned cut for each size.

### Wordmark

- The name is "cirrus", lower case, set in Roboto Slab Bold (700).
- Tracking −0.01 em.
- Colour: `INK` on light backgrounds, `SURFACE` on dark. One-colour only.
- The wordmark is identity only: window title bar, welcome card, About window, board titles. In the app it is set at 18 px.
- Never build the name from the mark. The mark never stands in for a letter.
- Dialog titles are Inter SemiBold 14, not Roboto Slab (D-097).

### Lockups

- Horizontal: mark left, wordmark right, vertically centred.
- Stacked: mark above wordmark, centred.
- Wordmark alone.
- On dark: the mark keeps its `CIRRUS_BLUE` tile or uses `ACCENT` for the tile; wordmark in `SURFACE`.
- Clear space: the board defines none. Interim rule: keep at least one point-ring stroke width (the tile radius ÷ 4) clear on every side. Confirm with the owner before shipping a marketing asset.

### Brand colours

| Colour | Hex | Role |
|---|---|---|
| Cirrus blue (`CIRRUS_BLUE`) | #163C8C | Icon tile. App icon only. |
| Point blue (`ACCENT`) | #2F6FED | App accent. Focus ring, progress fill, on-canvas handles. Icon tile on dark. |
| Deep point (`ACCENT_TEXT`) | #1D4FB8 | Accent text and links on light backgrounds. |
| Sky (`SKY`) | #8FB3FF | Accent on the dark viewport. |
| Ink (`INK`) | #1F2328 | Text, one-colour wordmark. |
| Selection (`PENDING`) | #FB923C | Pending points only. Never brand. |

### Mark in the app

- Window and taskbar icon is the 32 px cut drawn at 256 px (the OS shows window icons at 16 to 32 px); the .ico carries each size's own cut. Title bar and menu bar use the 16 px cut.
- Assets live in `docs/design/brand/`: SVG at 512, 128, 64, 48, 32, 24, 16, plus PNG and ICO.

## 15. Registration

Board: Registration (07).

Registration brings a moving cloud onto a target cloud in two tools: Align by pairs (pick point pairs, apply) and Fine align (ICP) (refine the current alignment on the shared part, review, apply). Every committed transform change is a step in the cloud's History. These are the rules as built in round 05. Where the app differs from board 07 the divergence log has a row (D-105 onwards); this section describes the app.

### Tools

- Rail: Align by pairs and Fine align (ICP) are the Register group's members (section 16). Align by pairs: key `R`, glyph `CROSSHAIR`. Fine align: no key of its own, `Shift R` cycles Register members; glyph `MAGNET` (section 5). The Tools menu lists "Align by pairs (R)" and "Fine align (ICP)" with no key.
- With fewer than two clouds both buttons are disabled: `MUTED` icon and the tooltips "Align by pairs needs two clouds" and "Fine align needs two clouds".
- Align by pairs: the right panel stays the Inspector, so the moving cloud's History updates live. Options bar: tool icon, name, hint. Hints: "Click a target point, then the same feature on the moving cloud", while a match is awaited "Click the match for pair 3 · Esc cancels", while a row is selected "Click the new point for pair {n} on either cloud". Moves the cloud by the pair solve; its history step is `Pairs`, RMS the pair RMSE.
- Fine align (ICP): the Register panel replaces the Inspector. Options bar: tool icon, name, step bar, hint. Refines from the cloud's current transform; its history step is `ICP`, RMS the refined point-to-plane RMSE.
- Georeference (Shift R after Fine align; no key of its own): the Control points panel opens floating over the viewport and the Inspector stays. Brings every cloud into national coordinates from surveyed control points. Rows: use check, number, name, surveyed X (E), Y (N), Z, Picked, Residual, remove; below them + Point, Import CSV…, Keep vertical with the implied tilt, Estimate scale with the implied scale, the RMS, an EPSG field, and Cancel with the primary "Apply to N clouds". Apply is disabled until the solve works, and while a saved cloud is unresolved (tooltip "Open or relink {name} first"). Its history step is `Georeference`, one undo step for all clouds, RMS the control-point RMSE; the record stays after Ctrl Z. EPSG writes the scene's CRS as typed, outside Apply and undo. The Results row reads "Georeference · 4 points · EPSG:25829" with the RMS as metric, and the CRS reaches section DXF comments and the section, orthophoto, registration and georeference reports (D-134).
- Each tool keeps its own session in memory. Switching tools keeps the other's picks or refinement and draws only the active tool's markers, tints and preview. Both draw only the two clouds, with the Show control, tints and `Tab`.
- Esc cancels the pick in progress, otherwise leaves the tool. The session is kept, so `R` or `Shift R` returns to it, and the pending selection stays as the region.
- A session works on a pair: the moving cloud (aligned) and the target (the cloud it is aligned to). The reference cloud is the scene's fixed cloud and never moves. Apply in either tool stores a registration record (one per moving cloud, the latest wins).

### Pairs column

- Align by pairs only. A column (`PAIRS_WIDTH` 360, resizable to `PANEL_MAX`) that stands in for the whole dock while picking, so both halves of the split keep the full height and nothing covers either cloud. The dock, with Inspector and History, returns on leaving the tool.
- Header: label-caps "Point pairs" with the note "3 needed, 4+ better" right-aligned in `INK_3`. Below, the Reference and Align combos; the target is always the reference.
- Table, mono, columns: enable checkbox, `#`, "Reference", "Moving" (x, y and z stacked), then "Residual" with the two icon buttons under it. Coordinates are world (scene) coordinates at the clouds' current transforms, three decimals. An unfinished pair reads "pick…" in the missing cell.
- Residual: `{mm} mm`; in `ERROR` with the hover "Check this pair" when the solve doubts the pair; "off" for a disabled pair; empty for an unfinished one. A disabled pair leaves the solve, the record and later anchors, and its markers draw in `MUTED`.
- Re-pick (`CROSSHAIR_SIMPLE`, hover "Re-pick: click the new point on either cloud") selects the row, and the next pick on either cloud replaces that pair's point on that cloud. Clicking the number also selects. Remove (`TRASH`, hover "Remove pair (Del)") removes the pair; `Del` or Backspace removes the selected pair.
- Below the table, the checkboxes "Keep vertical axis (no tilt)" and "Estimate scale", each followed in `INK_3` by what the pairs imply: "tilt 0.04°", "1.0132 (+13,200 ppm)". With three or more pairs "Pair RMSE {mm} mm · pick precision ±{mm} mm", or the reason the pairs do not solve in `WARNING`. The status line repeats each pick's precision: "Picked ±4 mm at this zoom · zoom in to refine".
- Buttons: "Clear all" and "Preview" (toggle) on the left; "Discard" and, primary and rightmost, "Apply to {moving}" on the right. Apply moves the cloud as one undo step, stores the record and says "Applied to {moving}. Ctrl Z undoes it · Shift R refines it." in the status line. Discard and Apply start a fresh session.

### Step bar

- Fine align only. Four steps in the options bar: `Clouds · Region (optional) · Refine · Review`, with a `·` in `INK_3` between them. Each is a 16 px marker with the step number (1 to 4), or a bare tick once the step is done, then the name at 12.
- Three states. Current: filled `ACCENT` disc, number in `SURFACE`, name in `INK`. Done: a tick in `OK`, name in `INK_2`. Not yet reached: a 1 px `INK_3` ring, number in `INK_3`, name in `INK_2`.
- A step is done when it has its result: Clouds always, Region once the session went past it (Skip counts), Refine while a current refinement exists. Review is never done.
- Revisiting: a click goes to any step already reached. The whole bar is disabled while a refine runs. Going back keeps later inputs. Changing the clouds, region, options, anchors, visible points or either cloud's transform makes an earlier refinement out of date.
- Hints by step: Clouds "Choose the cloud to align and the cloud to align it to"; Region "Left drag draws a lasso on the target · Shift adds · Alt subtracts"; Refine "Run refines the current alignment on the shared part", and while it runs "Refining · Cancel stops it"; Review "Apply moves the cloud as one undo step". With no session the hint reads "Open two clouds first".

### Fine align panel

- While Fine align is active its panel takes the Inspector's place: 280 wide, scrolling, with one label-caps header per step ("Clouds", "Region", "Refine", "Result"). A header's note sits right-aligned in `INK_3`.
- Footer buttons are right-aligned, the step's primary rightmost: "Next", "Run", "Apply to {moving}". Secondary buttons sit to its left.
- Clouds: a grid of three combos, Reference, Align and To. An entry reads "{name} (reference)" or "{tick} {name}" for a cloud already aligned. Notes: "{moving} is already registered to {target} ({date}). A new run replaces it on Apply." in `INK_2`, and in `WARNING` "{target} is not aligned yet. {moving} will follow it, not the reference.". The combos are disabled while a refine runs. Button: "Next".
- Region: header "Region" with the note "optional · whole clouds if empty". A checkbox "Use the pending selection on {name} (2 shapes)", or the line "No pending selection on {name}"; a checkbox "Use the clip box of {name}", disabled with "{name} has no clip box"; the selection count in mono; a refusal in `WARNING`. Buttons: Skip and Next. A left drag draws the lasso on the target (`PENDING` outline, Shift adds, Alt subtracts, as in section 8).
- Refine: header "Refine". Checkbox "Hold {n} point pairs as anchors", on by default, available when the moving cloud's record is a point-pair alignment to this target; otherwise disabled as "Hold point pairs as anchors" with the hover "No point-pair alignment of {moving} to {target}". Then "Estimate scale" with "bound ± n %", "Keep vertical axis", and a collapsed "Advanced" header holding Max start distance (m), Levels, Iterations / level, Sample (points per cloud) and Anchor weight (%). Button: Run. While it runs the inputs are disabled and a mono progress line shows "Reading points · 40 %" and then "Level 2 of 3 · iteration 4 · threshold 12 mm · RMSE 5.1 mm · overlap 84 %", with Cancel on its own row below. The job also shows in the Activity popover as "Register {moving} to {target}". A live convergence plot of the rows so far sits under the buttons, 120 high and fixed; it stays after a cancel or a failure.
- Review: see below.

### Pair markers

- A marker is a numbered disc (the plane pick disc, section 9) in its pair's data colour (section 2), pair `n` taking colour `(n − 1) mod 3`, with the number in `SURFACE`. The markers of the selected pair draw in `SKY`.
- The pick whose match is awaited carries a dashed ring in the pair colour and the label "Click the match for pair 3" on a `VIEWPORT` plate. While a row is selected no match is awaited, because a pick then replaces that pair's slot.
- Markers draw in every step while a tool is active, on the clouds Show draws, and the moving marker follows the result the moving cloud shows.

### Show control, tints and cameras

- Floating at the viewport's top centre, in the view bar's container: the modes as selectable buttons (Align by pairs: Split, Overlay; Fine align: Both, Target, Moving), then a Tint checkbox with a dark box so its light tick shows. `Tab` switches them (tooltip "Tab cycles"). `F` frames the clouds Show draws.
- Split (Align by pairs, the default): the viewport's left half draws the reference, the right half the moving cloud, each with its own camera, divided by a fixed 2 px `SURFACE` line. Orbit, pan, zoom and `F` act on the half under the pointer (`F` outside both frames both). Each half has its cloud's name in its outer top corner and a Copy view button in its outer bottom corner. No view cube, box outlines or preview in Split; turning Preview on switches to Overlay.
- Each Show mode keeps its own camera, so the two clouds can be far apart before the first solve. The first visit to a mode frames the clouds it shows.
- Tint is on by default. The target draws in the target tint and the moving cloud in the moving tint (section 2), as uniform colours that leave the saved colour mode alone. Colour by residual draws over the tint.
- Every other cloud is hidden while the tool is active. The moving cloud draws where the shown result puts it: the pair result with Preview on (Align by pairs), the current transform before a refinement, the running estimate (taken at most every 250 ms) while Refine runs, and in Review the result chosen in Show. Nothing is saved until Apply.

### Review

- Header "Result". The panel is too narrow for a label and two values, so each measure's label takes its own line and the two values sit in two columns below it, under the column heads "Before" and "Refined" (`INK_2`). Rows: "Score (truncated RMS, {mm} mm cut)", "RMSE (point-to-plane, {mm} mm threshold)", "Overlap (moving points within {mm} mm)", "Scale", and "Pair RMSE" only with anchors. Values are mono: millimetres, percent, and scale to four decimals with "± σ" on the refined one. Every label has a hover definition. Without a current refinement only the Before column shows.
- The never-worse guard: when the refinement was rejected, the Refined column is `INK_3`, the "Refined result" radio is disabled and the engine's refusal shows in `WARNING`, ending "Keeping the current alignment." (for example "Refine made the fit worse (score {mm} mm to {mm} mm). Keeping the current alignment."). Other engine warnings follow, each as "! {warning}" in `WARNING`.
- An out-of-date refinement shows "Refine is out of date: the clouds, region, options or visible points changed since it ran." in `WARNING`. Its columns, radio, charts and residual map are gone until Refine runs again, and Apply is disabled.
- With a current refinement, a radio line "Show: Before · Refined result" picks the result the viewport draws and Apply uses. Below it, on its own line, the checkbox "Colour by residual" (on by default), offered only while the map can show: a current refinement, its residual field, no refine running.
- Two button rows. Above: "Charts…" and "Export report…". Below: "Discard" and, primary and rightmost, "Apply to {moving}", disabled with the hover "Apply needs a current refined result" when no refined result is current. Export report… writes a report built from what Apply would store.
- Apply moves the cloud as one undo step, stores the record and says "Applied to {moving}. Ctrl Z undoes it." in the status line. Discard and Apply both start a fresh session.
- Report: the Method opens with "Start. The fine alignment started from {moving}'s transform at the time, holding {n} picked pairs from its point-pair alignment as weighted anchors." or "… with no anchors."; the residual series is named "Before"; the guard text ends "The alignment it started from was kept."; the Pairs chart is left out without anchors.

### Charts panel

- "Charts": a dock panel with the `CHART_LINE` icon, opened by "Charts…" or the Window menu as a floating window 560 × 420 at the viewport's top right, one selectable tab per chart and a plot 300 high. It has no Close button; close it from its tab or the Window menu. Esc does not close it.
- Tabs: Convergence, Overlap, Residuals, Pairs (only with anchors), and Scale when scale was estimated.
- Plots draw the same charts as the report with `egui_plot`, series in the chart series colours (section 2) by order, a dashed series as a dashed line, markers as dashed vertical lines in `MUTED`, the band as a faint fill. They zoom and drag; a double click resets to the report's axes.
- The panel follows the session each frame, with no frozen copy, and closes when the session ends or its pairs stop solving.

### Residual map

- "Colour by residual" paints the moving cloud at the shown result by each point's distance to the target surface, through the five-stop residual ramp (section 2): `−limit` at the cool end, `0` light yellow, `+limit` at the warm end, interpolated in sRGB and clamped at ±d_final, the refine's final threshold. Positive (warm) means the moving point lies on the side facing away from the target's centre. A point with no planar target sample within the score cut (d_eval, the cut of the Score row) draws `Residual, no match`; a point further than ±d_final from the surface but inside the cut draws the end-of-ramp colour.
- The map shows only in Review, with a current refinement. Unticking it, leaving Review or the tool, Apply or a stale refinement removes it. Flipping Before or Refined result recomputes it. The moving cloud streams its nodes again when the map turns on or off, so its detail refills for a moment.
- Legend: at the viewport's bottom left while the map shows, in the view bar's container: the ramp as a 160 × 10 bar, then "−18 mm … +18 mm" in mono, then a swatch and "grey: no value or beyond the range". There is no scale bar to sit above (D-059).

### Inspector: Registration section

- A cloud with a registration record shows a "Registration" section in the Inspector, open by default, after Clip box. Its first line is the headline: "Aligned to TLS_01 · 12 Dec 2026 · score 6.1 mm · scale 1.0127 ± 0.0004" (without Refine, "pair RMSE 6.1 mm" replaces the score). Notes follow in `WARNING`: "Not current: the transform changed since", "{target} moved after this alignment", "{target} was removed after this alignment". A link "Export report…" writes the stored record's report.

### Inspector: History

- After Transform, collapsed by default. One mono row per step, oldest first: "3  ICP · 13 Dec 2026 14:02 · RMS 4.1 mm" (the RMS only when the step has one); the current (last) row in `INK`, earlier rows in `INK_2`; "No transform changes yet" when empty.
- Step labels: `Start` (the transform before the first change), `Transform`, `Reset`, `Pairs`, `ICP`, `Matrix`, `Inverse of {n}`, `Move`, `Rotate` (a handle drag). Pivot-only edits and commits that change nothing add no step; previews add nothing until committed.
- A click selects a row and shows its cloud matrix below as a 4-column mono grid (rotation-scale columns 6 decimals, translation 3) with the buttons "Copy", "Revert to here" and "Apply inverse". Revert is disabled on the current step ("This is the current step"); its hover reads "Moves {name} back to this step and drops the later steps. Ctrl Z restores them."; Apply inverse's hover reads "Applies the inverse of this step's change on top of the current matrix, as a new step.".
- Footer links: "Matrix…" and "Export CSV…". Messages in the status line: "Reverted {name} to step {n}. Ctrl Z undoes it.", "Matrix copied", "Saved {path}", "History not saved: {error}".
- History follows the transform: Ctrl Z of a transform change removes the steps it added and restores the ones it dropped, so the last step always equals the cloud's transform. Registration records stay separate and "Not current" is still derived from transform equality.

### Matrix dialog

- Non-modal dialog (section 10, floating-window style, as the Charts panel), titled "Cloud matrix" with the subtitle "{name}: source coordinates to scene coordinates" in `INK_3`. Opened by "Matrix…" in the Inspector's History.
- A 4 × 4 grid of mono text cells prefilled with the cloud's current matrix, and the hint "Type values or paste a 4×4 matrix into any cell.". Pasting a whole matrix into one cell fills all sixteen.
- Checkbox "Apply on top of the current matrix" (hover "As CloudCompare's Apply transformation: the new matrix is this one times the current one."). Buttons: "Invert" and "Copy" on the left; "Cancel" and, primary and rightmost, "Apply" on the right. Esc closes.
- Refusals in `WARNING` under the grid: "A matrix is 16 numbers, four per row.", "Not a number: {token}", "The last row must be 0 0 0 1.", "The matrix must be a rotation with one uniform scale (no shear, no mirror).". Apply says "Applied the matrix to {name}. Ctrl Z undoes it." and adds a `Matrix` step.
- Text format: four lines, row-major, four numbers with 12 decimals separated by one space, each line ending in a newline (CloudCompare compatible).

## 16. Tools and panels

Board: Toolbars (10), window anatomy on board 00. Spec: [toolbars.md](../specs/done/round-06/toolbars.md). Icons: [tool-icons.md](tool-icons.md).

### Grouped tool rail

- One 32 × 32 button per group, radius 6, icon 20, shown member's icon. Tool groups: Navigate, Select (Lasso select, Plane), Clip (Clip box, Section), Transform (Move, Rotate), Measure (Distance, Polyline, Area, Height, Inspect point), Register (Align by pairs, Fine align, Georeference). One divider, then command groups: Filters, Classify, Export (Export LAS/LAZ, Export section, Export orthophoto; Analyse joins when its first command ships). A group with one member is a plain button.
- A filled corner triangle (legs 4, 3 px in from the bottom-right corner, `INK_2`; `MUTED` when disabled, `ACCENT_TEXT` when selected) marks a group with two or more members. Selected (`SELECTED` fill, `ACCENT_TEXT`) when the active tool belongs to the group; command groups never show selected.
- Click runs the shown member. Press and hold 300 ms, right-click, or click the corner zone opens the flyout; a held press that opens it does not also run the member. A disabled shown member still opens the flyout.
- Tooltip: "Name  Key", the disabled reason on line 2 when there is one, and for groups "Hold or right-click for N more" in `MUTED`.
- Flyout: popover to the right of the button, 4 px gap, radius 8, `SURFACE`, 6 px padding, at least 220 wide. One menu row per member: a 6 px `ACCENT` dot for the shown member, icon 16, label, key cap. Clicking a row runs it, makes it the shown member and closes the flyout; Esc or an outside click closes it.
- Keys: a tool's own key selects it and makes it shown. Shift plus the key of any tool of a group runs the next member after the shown one, wrapping, skipping disabled ones: Shift L (Select), Shift C (Clip), Shift T (Transform), Shift M (Measure modes and Inspect), Shift R (Register; right after Align by pairs it lands on Fine align). Command groups have no cycling keys.
- Below 560 px of height the rail scrolls with no visible scrollbar.

### Dock

- One right column, 320 wide by default, 280 to 480, built on `egui_dock` 0.18. Panels (Scene, Classes, Measures, Inspector, History, Charts, Results, plus the contextual Pairs, Fine align and Control points) are tabs: split into leaves, drag between leaves, tear off into floating windows and back, collapse a leaf to its tab bar, close and reopen from the Window menu. Floating windows stay within the area below the menu and options bars.
- Tab bar 28 high, panel name only in the label style (`INK_2`, active `INK` on `SURFACE`, 2 px `ACCENT` underline); the tab context menu offers Float and Close. Colours come from `theme::dock_style`.
- Default layout, top to bottom: Scene 30 %, Classes, Measures and Boxes 25 %, Inspector, History and Results 45 %. Charts opens floating when first shown.
- Results analysis rows (D-135): `#n`, the run's title ("C2C · Scan 3 to Scan 1") and its metric, or "Not current" in `WARNING` when any of its fields is stale (hover adds "Not current: Scan 3 moved since"). Menu: Colour by this (when the run has a field), Recompute (only when stale; disabled until an operation registers), Remove in `ERROR`. C2C rows (D-136): the menu adds Show chart (the signed distance histogram with the statistics in its legend and the tolerance as two markers) and Export report… (statistics, timings and histogram tables plus the chart); Recompute reruns the run with its stored parameters and is disabled with a reason when the reference is closed or a Selection is gone. M3C2 rows (D-137) read "M3C2 · Scan 3 to Scan 1" with "<share> % significant" as metric; their chart is over core values with ±LoD markers and the legend shows `LoD95 …` and `from core points at 5 cm`; Export report… adds `core_points.csv`. Remove is one undo step: "Removed “C2C · Scan 3 to Scan 1”. Ctrl Z restores it." Empty text: "Registrations, sections, the georeference and analysis runs appear here."
- Planes rows (D-140): a Planes run reads `#n Planes · <cloud> · <scope>` and "N found". While the run or one of its plane rows is selected, one row per plane follows it ("Plane 1 · 12.40 m² · tilt 0.3°", RMS below); clicking one makes its points the pending selection. Thin rows (D-141) read "Thin overlaps · <cloud>" and "N % selected". Both menus: Export report… and Remove.
- Contextual panels: Pairs exists only while Align by pairs is the tool, Fine align only while Fine align is; Control points only while Georeference is, as a floating window left out of the saved layout; they cannot be closed. Other panels stay open whatever the tool.
- Icon strip: the double-caret button at the tab bar's right end shrinks the column to a 40 px strip with one 32 × 32 icon per panel; a click opens the panel as a 300 wide popover left of the strip (up to 70 % of the window high), one at a time. Floating windows are unaffected.
- Window menu: one check row per closable panel, Collapse panels to icons, Reset layout (default dock, expanded, every group's shown member reset, saved; not undoable).

### Layout file

- `layout.json` in the per-user data folder (`%LOCALAPPDATA%\Cirrus`, `~/Library/Application Support/Cirrus` or `~/.local/share/Cirrus`), per user, written when the layout changes (on pointer release and after layout commands), read at start. Holds the dock state, strip collapsed, dock width and each group's shown member by stable id.
- Contextual panels are not saved. A missing file gives the default layout; an unknown version, parse error or unknown id resets only the part that failed, with "Layout reset: {reason}" in the status line. A write failure shows "Layout not saved: {error}". An unreadable file is kept, not overwritten.
