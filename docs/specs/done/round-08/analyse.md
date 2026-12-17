# Analyse: scalar fields, distances and planes

Draft design, 14 December 2026, written while the owner was unavailable.
Open questions are settled in section 15 as "Decision: what — why — cost if
wrong" for the owner to confirm or overturn.

Scope comes from the operations roadmap
([operations-roadmap.md](../round-05/operations-roadmap.md)): §2.5, the
Scalar colour mode in §3.1, §3.4, §3.5, §4 and the round 07 "Analyse" row of
§5, which became round 08 in the December update. Algorithms and citations
come from [the operations survey](../../../research/point-cloud-operations-survey.md),
cited as `[S A5]`, `[S A6]` and `[S B]`.

## 1. Why

Cirrus registers, cleans and classifies clouds, but cannot yet answer the
questions architects and heritage surveyors are paid to answer: how far did
this scan move from that one, is this wall plumb, how flat is this floor,
where exactly is this corner. This round adds those answers as non-destructive
per-point values (scalar fields), a heatmap to look at them, and reports that
carry the numbers.

## 2. Goals, non-goals, anti-goals

Goals:

- A **scalar-field layer**: one float per point, stored beside the cloud, never
  written into the octree; shown through the Scalar colour mode and exported
  as LAS extra bytes.
- **Cloud-to-cloud distance (C2C)**: nearest neighbour within a cutoff, exact,
  CPU reference on a hash grid, GPU compute path when the CPU misses the target.
- **M3C2 distance**: signed, normal-oriented, with a level of detection
  (Lague et al. 2013) [S A5, B].
- **Flatness and verticality** of the pending selection: plane fit, tilt,
  residual statistics, a straightedge check, a deviation heatmap.
- **Plane detection**: Efficient RANSAC planes (Schnabel et al. 2007) [S B],
  listed in Results, each one selectable.
- **Plane-intersection snapping** in the Measure tool [S B].
- **Overlap thinning**: one cloud's points per voxel where registered scans
  overlap, as a pending selection.
- **LAS extra bytes**: scalar fields travel in exported LAS/LAZ.

Non-goals: the normals pass (round 07, plan 03, delivers it in the converter;
see [render-and-camera-path.md §4.4](../round-07/render-and-camera-path.md));
change detection between epochs and registration-aware level of detection
(round 10); cloud-to-mesh distance, volume, spheres, cylinders and other
primitives (later); tolerance classes from a flatness standard (section 15);
showing extra-bytes attributes of imported files as scalar fields.

Anti-goals: an operation that loads a whole cloud; a number without its unit,
threshold and sample; a field silently shown on a cloud that moved since it
was computed; a frame hitch while a job runs.

## 3. What exists and what this round depends on

- **Scalar colour mode already exists.** `ColorMode::Scalar { limit }` in
  `cirrus-render` draws a diverging ramp (`SCALAR_RAMP`) clamped at
  `±limit`, grey (`SCALAR_NONE`) for no value, fed per node by
  `ViewerEngine::set_scalar_overlay` through the intensity slot of
  `GpuPoint`. Registration uses it for "Colour by residual". This round
  extends it; it does not add a second path.
- **CPU hash grid.** `register/align.rs` has `build_grid`, `around` and
  `nearest` (uniform grid, cell = cutoff, 27-cell scan) and `ResidualField`.
  C2C and M3C2 reuse them, moved to a shared `cirrus-core` module
  (`edits/filter.rs` keeps its own k-nearest grid for SOR and ROR). There is no
  `kiddo` and no `nalgebra` in the workspace (the roadmap assumed both);
  `register/linalg.rs` has `sym_eigen` and the PCA normal used by
  registration, which plane fits reuse.
- **Tiles with a margin.** `edits/tiles.rs` partitions a cloud into tiles of
  at most `TILE_POINTS` owned points and reads each tile plus a margin. Every
  whole-cloud pass here streams through it.
- **Edit layers and selection.** A selection is `SelectOp`s over
  `LayerKind::{Lasso, Plane, Filter}`; `PlaneGeometry` is a plane with a
  tolerance. Detected planes and overlap thinning produce selections of these
  kinds, committed with Delete or Assign as today.
