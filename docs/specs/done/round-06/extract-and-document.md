# Extract and document

Status: implemented by round 06 plans 08 to 12. Drafted 2026-12-14, written by an agent while the owner was away; every
open question is settled in section 15 so work can proceed, and the owner
reviews those calls. Implements the rest of round 06 in the
[operations roadmap](../round-05/operations-roadmap.md) (sections 2.6, 3.1 to
3.3, 5 and 5.1). Plans: round 06 plans 08 to 12 (section 16).

Inputs: the roadmap; [toolbars.md](toolbars.md) for the rail, dock and command
model; [clip-box.md](clip-box.md) and [clip-box-drafts.md](clip-box-drafts.md)
for boxes; [registration-design.md](../round-05/registration-design.md) for the
operation report, Charts panel and point-pair solver; the
[design system](../../../design/design-system.md) (DS).

## 1. Summary

Round 06 turns Cirrus into a drawing tool. Six pieces:

1. **Measures**: Polyline, Area and Height join Distance in the Measure group.
2. **Results panel**: the dock tab the toolbars spec reserved (D-127), listing
   registrations, sections and the georeference.
3. **Section tool (S)**: a horizontal or vertical slab that cuts the view,
   singly or as a series, with "Look along section".
4. **Section output**: full-detail extraction of the slab, RANSAC line fitting,
   and Export section… to DXF R12 plus an optional PNG.
5. **Orthophoto export**: a scaled orthographic PNG of the top plan or a
   section plane, with a world file and a report.
6. **Georeference**: control points solved with the registration point-pair
   solver, applied to every cloud, plus an EPSG code stored as a tag.

No new dependency. DXF and world files are hand-written; PNG uses the `image`
crate already in `cirrus-app`.

## 2. Goals, non-goals, anti-goals

Goals:

- An architect cuts a plan at 1.10 m or a section along a picked line in under
  a minute, sees it as a drawing, and gets a DXF that opens in AutoCAD with the
  points and fitted wall lines on separate layers.
- A series of plans (every 0.50 m, or one per storey) in one action.
- A scaled orthophoto of the plan or a facade that drops into CAD or GIS at the
  right place and size.
- Polyline length, polygon area and vertical height measured on the cloud.
- The project moved into site or national coordinates from surveyed control
  points, with residuals per point and a report.

Non-goals (this round):

- Tilted ("Free") section planes. Slabs are horizontal or vertical only.
- Joined polylines or closed outlines in the DXF (LINE and POINT only).
- Contours, depth and height rasters, GeoTIFF, reprojection between CRSs.
- Snapping to planes or plane intersections (round 08 Analyse).
- An ortho of an arbitrary two-pick elevation: a vertical section gives the
  same plane.
- Colour by result (needs the scalar-field layer of round 08).

Anti-goals:

- A slab left clipping the view that the user cannot find or switch off
  outside the Section tool (the clip box lesson).
- A DXF or world file in a frame the report does not state.
- A georeference that moves some clouds and not others.

## 3. Today (what this builds on)

- **Measure**: Distance only (`Tool::Measure`, M) and Inspect point (I).
  `Measurement { id, first, second }` of `MeasurementEndpoint`s (point
  references that follow the cloud transform), saved in the scene file. The
  Measures tab lists them.
- **Clip**: a cloud box and a scene box, both yawed boxes (`ClipBox`), culled
  in the fragment shader through two `clip_rows` slots. CPU side,
  `ClipFrame::keeps` and `tiles::region` read the points inside a box.
- **Jobs**: the Activity popover lists `jobs` by id with reserved ids for
  export and registration (`EXPORT_JOB`, `REGISTER_JOB`); `CancelToken`
  everywhere; `FileJob` for one-shot background work.
- **Report**: `OperationReport` with `Text`, `Table` and `Chart` blocks writes
  `report.md`, SVG charts and CSVs to an empty folder. Registration is its only
  user. The Charts panel draws a report `Chart` with `egui_plot` but only for
  the live registration session.
- **Solver**: `solve_pairs(pairs, PairOptions { keep_vertical,
  estimate_scale })` returns the similarity, per-pair errors, RMSE and flags.
- **Camera**: perspective and orthographic, preset views (Top 7, Front 1,
  Side 3). The engine renders into its own colour texture; pixel readback
  exists only in tests.