- **Operation report and charts.** `OperationReport`, `Chart` and `Table` in
  `cirrus-app/src/report.rs` and the Charts dock panel come from round 05;
  round 06 plan 10 lets the Charts panel show a selected Results row's charts.
  Every operation here adds its own sections; no new report mechanism.
- **Jobs.** `JobStatus` and `CancelToken` as `RefineJob` and `ExportJob` use
  them; no new job framework.
- **Results panel.** Built by round 06 plan 09 (closes D-127;
  [extract-and-document.md §4](../round-06/extract-and-document.md)): rows
  are views over scene records, ordered by creation time, numbered by
  position, with Show chart and Export report…. This round adds an analysis
  run record per operation run and its row kind (section 13); it does not
  rebuild the panel (section 15).
- **Normals (round 07, plan 03).** Used when present, never required: C2C
  signs its distance by the reference normal, and plane detection checks
  normal agreement. Round 07 stores normals unoriented (PCA has no inside), so
  C2C orients them first (section 6) and plane detection compares `|n · m|`. Without normals C2C is unsigned and plane detection
  estimates PCA normals on its sample. Round 08 can start before round 07
  plan 03 lands.
- **No compute pipelines** exist in `cirrus-render`. GPU C2C would be the
  first.

## 4. Scalar-field layer

A field is one `f32` per point of one cloud, `NaN` for "no value", in metres
unless stated.

- **Record** (in the scene file): id, name ("C2C to Scan 1", "M3C2 to Scan 1",
  "Distance to plane #5"), unit, the id of the analysis run record it came
  from (not a Results row number, which is a position), coverage (`Visible part`, `Selection`, `Whole cloud`), the transforms
  of the cloud and of its reference at compute time, default clamp, and an
  optional level of detection.
- **File**: `<id>.field` beside the scene's `.layer` files. A JSON header, a
  node table (node name, offset, point count), then little-endian `f32`
  values per node in node order. Written tile by tile to a temporary file,
  table last, then renamed (atomic, like `write_layer`). Read per node by
  seek, so memory holds only loaded nodes' values.
- **Preview fields** ("Visible part") live in memory only and are dropped
  when a whole-cloud run replaces them or the scene closes. "Whole cloud" and
  "Selection" runs write a file.
- **Not current.** When either cloud's transform differs from the recorded
  one, the field stays visible, its legend and Results row say "Not current:
  Scan 3 moved since", and Recompute reruns it with the same parameters.
- **Remove** in Results deletes the record and its file (one undo step: the
  file moves to the scene's trash folder until the undo history drops it,
  as edit layers do — the builder follows the existing layer pattern).
- A cloud can hold any number of fields; one is shown at a time.

## 5. Scalar colour mode

The Display popover's existing Scalar entry gains:

- **Field chooser**: the selected cloud's fields by name, newest first.
  Clouds without fields grey the entry out with the tooltip "No scalar
  fields: run an Analyse command".
- **Clamp**: two numeric fields, low and high, default symmetric
  (`±cutoff` for C2C, `±max depth` for M3C2, `±3 × RMS` for distance to plane),
  so the ramp stays centred on zero. Points beyond the clamp and points with no
  value draw grey (roadmap §3.1).
- **Inline histogram** of the field's values on loaded nodes with the clamp
  handles on it; dragging a handle changes the ramp live.
- **Legend** in the viewport corner: ramp, clamp values with unit, field
  name, "Not current" when stale, and "LoD95 4.2 mm" for M3C2.
- The engine's `limit` becomes a `[low, high]` pair; the overlay closure reads
  the shown field's node values from the field store.

## 6. Cloud-to-cloud distance (C2C)

Dialog as roadmap §3.4 (Analyse > Cloud-to-cloud distance…, non-modal):
compared cloud, reference cloud, swap, method (Nearest point | M3C2), cutoff
(default 0.10 m), applies to (Visible part | Whole cloud | Selection), footer
"Result becomes a scalar field" and "Compute distances". The dialog states the
disk cost of a whole-cloud field ("writes 1.6 GB").

Algorithm [S A6, B]:

- For each compared point `p` (world coordinates through its cloud
  transform), the nearest reference point `q` within the cutoff, by a uniform
  grid with cell = cutoff and a 27-cell scan. Ties go to the lower point
  index, so results are deterministic.
- Value: `|p − q|`, signed by `n_q · (p − q)` when the reference carries
  normals, with `n_q` first oriented by the M3C2 rule (section 7) because
  round 07 stores normals unoriented; unsigned otherwise, and the legend says "unsigned (no normals in
  Scan 1)". No value beyond the cutoff.
- **Visible part**: loaded nodes of both clouds, about a second; this is the
  preview.
- **Whole cloud / Selection**: compared cloud streamed tile by tile; for each
  tile the reference's points inside the tile box grown by the cutoff are read
  at full detail (every node that intersects it), the grid is built, the tile
  is queried, values are appended to the field file. Memory is one tile of
  each cloud plus its grid.

Result: the compared cloud switches to Scalar mode on the new field; the
Charts panel shows the signed histogram with mean, median, RMS, p95 of
`|d|` and the share within a tolerance band the user types (default ±5 mm);
a Results row "#4 C2C · Scan 3 to Scan 1 · RMS 3.1 mm"; the report holds the
parameters, phase timings, points with and without a value, the histogram
image, the bin CSV and the statistics.

GPU path (cirrus-render, wgpu compute): the CPU builds each tile's grid
(counting sort into cell ranges) and uploads it with the reference points;
one invocation per compared point scans 27 cells. Coordinates are relative
to the tile centre in `f32` on both paths. Dispatches are batched (about 1 M
queries each) and submitted between frames so orbiting stays within target.
If the adapter lacks compute or a dispatch fails, the job continues on the
CPU and the report says which path ran.

## 7. M3C2 distance

Same dialog, method M3C2, with normal scale D (default 0.20 m), cylinder
diameter d (0.10 m), core spacing (0.05 m), max depth (the cutoff field) and
registration error (default 0 mm). Follows Lague et al. 2013 and py4dgeo's
defaults [S A5, B].

- **Core points**: the compared cloud's points of the shallowest octree level
  whose spacing is at most the core spacing (free subsample, roadmap
  principle 2).
- **Normal** at each core: PCA over reference points within D/2
  (`sym_eigen`). Orientation: towards +Z when `|n_z| ≥ 0.5`, otherwise
  horizontally away from the vertical axis through the reference cloud's
  bounding-box centre (section 15).
- **Distance**: points of each cloud inside the cylinder of diameter d along
  the normal, up to max depth either side; `d = mean₂ − mean₁` of their
  projections on the normal; `σ₁`, `σ₂`, `n₁`, `n₂` from the same points.
  Fewer than 3 points in either cloud gives no value.
- **Level of detection** (95 %):
  `LoD = 1.96 · sqrt(σ₁²/n₁ + σ₂²/n₂) + reg`; significant when `|d| > LoD`.
- **Field**: the core values, then every other compared point takes the value
  of its nearest core within twice the core spacing, so zooming in keeps the
  heatmap; the legend says "from core points at 5 cm".
- Whole cloud streams tiles with margin `max(D, d)/2 + max depth`.
- Charts: signed histogram with ±LoD marked, share of significant change;
  the report adds the LoD distribution and a CSV of core points (position,
  normal, d, LoD, significant) when there are at most 1 M cores.

## 8. Flatness and verticality

Analyse > Flatness and verticality, on the pending selection (any number of
clouds, world coordinates). Disabled with a tooltip when nothing is selected.

- **Fit**: least-squares plane by PCA of all selected points (streamed sums,
  so memory is constant); residual `r = n · (p − c)`, with `n` oriented
  towards +Z for floors and towards the camera for walls, so positive means
  proud of the surface on the side the user looks from (decision 14).
- **Kind**: wall when `|n_z| < sin 45°`, floor or slab otherwise.
- **Verticality** (wall): tilt from vertical `asin |n_z|`, offset over the
  selection's height ("24 mm over 3.2 m"), lean direction as the azimuth of
  the top's horizontal displacement.
  **Level** (floor): tilt from level `acos |n_z|`, fall over the selection's
  length, fall direction.
  Azimuths read "N 32° E" when the scene is georeferenced (round 06
  `Scene.georeference` set), otherwise
  "32° from +Y".