- **Scene file**: JSON, version 4, new fields arrive with `#[serde(default)]`.
- **CRS**: none. `Metadata.projection` exists for Potree compatibility and is
  always empty.

## 4. Results panel

The dock tab `Panel::Results` (`LIST_CHECKS`), in the middle leaf with
Classes, Measures and Boxes, as [toolbars.md](toolbars.md) section 4.3 has it.
It closes D-127. The Window menu gains its row.

- Title with a count: "Results 5".
- One row per item, newest last: icon, title, key metric in mono.

  ```
  #1  Registration · Scan 3 to Scan 1        RMS 3.1 mm
  #2  Section 1 · horizontal 3.200 m         1,204,330 pts
  #3  Section 2 · vertical 0.05 m            —
  #4  Georeference · 5 points · EPSG:25829   RMS 8.2 mm
  ```

  The number is the row's position, not a stored id. A section that was never
  extracted shows "—".
- Rows are views over scene data, not a new store: registration records
  (`Scene.registrations`), sections (`Scene.sections`) and the georeference
  (`Scene.georeference`), ordered by their creation time. Later rounds add
  row kinds the same way, each a view over its own scene record (round 08:
  analysis runs; round 09: the ground model).
- Click selects one row; Ctrl or Shift click extends (used by Export section…
  for a series). Selecting a row:
  - Registration: selects the moving cloud and frames it.
  - Section: toggles it **applied** (clipping), like a Boxes row. One section
    is applied at a time; applying another replaces it.
  - Georeference: shows its control-point markers until another row is
    selected.
- Context menu:
  - Registration: Show chart, Export report….
  - Section: Look along section, Fit lines, Export section…, Rename, Remove.
  - Georeference: Show chart, Export report….
- Registration and georeference records have no Remove: each is replaced by
  the next run, and removing a record would not undo its transform.
- **Show chart** opens the Charts panel on that row's charts. The Charts panel
  shows the live registration session when one is running, otherwise the
  charts of the selected Results row.

## 5. Section tool

Rail: Clip group, member Section, key **S**, icon `icons::SECTION`, command
`Tool(Section)` (already listed as planned in toolbars.md).

### 5.1 The slab

A section is a slab: a plane plus a thickness. It is stored and rendered as a
yawed `ClipBox` in world coordinates, so the existing box maths, shader test
and CPU `ClipFrame` serve it.

- **Horizontal**: the plane is z = height. The box spans the scene bounds in X
  and Y (expanded by 1 m) and height ± thickness/2 in Z.
- **Vertical**: two picks A and B on the plan set the section line. The box's X
  axis runs from A to B (its yaw), its length is |AB|, its Y size is the
  thickness, its Z span is the scene bounds (expanded by 1 m). An arrow on the
  slab marks the **view side**; "Flip" reverses it.
- A third clip slot in the shader (`clip_rows` grows from two boxes to three)
  holds the applied section. A point shows only if every applied box keeps it,
  as today.
- **Show** mode: "Slab only" discards points outside the slab; "Slab + context
  dimmed" draws them at 25% brightness instead. A new mode bit (4, dim
  outside) in `flags.w` does this; the pick pass discards dimmed points, so
  measures on a section snap only to the cut.

### 5.2 Tool behaviour

```
Options bar: [Horizontal | Vertical]  Height 3.200 m  Thickness 0.05 m
             [ ] Series  Step 0.50 m  Count 5   Show: (Slab only | Slab + context dimmed)
Canvas:      Horizontal: click a point; its z sets the height.
             Vertical: click A, then B; the slab appears with its view arrow.
             The slab outline draws in PENDING. One arrow handle at the slab
             centre moves it along its normal; the height or offset label follows.
Inspector:   Section 2 · vertical · 0.05 m · 1,204,330 points
             [Look along section]  [Fit lines]  [Export section…]
```

- Opening the tool with an applied section edits it. Otherwise the first
  click (or pair of clicks) creates "Section N" (lowest unused N), adds its
  Results row and applies it.
- **New section** in the options bar starts another one; the next click
  creates it.
- Typed Height, Thickness and the handle edit the applied section. Section
  edits are not in the undo history (like saved boxes); Remove in Results is
  the way back.