- **Flatness**: RMS, p95 and max of `|r|`, and signed min and max.
- **Straightedge** (length default 2 m, editable): residuals rasterised on an
  in-plane grid at the selection's spacing; along every grid row and column,
  every window of the straightedge length lays a line on the window's high
  points (upper supporting line of the profile); the gap is the largest
  distance from the line down to the surface. Reported: worst gap and the
  number of windows. After Bosché 2014's straightedge method [S B]; no grading
  against a standard (section 15).
- Inspector section "Plane fit · 412,880 points" as roadmap §3.5, with
  Colour by deviation and Export report….
- **Colour by deviation** writes a "Distance to plane" field on each
  selected cloud (selected points get `r`, others no value) and turns on
  Scalar mode. Charts: residual histogram and a profile of mean residual
  against height (walls) or along the longer axis (floors).
- A Results row per run; the report holds fit, tilt, statistics, straightedge
  and both charts.

## 9. Plane detection

Analyse > Detect planes… with min area (1.0 m²), max distance (0.01 m),
normal tolerance (10°), applies to (Selection | Clip box | Visible part).

- **Sample**: points of the shallowest level whose spacing is at most half
  the max distance, inside the scope. Normals from the octree when present,
  else PCA over 16 neighbours on the sample.
- **Detect**: Efficient RANSAC for planes only (Schnabel et al. 2007) [S B]:
  octree-localised minimal samples, score by inliers within max distance and
  normal tolerance, keep the best plane, refit by PCA, connected-component
  check on an in-plane grid at the sample spacing, remove its inliers,
  repeat until no candidate reaches the min area or the probability of a
  missed plane drops below 1 %. Fixed seed, so runs repeat.
- **Area**: occupied cells of that in-plane grid times the cell area (not the
  hull, which would overstate L-shaped walls).
- **Output**: one Results row per run ("#7 Planes · 23 found") expanding to
  one row per plane (area, normal azimuth and tilt, RMS). Each plane draws as
  its 2D convex hull outline in `GUIDE`. Clicking a plane row or outline
  makes a pending selection: `Add(Plane)` with the plane and max distance,
  clipped to the plane's oriented box, so Flatness and verticality runs on it
  next.
- Plane parameters (point, normal, hull, oriented box, area, RMS, inlier
  count) are stored in the run's record, so the outlines survive a save and
  round 09's segmentation reads them.

## 10. Plane-intersection snapping

The Measure tool options bar gains Snap to: Nearest point (today's
behaviour) | Plane | Plane intersection, with a radius (default 0.25 m).

- **Plane**: points of loaded nodes within the radius of the pick; RANSAC for
  one plane (max distance = 2 × local spacing), PCA refit; the pick projects
  onto it.
- **Plane intersection**: up to three planes found in turn in the same
  neighbourhood. Two planes meeting at 20° or more give their line and the
  pick moves to its nearest point; three give their corner.
- When the fit fails (too few points, planes near-parallel) the pick falls
  back to the nearest point and the status bar says why.
- A snapped endpoint is not a cloud point: it stores its position in the
  frame of the cloud whose point was picked, so it follows that cloud's
  transform like round 06's point references (decision 24).
- The snapped endpoint draws a small marker and the fitted plane patches as
  `GUIDE` outlines for a second. The measurement records its snap kind, shown
  in the Inspector ("corner of 3 planes").

## 11. Overlap thinning

Edit > Thin overlaps… (pending selection, select-first): clouds (default all
visible), voxel size (default the finest working spacing among them).

- World voxels; in each voxel holding points of two or more clouds, the
  cloud with the most points in that voxel keeps its points and every other
  cloud's points in the voxel are selected. Density falls with the square of
  range, so the densest cloud is the nearest station without needing station
  positions (section 15).
- Streamed over world tiles, each cloud's points read inside the tile; no
  margin, since voxels are tile-aligned.
- The status bar reports "Selected 182 M points in overlaps (31 %)"; Delete
  commits as any selection. A Results row and a report record the counts per
  cloud.

## 12. LAS extra bytes

- The export dialog gains "Include scalar fields" (default on). Each current
  whole-cloud field of an exported cloud becomes one extra-bytes attribute:
  data type float, name = field name truncated to 32 bytes, description =
  operation and reference, no-data = NaN (options bit set). Preview fields and
  not-current fields are skipped and listed in the export summary.