- **Series**: with Series ticked, the creating click makes Count sections at
  Step intervals along the normal, starting at the clicked position (upward
  for horizontal, towards the view side for vertical). Each is its own row;
  the first is applied.
- Leaving the tool keeps the applied section clipping. Its Results row shows
  it as applied and a click there stops it. The status bar shows
  "Section 2 applied" while one is, so the cut is never invisible.
- Esc cancels a pending first pick (vertical), then leaves the tool.

### 5.3 Look along section

Switches to the orthographic projection facing the plane: horizontal uses the
Top view; vertical sets yaw so the camera looks along the normal from the view
side, pitch 0. It frames the slab. The existing projection toggle (5) and
views keep working afterwards.

### 5.4 Extraction

Fit lines and Export section need the slab's points at full detail. An
extraction job (Activity row "Section 2 · extracting") walks every visible
cloud's octree, descending only into nodes whose bounds intersect the slab
(after the cloud transform), reads them with `read_node`, and keeps points
that:

- lie inside the slab (`ClipFrame::keeps`, f64),
- are kept by the cloud box and scene box,
- are not deleted and are in a visible class (the edit stack's effective
  class).

Output: a list of slab points in the section's 2D frame (section 7.1) with
their colour, held only for the job's consumer, not saved. The point count is
stored on the section for its Results row. Cancel returns within 500 ms;
memory is slab-sized.

## 6. Line fitting

"Fit lines" runs a job on the extracted points (CPU, `cirrus-core`):

1. Thin the 2D points to one per grid cell of tolerance/2.
2. Sequential RANSAC: sample two points, count inliers within the tolerance,
   keep the best line after an adaptive number of iterations (capped at 1,000
   per line, seeded generator so runs repeat).
3. Split the best line's inliers into runs along the line wherever the gap
   exceeds 0.05 m. Each run at least Min length long becomes a segment,
   refined by a least-squares fit (2x2 covariance, closed form); its endpoints
   are the extreme projected inliers. Remove all of that line's inliers.
4. Repeat until no line gathers at least 30 inliers or 500 segments exist.

Defaults: tolerance 0.01 m, min length 0.20 m, both in the Inspector next to
Fit lines. Each segment stores its endpoints, inlier count and RMS residual.

Fitted lines draw in `GUIDE` on the slab. In the Section tool a click on a line
removes it (the pick tests distance to the drawn segment in screen space before
the point pick). Lines are saved with the section; Fit lines again replaces
them.

## 7. Export section

`Command::ExportSection` (`BLUEPRINT`), File menu and the rail's Export group,
enabled when at least one section is selected in Results or applied.

```
Export section…   (dialog, 420 wide)
  Sections:  Section 2                     (or "3 sections")
  DXF:       [x] Points, one per [ 0.01 ] m   [x] Fitted lines
  PNG:       [ ] Image at [ 2 ] mm/px   (the orthophoto renderer, section 8)
  Folder:    D:\survey\sections   Choose…
  Footer:    Cancel   Export 3 sections
```

Per section it writes `<name>.dxf`, `<name>.png` and `<name>.pgw` when PNG is
ticked, and `<name>-report/`. It refuses to overwrite existing files, naming
the first clash. One job extracts, (re)fits when the section has no lines,
and writes.

### 7.1 The 2D drawing frame

Every output of a section (DXF, PNG world file, line CSV) uses one 2D frame,
stated in the report and as DXF comments:

- Horizontal: u = world X, v = world Y. Georeferenced coordinates survive.
- Vertical: u = distance along the section line from pick A, v = world Z.
  The report gives A in world coordinates and the line direction, so the
  drawing can be placed in 3D.

### 7.2 DXF R12, hand-written

A `cirrus-core` writer, about a hundred lines, ASCII DXF version AC1009:

- `999` comments: Cirrus version, section name, frame, EPSG when set, "units:
  metres".
- `HEADER` with `$ACADVER AC1009`.
- `TABLES` with a `LAYER` table: `CIRRUS_POINTS` (colour 8, grey) and
  `CIRRUS_LINES` (colour 1, red).