- The `las` crate writes the per-point bytes; the extra-bytes VLR
  (`LASF_Spec`, record 4) is written by hand. The reader already parses it
  (`parse_extra_bytes_vlr`), which gives the round-trip test.
- The processing report lists the fields written.

## 13. Interface summary

| Where | Items |
|---|---|
| New Analyse menu, after Filters | Cloud-to-cloud distance…, M3C2 distance… (same dialog, method preset), Flatness and verticality, Detect planes… |
| Edit menu | Thin overlaps… |
| Measure options bar | Snap to: Nearest point, Plane, Plane intersection; radius |
| Display popover | Scalar: field chooser, clamp, inline histogram |
| Dock | Results panel (round 06): analysis run rows with icon, "#n Kind · inputs", key metric in mono; right-click Show chart, Colour by this, Recompute (when not current), Export report…, Remove |
| Export dialog | Include scalar fields |

Compare epochs… stays out of the menu until round 10. Each addition goes
through the design-system divergence log before it is built.

## 14. Performance targets

Roadmap §4.2 binds every job: orbit p95 at most 33.3 ms while it runs,
cancel within 500 ms, first preview within 1 s, peak memory at most idle plus
the tier budget plus the output, first progress within 2 s. Per operation on
the 2B+ project and the RTX 4050 laptop:

| Operation | Throughput | First preview | Memory beyond budget | Accuracy check |
|---|---|---|---|---|
| C2C, CPU | measured, recorded; the GPU gate (section 15) | 1 s | two tiles plus grid | Brute force on 100 k points: same neighbour, same distance |
| C2C, GPU | at least 50 M pts/s | 1 s | grid under 1 GB | Same neighbour as CPU, distance within 1 µm |
| M3C2 | at least 200 k core points/s | 2 s | tile-bounded | py4dgeo on a shared fixture within 0.1 mm |
| Plane detection | 10 M point scope under 30 s | 2 s | sample-sized | Every synthetic wall over 1 m² found, normals within 0.5° |
| Flatness and verticality | 10 M point selection under 2 s | instant | constant (sums) plus raster | Known tilt to 0.01°, known RMS within 5 % |
| Plane snapping | under 50 ms per pick | n/a | neighbourhood | Corner of three synthetic planes within 1 mm under 2 mm noise |
| Overlap thinning | at least 20 M pts/s | 1 s on visible part | tile-bounded | Exactly one cloud left per shared voxel |
| LAS export with fields | at least 20 M pts/s uncompressed (unchanged) | n/a | streamed | Round trip of field values bit-exact |

Measurement: each job's phase timings and points processed go into its
operation report (so every report is a benchmark record), criterion benches
on 1 M and 10 M point fixtures (`c2c`, `m3c2`, `ransac_planes`), and the
round-close run on the laptop stored in `docs/round-08-acceptance/`.

## 15. Decisions

1. **Extend the existing Scalar mode** — Decision: add the field chooser,
   `[low, high]` clamp and legend to `ColorMode::Scalar` and its overlay — why:
   it already streams per-node values to the GPU and registration uses it —
   cost if wrong: none found; a second scalar slot would be a later change.
2. **Field storage** — Decision: one `f32` file per field with a node table,
   preview fields in memory only — why: per-node reads keep memory to loaded
   nodes; `f32` keeps sub-micrometre precision without a quantisation scheme —
   cost if wrong: 4 bytes per point on disk (8 GB for 2B); a 16-bit
   quantised format with a per-field scale would halve it.
3. **Stale fields** — Decision: label "Not current" and offer Recompute, never
   recompute automatically — why: a whole-cloud run is minutes and the user
   may be mid-registration — cost if wrong: one click per field.
4. **C2C sign** — Decision: sign by the reference normal when present,
   oriented first by the M3C2 rule (decision 10) since round 07 stores
   normals unoriented, unsigned otherwise — why: the roadmap's diverging ramp and signed histogram
   need a sign, and normals arrive with round 07 — cost if wrong: unsigned
   clouds show a one-sided ramp; reconverting with normals fixes it.
5. **C2C exactness** — Decision: reference read at full detail in each tile's
   margin — why: the accuracy target is exact nearest neighbour — cost if
   wrong: slower than a level-sampled reference; a "reference level" option
   could trade accuracy for speed later.
6. **No kiddo, no nalgebra** — Decision: reuse registration's hash grid and
   `sym_eigen` — why: the roadmap named both crates, but round 05 shipped its
   own grid and linear algebra and the grid is the GPU's own structure —
   cost if wrong: a k-d tree would be needed only for queries without a
   cutoff, which no operation here has.
7. **GPU C2C gate** — Decision: plan 03 first measures CPU C2C on the laptop;
   if it reaches 50 M pts/s the GPU plan is skipped and recorded — why: it
   would be the first compute pipeline, with frame-pacing risk — cost if
   wrong: none in function; time spent measuring.
8. **GPU equality** — Decision: "equals CPU" means the same neighbour index
   and a distance within 1 µm, both paths in tile-relative `f32` — why:
   bit-equality across GPU and CPU arithmetic is not achievable — cost if
   wrong: a stricter target would force `f64` emulation on GPU.
9. **M3C2 cores and fill** — Decision: cores from the compared cloud's octree
   level at the core spacing; finer points take their nearest core's value —
   why: free subsample, and the heatmap survives zooming — cost if wrong:
   fine points show a core's value, labelled as such; a cores-only display
   would be one flag.
10. **M3C2 normal orientation** — Decision: +Z for near-horizontal surfaces,
    away from the reference's vertical centre axis otherwise — why: py4dgeo
    orients by a fixed vector (default +Z), which is arbitrary for walls; for
    façades "outward" makes positive mean material added — cost if wrong:
    the sign flips for interior wall scans; a "flip sign" toggle is a small
    addition if users hit it.
11. **M3C2 registration error** — Decision: a typed parameter, default 0 —
    why: registration-aware LoD is round 10's job — cost if wrong: the user
    copies the registration score by hand.
12. **Flatness standard** — Decision: raw numbers only (RMS, p95, max,
    straightedge worst gap), no grading — why: the survey did not confirm
    FF/FL or ACI 117 formulas [S B, caveats] and the target users' national
    standard is unnamed — cost if wrong: grading is an added table over
    numbers already computed.
13. **Straightedge length** — Decision: 2 m default, editable — why: the
    roadmap's mock-up uses it and it is a common rule length — cost if wrong:
    users type another length.
14. **Wall orientation for flatness** — Decision: the residual's positive side
    faces the camera at the time of the command — why: "proud of the wall" is
    what the user means and PCA has no inside — cost if wrong: sign flips
    when run from the other side; the report states the side.
15. **Azimuths** — Decision: "N … E" only when the scene is georeferenced,
    else "from +Y" — why: an unregistered scan's +Y is not north — cost if
    wrong: none.
16. **Planes only** — Decision: Efficient RANSAC restricted to planes — why:
    walls, floors and roofs are the round's need; cylinders and spheres have
    no consumer yet — cost if wrong: the primitive set extends inside the
    same loop.
17. **Plane area** — Decision: occupied in-plane grid cells — why: a convex
    hull overstates L-shaped and perforated walls — cost if wrong: area off
    by up to one cell row along the edges.
18. **Snapping source** — Decision: fit planes locally at the pick, not from
    detected planes — why: works without a prior Detect run and on any
    corner — cost if wrong: a pick in sparse data fails and falls back to
    nearest point; snapping to detected planes could be added.
19. **Overlap thinning rule** — Decision: the densest cloud per voxel keeps
    its points — why: Cirrus stores no station positions and density is a
    proxy for range — cost if wrong: on grazing surfaces a farther station
    may win; a station-distance rule needs scan origins in the format.
20. **LAS no-data** — Decision: NaN declared as no-data — why: the field
    already uses NaN and the extra-bytes VLR can declare it — cost if wrong:
    a reader that mishandles NaN; switching to −9999 is one constant.
21. **Results panel from round 06** — Decision: reuse the Results panel
    round 06 plan 09 builds; plan 01 adds analysis run records and their row
    kind and actions — why: round 06 is specified, built first and owns
    D-127 — cost if wrong: none; if round 06 slips, plan 01 waits for it.
22. **No `--job` harness** — Decision: measure with report phase timings,
    criterion benches and a manual orbit during each job on the laptop — why:
    the roadmap's `--job` harness was never built, and a harness is not part
    of analysis — cost if wrong: frame time under load is read by hand once
    per round.