- `ENTITIES`: `POINT` per thinned point on `CIRRUS_POINTS` (one point per cell
  of the chosen spacing, the cell's first point), `LINE` per fitted segment on
  `CIRRUS_LINES`. Z is 0. Coordinates with 4 decimals.
- `EOF`.

### 7.3 Section report

`OperationReport` titled "Section 2": metadata (clouds, frame, plane, height or
line, thickness, point count, EPSG), a Table `lines.csv` (u1, v1, u2, v2,
length m, inliers, RMS mm), a Chart "Line-fit residuals" (histogram of segment
RMS in mm), and phase timings (extract, fit, write).

## 8. Orthophoto export

`Command::ExportOrtho` (`IMAGE_SQUARE`), File menu and the rail's Export group.

```
File > Export orthophoto…   (dialog, 420 wide)
  View:        (Top plan | Section ▾ [Section 2])
               Section depth: (Slab only | Beyond the plane)
  Area:        (Visible extent | Current view)          24.10 x 17.80 m
  Resolution:  [ 2 ] mm/px  ->  12,050 x 8,900 px · 1 file · about 320 MB
  Gaps:        Fill holes up to [ 3 ] px
  Output:      [ ] Split into tiles of 8192 px
  File:        D:\survey\orthos\plan.png   Choose…
  Note:        Points are read at the level whose spacing is 1 mm or finer.
  Footer:      Cancel   Export orthophoto
```

- **View**. Top plan looks straight down at everything the clip boxes keep. A
  section looks along its normal from its view side. "Slab only" renders the
  slab; "Beyond the plane" renders everything on the far side of the plane
  (a box from the plane to the scene bounds), which gives a cut plan from a
  horizontal section and a facade elevation from a vertical one.
- **Area**. Visible extent: the bounds of the kept points projected on the
  image plane. Current view: the viewport's frame. The dialog shows the size.
- **Look**. The image uses the viewport's colour mode and EDL setting, so what
  the user set up is what they get.
- **Preview**. While the dialog is open the camera switches to the chosen
  orthographic view and the export frame draws in `SKY`; Cancel restores the
  camera.
- **Rendering**. The renderer gains an offscreen path: an orthographic camera
  over one tile (2048 px square), a target of that size and a readback
  (`copy_texture_to_buffer`, as the tests do), sharing the engine's device and
  node cache so the viewport keeps drawing. A tile renders after every node in
  it whose spacing exceeds GSD/2 has its children loaded (or has none), with
  the point budget lifted for the export. Point size is the level spacing in
  pixels, at least 1.
- **Assembly**. Tiles copy into one RGB image held in memory. Empty pixels are
  filled from the nearest filled pixel within the Gaps radius (CPU, two-pass
  distance). A coverage mask records which pixels had data before filling.
- **Size cap**. One image up to 200 Mpx (600 MB). Above that, "Split into
  tiles" is forced and each 8192 px tile is a separate PNG with its own world
  file, so memory is one tile.
- **World file** (`.pgw`, six lines): pixel width, 0, 0, minus pixel height,
  u and v of the upper-left pixel centre. Top plan and horizontal sections use
  world X and Y; vertical sections use the section frame (u, v), so the PNG
  and the section DXF overlay in CAD.
- **Report** written next to the image as `<name>-report/`: view, plane,
  frame, GSD, level used, point count, size, coverage share ("Coverage
  94.2 %") and `coverage.png` (the mask), phase timings. Orthophotos are
  files, not scene objects: no Results row.

Export section's PNG option runs this renderer with View = that section, Slab
only, Visible extent.

## 9. Measures: Polyline, Area, Height

Three `MeasureMode` members in the Measure group, after Distance, no own keys
(Shift M cycles), icons `LINE_SEGMENTS`, `POLYGON`, `ARROWS_VERTICAL` as in the
DS icon table. Snapping stays "nearest point".

- **Polyline**: each click adds a vertex; double-click or Enter finishes;
  Backspace removes the last vertex; Esc drops the unfinished one. Label
  "#4 · 23.418 m" at the last vertex; the Measures row adds "5 legs".
- **Area**: same picking, at least three vertices, drawn closed. Area is the
  magnitude of the Newell vector (½ Σ pᵢ × pᵢ₊₁), which is the polygon's area
  on its best-fit plane and exact when the vertices are coplanar. Label
  "#5 · 41.206 m²"; the row adds the perimeter.
- **Height**: two clicks; label "#6 · Δz 3.204 m"; the row adds the
  horizontal distance. Drawn as a vertical line from the lower point to the
  higher point's level plus a horizontal leg, in `MEASURE`.
- Model: `Measurement` gains `kind: MeasureKind { Distance, Polyline, Area,
  Height }` and `points: Vec<MeasurementEndpoint>` replaces `first`/`second`.
  The file DTO keeps `first` and `second` and adds `#[serde(default)] kind`
  and `#[serde(default)] more: Vec<EndpointDto>` (vertices after the second),
  so older files load as distances and older readers still read the first
  leg.
- Each finished measure is one undo step, as Distance is today.

## 10. Georeference

Register group member Georeference, icon `MAP_PIN_AREA`, command
`Tool(Georeference)`, no own key (Shift R cycles). It reuses the pair picking
markers and `solve_pairs`.

```
Control points   (floating panel, viewport top left, like Pairs)
  #  Name    X (E)          Y (N)           Z        Picked   Residual
  1  CP01    512034.112     4381220.905     41.233   ✓        4.1 mm
  2  CP02    512061.870     4381231.004     41.198   ✓        6.0 mm
  3  CP03    …                                       Click the point for CP03
  [+ Point]  [Import CSV…]
  [x] Keep vertical  [ ] Estimate scale            RMS 5.2 mm
  EPSG [ 25829 ]
  Footer:  Cancel   Apply to 4 clouds
```

- **Points**: typed rows or Import CSV… (columns name, X, Y, Z; comma,
  semicolon, tab or space; a header row is skipped when its X is not a
  number). Selecting a row and clicking the cloud picks its point (a point
  reference, precision as in Align by pairs). A row's checkbox turns it off
  ("off" in Residual).
- **Solve** live from three picked, enabled points: `solve_pairs` with moving
  = the picked world point, target = the surveyed point. Keep vertical on by
  default (levelled scanners); scale off by default. Residuals and flags as in
  Align by pairs.
- **Apply** moves every cloud in the scene by the same similarity: one undo
  group, one transform-history step per cloud (`StepSource::Georeference`),
  and saves the `GeorefRecord`. Opening the tool again loads the record; picks
  follow the clouds, so a second Apply solves the remaining correction.
- **EPSG**: an integer field, optional. Stored as `Scene.crs: Option<u32>`.
  Cirrus does not look the code up or reproject. It appears in every report's
  metadata ("CRS: EPSG:25829"), the DXF comments and the Results row. LAS
  export does not write a CRS record (LAS 1.4 needs WKT, which Cirrus cannot
  produce without a CRS database).
- **Report**: control points table (`control_points.csv`: name, surveyed
  X Y Z, picked X Y Z, residual mm, enabled), the transform, RMS, options,
  EPSG, and a Chart "Residual per point". Results row "Georeference · 5
  points · EPSG:25829 · RMS 5.2 mm".

## 11. Data model and scene file

Version stays 4; every new field has `#[serde(default)]`, so older files open
unchanged and older readers ignore the new fields.

| Field | Content |
|---|---|
| `sections: Vec<SectionDto>` | id, name, created, kind (horizontal or vertical), origin (world), yaw, thickness, length (vertical), flip, applied, points (last extracted count), lines (u1, v1, u2, v2, inliers, rms), fit tolerance and min length |
| `georeference: Option<GeorefRecord>` | created, software, points (name, surveyed, `PickRef`, enabled), options, result transform, RMS, per-point errors |
| `crs: Option<u32>` | EPSG code |
| `measurements[].kind`, `.more` | section 9 |

The section's `ClipBox` is derived from the stored plane, not saved. A section
row's creation time orders Results with registrations and the georeference.

## 12. Design-system and manual changes

Each plan edits [design-system.md](../../../design/design-system.md) and logs a
row in `divergences.md` with ruling "revise design (agent, owner to confirm)"
for what it adds:

- §5: Section icon gets key S; Export orthophoto `IMAGE_SQUARE`.
- §7 File menu: Export orthophoto…, Export section… after Export LAS/LAZ….
- §9 tool states: Section (slab outline `PENDING`, fitted lines `GUIDE`,
  dimmed context), Polyline, Area, Height labels; Georeference markers.
- §10 dialogs: Export section (420), Export orthophoto (420).
- §16 dock: Results panel (closes D-127); Control points panel (contextual).
- §12 status: "Section N applied" chip.

Each plan also updates the user manual under `docs/site/src` for what it
ships.

## 13. Performance

Targets from roadmap 4.3, measured with phase timings in the reports and
criterion benches on synthetic fixtures (1 M and 10 M points):

| Operation | Target |
|---|---|
| Slab preview | instant (shader clip) |
| Slab extraction, 5 cm across the 2B+ project | 2 s |
| Line fit, 1 M slab points | 1 s |
| Orthophoto | ≥ 30 M pts/s into tiles; 150 Mpx facade under 3 min |
| Orbit while any job runs | p95 ≤ 33.3 ms |
| Cancel | ≤ 500 ms |

Benches: `slab_extract` and `fit_lines` in `crates/cirrus-core/benches/`.

## 14. Checks

- Unit (core): extraction keeps every point inside the slab and none outside
  on a synthetic grid, with a turned cloud and a scene box; deleted and hidden
  class points excluded; RANSAC recovers the walls of a synthetic room slice
  (endpoints within 1 cm, no stray segment over min length) and repeats
  exactly with the same seed; DXF writer output matches a golden file and
  parses back (a test-only reader of group-code pairs); world file values for
  a known frame.
- Unit (app): Newell area of a unit square at any tilt is 1; polyline length;
  height Δz; measurement DTO round trip and an old file loading as distances;
  section DTO round trip and derived `ClipBox`; series spacing and direction;
  georeference applies one transform to every cloud, one undo step, a step per
  cloud; CSV import variants; EPSG round trip; hole fill radius; tile layout
  and the 200 Mpx cap.
- GPU (ignored): third clip slot and dim bit; offscreen tile readback places a
  known point within 0.5 px.
- kittest: Results rows and context menus per kind; applying a section from
  Results; Export section and Export orthophoto dialogs' enabled states;
  Control points panel.
- Snapshots: `results_panel`, `section_options_bar`, `export_ortho_dialog`.
- Real-app checks (owner): cut a plan and a section, Look along section, Fit
  lines, export DXF and open it in a CAD program; export a top-plan ortho and
  insert it in CAD with the world file.

## 15. Decisions (agent, owner to review)

1. Decision: sections are yawed `ClipBox`es in a third shader slot — reuses the box maths, shader test and CPU `ClipFrame`, so no plane-clip path is added — cost if wrong: a later tilted section needs pitch and roll in the box frame (shader rows already take a full affine, so it is mostly UI).
2. Decision: no "Free" (tilted) mode — sloped planes are rare in architectural drawings and need box pitch, which clip-box-drafts left out — cost if wrong: one more mode later on the same box.
3. Decision: a vertical slab spans pick A to pick B, not the whole scene — architects pick the section line's ends deliberately — cost if wrong: a "Through whole scene" toggle.
4. Decision: one section applied at a time, toggled from its Results row, plus a status chip — meets the anti-goal of hidden clipping with no new control — cost if wrong: several applied sections need a list of slots.
5. Decision: section edits are outside undo — creation is cheap and Remove undoes it, as saved boxes are outside undo — cost if wrong: wiring sections into `EditCommand`.
6. Decision: dimmed context is not pickable — measuring on a section should snap to the cut — cost if wrong: one flag to pick dimmed points too.
7. Decision: extraction always reads full detail and honours deleted points, visible classes and both clip boxes — matches what the user sees and the exact-slab test — cost if wrong: a level choice for faster rough fits.
8. Decision: DXF R12 with POINT and LINE only, no polylines — LWPOLYLINE is not R12, and joining lines is one CAD command — cost if wrong: R12 POLYLINE/VERTEX output after a join step.
9. Decision: DXF and world files share a 2D drawing frame per section (world X, Y for plans; u along the line and world Z for vertical sections) — CAD users draw elevations in 2D and the files overlay — cost if wrong: a "3D world coordinates" option.
10. Decision: DXF points are thinned to 1 cm by default — a full slab can hold millions of points and a 60 MB DXF stalls CAD — cost if wrong: the spacing field already lets the user go finer.
11. Decision: Export section writes to a folder, one file set per section — the same path serves one section and a series — cost if wrong: a save-file dialog for the single case.
12. Decision: the section PNG reuses the orthophoto renderer — one raster path — cost if wrong: none expected.
13. Decision: no "Elevation from two picks" ortho view; a vertical section with "Beyond the plane" gives it — fewer modes — cost if wrong: a pick step in the dialog.
14. Decision: Area is Visible extent or Current view; no Selection bounds — clip boxes already bound the visible extent — cost if wrong: one more area option.
15. Decision: the ortho uses the viewport's colour mode and EDL, no channel options; depth and height rasters deferred — WYSIWYG and the given scope does not list rasters — cost if wrong: a channel chooser and a 16-bit depth PNG in a later plan.
16. Decision: the whole ortho is held in memory up to 200 Mpx, tiles forced above — `image` cannot stream PNG rows and a direct `png` dependency is not allowed this round — cost if wrong: peak memory above the roadmap's "one tile plus one row" for large single files; fix by adding `png` (already transitive) as a direct dependency.
17. Decision: orthophotos and section exports are files, not Results rows; their report is written beside them — no scene state for an output that lives on disk — cost if wrong: an Ortho record type in Results.
18. Decision: Results rows are views over registrations, sections and the georeference; numbers are positions, not ids — no second store to keep in sync — cost if wrong: numbers shift when a section is removed.
19. Decision: registration and georeference rows have no Remove — removing a record would not undo its transform — cost if wrong: a confirmed "Remove record" item.
20. Decision: Georeference is a Register-group tool (per toolbars.md), not an Edit menu dialog as the roadmap wrote — it picks on the canvas — cost if wrong: none; the Tools menu lists it.
21. Decision: Apply moves every cloud by one transform — the project moves as a unit, meeting the anti-goal — cost if wrong: a cloud chooser.
22. Decision: Keep vertical on, scale off by default — levelled TLS and surveyed control are both metric — cost if wrong: two checkbox defaults.
23. Decision: EPSG is a bare integer with no lookup, no reprojection, no LAS CRS record — roadmap 5.1 item 3, no new dependency, and LAS 1.4 needs WKT — cost if wrong: GIS users set the CRS by hand on import; a later round adds WKT through a CRS library.
24. Decision: control points come typed or from CSV — surveyors hand over coordinate lists — cost if wrong: none; typing still works.
25. Decision: area uses the Newell vector, not a PCA plane fit — exact for planar polygons, no eigen solver in the app — cost if wrong: slightly different area for strongly non-planar picks.
26. Decision: measurement DTO keeps `first`/`second` and adds `more` — older readers still load the first leg and no version bump — cost if wrong: a slightly odd file shape.
27. Decision: Polyline, Area and Height get no own keys — toolbars.md section 2.5 — cost if wrong: keys added later.
28. Decision: scene file stays version 4 — every field is additive with defaults, as the cloud tree did — cost if wrong: bump to 5 if a reader must reject.
29. Decision: design-system rows are logged as "revise design (agent, owner to confirm)" — the owner is away and the rule forbids silent edits — cost if wrong: the owner rules differently and the app follows.

## 16. Plan split

Plans in `docs/plans/done/round-06/`, one at a time as AGENTS.md requires.

| Plan | Title | Tasks (about) | Depends on |
|---|---|---|---|
| 08 | Measures: polyline, area, height | 5: model and DTO compatibility; Newell area, length and height maths; mode commands and picking (Enter, Backspace, Esc); viewport drawing and labels, Measures rows; DS rows and manual | none |
| 09 | Results panel and Section tool | 7: Results panel with registration rows (closes D-127); section model and scene file; third clip slot and dim bit; Section tool picks, options bar, handle, status chip; series; Look along section; DS rows and manual | plan 07 (clip box drafts touch the same clip code) |
| 10 | Section extraction, line fitting and DXF | 6: slab extraction job; RANSAC line fit in core with bench; fitted lines display and click removal; DXF R12 writer; Export section dialog, files and report; Charts panel shows Results charts | 09 |
| 11 | Orthophoto export | 6: offscreen tile render and readback; LOD rule and lifted budget for export tiles; assembly, hole fill, coverage mask, size cap; world file writer; Export orthophoto dialog, preview, job and report; section PNG option | 09 (section views), 10 (Export section dialog) |
| 12 | Georeference and EPSG | 5: Control points panel, picking and CSV import; live solve; Apply to all clouds with undo and history; record, scene file and EPSG; Results row, report and EPSG in DXF and reports | 09 (Results) |

Plan 08 can run in parallel with 09. Plan 12 can follow 09 directly, before
10 and 11.