23. **Overlap thinning in Edit, not Analyse** — Decision: Edit > Thin
    overlaps… — why: it produces a selection to delete, like the filters,
    not a measurement — cost if wrong: a menu move.
24. **Snapped endpoints** — Decision: a snapped endpoint stores its position
    in the picked cloud's frame and follows that cloud's transform — why:
    round 06 endpoints are point references, and a corner is not a point —
    cost if wrong: a corner from planes of two clouds drifts when one cloud
    moves; re-snap fixes it.

## 16. Testing

- Unit (core): field file write/read round trip with NaN and empty nodes;
  C2C against brute force on random clouds with ties; tile margins give the
  same result as one whole-cloud pass; M3C2 on two parallel noisy planes a
  known distance apart (distance and LoD) and against a py4dgeo-generated
  fixture (terrain-like, normals near +Z, so orientation agrees); plane fit
  tilt and RMS on generated walls; straightedge on a profile with a known
  dip; RANSAC finds every wall of a generated room; three-plane corner;
  overlap thinning leaves one cloud per voxel; LAS extra bytes round trip.
- A small generator in `convert/test_support.rs`: walls and floors of known
  tilt, flatness and noise, and a pair of clouds with a known offset field.
- GPU (`#[ignore]`): GPU C2C equals CPU on 1 M points; batched dispatch
  cancels within 500 ms.
- App: scene round trip with fields and plane runs; "Not current" after a
  transform change; Results rows and Remove with undo.
- Real app: `--screenshot` of a field in Scalar mode on a fixture.
- Owner acceptance: a real wall's plumb and flatness against a hand survey
  or CloudCompare; C2C and M3C2 between two registered scans against
  CloudCompare; the section 14 table on the laptop.

## 17. Left to the builder

Module and type names, where the shared grid module lives, RANSAC sampling
details within section 9, the straightedge's grid step, the field file's
header fields beyond section 4, panel layout within the design system, and
the batch size of GPU dispatches.

## 18. Plan split

Plans live in `docs/plans/done/round-08/`, written one at a time (AGENTS.md §8).

1. **01-scalar-fields-and-results.md** — field file format (core) with
   tests; app field store, scene records, "Not current"; engine clamp
   `[low, high]` and overlay from the store; Display popover chooser, clamp,
   inline histogram and legend; analysis run records and their rows on
   round 06's Results panel (Colour by this, Recompute, Remove with undo);
   LAS extra bytes export and round trip. Depends on: round 06 plan 09.
2. **02-c2c.md** — shared hash-grid module moved out of registration; test
   generator (walls, offset pairs); core C2C over tiles with margin; Analyse
   menu and the distance dialog with Visible part, Selection, Whole cloud;
   job, field writing, Charts histogram and tolerance band; report, Results
   row, `c2c` bench. Depends on 01.
3. **03-c2c-gpu.md** — measure CPU C2C on the laptop and record it (stop
   here if at least 50 M pts/s, decision 7); first compute pipeline and grid
   upload in `cirrus-render`; batched dispatch between frames with cancel;
   GPU-equals-CPU ignored test; CPU fallback and the path named in the
   report. Depends on 02.
4. **04-m3c2.md** — core points from the octree level; PCA normals at D with
   orientation; cylinder statistics, LoD and significance; fill from nearest
   core; py4dgeo fixture test; M3C2 method in the dialog, charts, report and
   core-point CSV; `m3c2` bench. Depends on 02.
5. **05-plane-fit-and-snapping.md** — streamed PCA plane fit, tilt, lean,
   residual statistics and straightedge (core, tests on generated walls);
   Flatness and verticality command and Inspector section; Colour by
   deviation field, histogram and height profile, report and Results row;
   Plane and Plane intersection snapping in the Measure tool with fallback
   and Inspector snap kind. Depends on 01.
6. **06-planes-thinning-acceptance.md** — Efficient RANSAC planes with area
   and hull (core); Detect planes dialog, job, Results rows with per-plane
   rows, `GUIDE` outlines, click to select; `ransac_planes` bench; Thin
   overlaps… selection over world tiles; round-close measurements in
   `docs/round-08-acceptance/` against section 14. Depends on 05 (and 02 for
   the shared grid).

Order: 01, 02, then 03, 04 and 05 in any order, 06 last.
