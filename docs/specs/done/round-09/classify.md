# Round 09: classify

Agent-written design, 14 December 2026. The owner was unavailable, so every open question is settled in section 10 as "Decision: what — why — cost if wrong". This is round 08 "Classify" in the [operations roadmap](../round-05/operations-roadmap.md) (§2.4, §3.6, §4.3, §5); the December 2026 update renumbered it to 09.

## 1. Why

Cirrus classifies by hand today: lasso, plane pick, the three noise filters and Assign ([editing-classes-design.md](../round-03/editing-classes-design.md)). Architects and heritage surveyors also need classified clouds they cannot draw by hand at 2B points: bare terrain for site plans and contours, vegetation stripped from facades and roofs, and a first split of a building into walls, floors and roofs for Scan-to-BIM. This round adds those as filters that feed the existing select-first flow, so nothing new is learned about committing, undoing or exporting classes.

## 2. Goals, non-goals, anti-goals

Goals:

1. **Ground.** Cloth Simulation Filter (Zhang et al. 2016) [S B] over visible clouds. Result: a pending selection for "2 Ground" and a terrain raster kept with the scene.
2. **Height above ground (HAG).** Per-point height over the terrain raster, as a range filter and as a scalar field for Scalar colour mode.
3. **Vegetation.** HAG plus local shape (planarity and scatter from a 16-neighbour PCA) [S B], in low, medium and high bands matching ASPRS classes 3, 4 and 5.
4. **Contours.** Marching squares on the terrain raster [S B], shown in the viewport and exported as DXF.
5. **Geometric segmentation.** Round 08's detected planes labelled Wall, Floor, Ceiling or Roof by normal and height, each label selectable for Assign.
6. **Speed.** The roadmap targets in section 9 hold on the 2B+ acceptance project.

Non-goals:

- Openings (doors and windows as holes in walls). The roadmap marks the method "(verify)" and the round's scope row leaves it out. Later.
- Learned segmentation (RandLA-Net, KPConv, ONNX). Out of the core build per roadmap §5.1 item 7.
- Progressive Morphological Filter or CSF+PTD hybrids [S B]. CSF alone meets the accuracy target.
- CSF slope post-processing. See decision D3.
- A DTM export as GeoTIFF or mesh. The raster is internal; contours and LAS classes are the deliverables. GeoTIFF stays in the roadmap's "10 and later".

Anti-goals:

- No new crates. Rasters, cloth and marching squares are each under a few hundred lines; PCA, the DXF writer, the scalar-field layer and plane detection come from rounds 06 to 08.
- No whole-cloud load. Every pass streams octree tiles under the tier budget (roadmap §1, principles 1 and 5).
- No new commit path. Every result is a pending selection; Assign, undo and edit layers are unchanged.

## 3. Dependencies and what this round assumes

- **Normals (round 07, plan 03).** The converter estimates PCA normals from 16 neighbours and stores them as the Potree `normal` attribute ([render-and-camera-path.md](../round-07/render-and-camera-path.md) §4.4). This round reuses the shared PCA code for vegetation features (section 6) and needs no stored normals: round 08's plane detection uses them when present and estimates them otherwise.
- **Round 06, extract and document** ([extract-and-document.md](../round-06/extract-and-document.md)). Its hand-written DXF R12 writer in `cirrus-core` (§7.2: `999` comments, `HEADER`, `LAYER` table, POINT and LINE, test-only group-code reader) and its Results panel (§4, closes D-127; rows are views over scene records, numbered by position, with Show chart and Export report…).
- **Round 08, analyse** ([analyse.md](../round-08/analyse.md)). This round uses these of its concepts and does not redesign them:
  - *Scalar-field layer* (§4) and the extended `ColorMode::Scalar` with its field chooser, `[low, high]` clamp and legend (§5), fed per node through `ViewerEngine::set_scalar_overlay`. HAG registers as one field; NaN means no value.
  - *Plane detection* (§9): Analyse > Detect planes… writes one analysis run record per run, each plane stored with point, normal (unoriented), hull, oriented box, area, RMS and inlier count; a plane becomes a pending selection as `Add(Plane)` with the plane and max distance, clipped to its oriented box.
  - *LAS extra bytes* (§12): only stored whole-cloud fields are exported.
  - *Synthetic generator* in `convert/test_support.rs` (§16) and *measurement* by report phase timings, criterion benches and a manual orbit (decision 22; there is no `--job` harness).
- **Existing code.** `run_filter`, `FilterSpec`, `eligible()`, tiles with margin, the hash-grid `nearest()` and `FilterInfo` declared science (`crates/cirrus-core/src/edits/`); `EditJobs` and the Activity popover; `OperationReport` (`crates/cirrus-app/src/report.rs`); the filter dialog (`app/filter_dialog.rs`). New filters are new `FilterSpec` variants with `FilterInfo` records.

## 4. Ground (cloth simulation)

### Algorithm

CSF turns the cloud upside down, drops a cloth of particles on it, and calls points close to the settled cloth ground [S B]. Only the cloth grid lives in memory.

1. **Raster pass.** Stream eligible points from the coarsest octree level whose spacing is at most a quarter of the cloth cell (D2). For each cloth cell keep the lowest z (the highest point of the inverted cloud). Memory: one f32 per cell.
2. **Cloth pass.** Simulate the cloth on that raster: gravity step, collision with the cell's lowest z, then spring constraints between neighbours, repeated until the largest movement falls under 0.005 m or 500 iterations. Rigidness (constraint iterations 1, 2 or 3) comes from the Terrain choice. Each iteration is a Jacobi update over the grid with rayon. Cells without points have no collision and are carried by their neighbours.
3. **Classify pass.** Stream every eligible point at full resolution. A point is ground when its height over the bilinearly interpolated cloth is within the max distance. Ground points join the pending selection, and their z is added to a per-cell sum and count.
4. **Terrain raster.** Each cell's height is the mean z of its ground points; cells with none take the cloth height (D4).

All passes are in world coordinates, after each cloud's registration transform, so one cloth covers every visible cloud.

### Parameters

Roadmap §3.6, minus slope post-processing:

| Parameter | Default | Range |
|---|---|---|
| Terrain | Gentle slope | Flat (rigidness 3), Gentle slope (2), Steep (1) |
| Cloth cell | 0.50 m | 0.05 to 5 m |
| Max distance to cloth | 0.20 m | 0.01 to 2 m |

The cloth extent is the eligible points' bounding box in plan. A run whose grid would exceed 16 M cells is refused with a message naming the smallest cell that fits (D5).

### Flow

`Filters > Ground (cloth simulation)…` opens a non-modal dialog like the existing filter dialog. It previews on the loaded level of detail within 1 s (badge "Preview · coarse"), and "Find ground" runs the full pass as an edit job with progress and cancel. The result is a pending selection drawn in the selection highlight; the user adds or subtracts with the lasso and presses Enter to assign "2 Ground" as today.

When the full pass ends, the terrain raster becomes the scene's **ground model**: the raster file plus the parameters and the octree identities it was computed from. One ground model per scene; a new run replaces it (D6). Cancelling or discarding the pending selection still keeps a completed raster, because HAG and contours need the terrain, not the class.

### Report

An `OperationReport`: parameters, cloth cell count and iterations to converge, ground and non-ground point counts and shares, phase timings, and a histogram of point heights over the cloth (residuals) with the max distance marked. "Export report…" sits in the dialog footer after a run.

## 5. Height above ground

HAG of a point is its z minus the terrain raster's bilinear height at its x, y. Points outside the raster have no value (NaN, as round 08 fields).

- **Filter.** `Filters > Height above ground…` with a range, default 0.5 to 2.0 m. Disabled with a tooltip "Run Ground first" when the scene has no ground model. Output: pending selection.
- **Scalar field.** "Height above ground" appears in the Scalar colour mode's field chooser once a ground model exists. It is a derived field: its `ScalarOverlay` closure computes each node's values from the raster when the node decodes, instead of reading a `.field` file, so it is not stored (D7) and is not exported as LAS extra bytes. This round adds a sequential ramp to `ColorMode::Scalar` (round 08's is diverging) for it, clamp default 0 to 10 m.
- **Stale model.** If a cloud's octree identity or transform differs from the ground model's record, HAG still runs and the dialog shows "Ground model is older than cloud X; run Ground again", because a re-registration of a few centimetres matters to vegetation bands but not to contours.

## 6. Vegetation

A vegetation point is above the ground, not on a plane, and scattered. Per point, PCA of its 16 nearest neighbours gives eigenvalues λ1 ≥ λ2 ≥ λ3:

- planarity = (λ2 − λ3) / λ1
- scatter = λ3 / λ1

The covariance and eigen solver are the shared PCA code (round 07's converter normals, round 08's `sym_eigen` plane fits), exposed to return eigenvalues as well as the normal (D8). Neighbours come from the k-nearest hash grid that SOR and ROR already use (`edits/filter.rs`, not round 08's radius grid), over tiles with margin. Points are first screened by HAG, so PCA runs only on candidates.

`Filters > Vegetation…`:

```
Band:        (Low | Medium | High | All)          sets the HAG range below
HAG          [ 0.20 ] to [ 0.50 ] m               Low 0.2–0.5, Medium 0.5–2.0, High 2.0–∞, All 0.2–∞
Scatter over [ 0.05 ]   Planarity under [ 0.50 ]
Footer:      Result becomes a pending selection   Cancel   Find vegetation
```

After a band run, the Assign class suggestion is the matching ASPRS class (3 Low, 4 Medium, 5 High vegetation); "All" suggests 5. The roadmap sketch's "scatter over 0.4" was a placeholder; the defaults above are calibrated on the synthetic scene in plan 02 and recorded there (D10). The report lists points per band and histograms of scatter and planarity for the selected points.

## 7. Contours

Marching squares on the terrain raster [S B], with linear interpolation along cell edges, then segments chained into polylines.

```
File > Export contours…       (enabled when a ground model exists)
  Interval [ 0.50 ] m   Index every [ 5 ] th   Range [ auto min ] to [ auto max ] m
  [x] Show in viewport                         Cancel   Export…
```

- **Viewport.** Contours draw as lines in the GUIDE colour on the terrain, index contours heavier, using the line drawing that measures already use. They show while the dialog is open and after export until the dialog's toggle is cleared.
- **DXF.** One R12 file from round 06's DXF writer: its `999` comments (Cirrus version, "units: metres", EPSG when set), layers `CIRRUS_CONTOURS` and `CIRRUS_CONTOURS_INDEX` named like round 06's `CIRRUS_*` layers, each contour a 3D POLYLINE (VERTEX, SEQEND) at its elevation, world coordinates. This round adds the POLYLINE entity to that writer (D11).
- **Smoothing.** None beyond the raster cell. Architects set a cell of 0.25 to 1 m for site plans; finer cells give finer contours.

The raster is at most 16 M cells, so contouring runs in well under a second and needs no job.

## 8. Geometric segmentation

Input: round 08's planes from one `Analyse > Detect planes…` run (the run selected in Results, else the latest), in any of its scopes. Each plane is labelled by its unoriented normal n and its position. Let tilt be the angle between n and vertical.

| Rule | Label |
|---|---|
| tilt over 80° | Wall |
| tilt between 10° and 80° | Roof |
| tilt under 10° and nothing above the plane's footprint (coarse level occupancy, more than 0.5 m above) | Roof |
| tilt under 10°, and the nearest horizontal plane below that overlaps its footprint is 1.8 m or more lower | Ceiling |
| tilt under 10°, otherwise (including the lowest) | Floor |

The 10° tolerance matches the Detect planes normal tolerance. The height rules are cheap: horizontal planes are sorted by height, and footprint overlap is a test on their outlines' bounding rectangles in plan (D12).

`Analyse > Segment planes…` (enabled once planes exist):

```
Segment planes · 214 planes
  Wall      132 planes · 8,412,330 points    [Select]
  Floor      31 planes · 2,104,882 points    [Select]
  Ceiling    27 planes · 1,960,410 points    [Select]
  Roof       24 planes ·   610,214 points    [Select]
  Plane list: label chooser per plane, sorted by area; click a row to frame it
```

"Select" makes that label's planes the pending selection, one `Add(Plane)` per plane as round 08 selects a single plane; point counts are the planes' recorded inlier counts. The user then assigns. Classes "Wall", "Floor", "Ceiling" and "Roof" are created on first use as user classes (lowest free code in 64 to 255, matched by name if already present) and the Assign suggestion points at them (D13). Changing a plane's label in the list moves its points to the other row. Points not on any plane are untouched.

## 9. Performance and accuracy

From roadmap §4.3, plus targets for the parts it does not list. All bind on the 2B+ acceptance project on the reference laptop (roadmap §4.1), and every operation also meets the shared targets in roadmap §4.2 (orbit p95 at most 33.3 ms while running, cancel at most 500 ms, first progress within 2 s).

| Operation | Throughput | First preview | Peak memory beyond budget | Accuracy check |
|---|---|---|---|---|
| Ground (CSF) | at least 30 M pts/s (2B in about 1 min) | 1 s | raster-sized (16 M cells max, about 200 MB) | Total error under 5% on the synthetic terrain with buildings and trees |
| Height above ground | at least 50 M pts/s | 1 s | raster-sized | Exact against the generator's terrain function within raster interpolation error (under 1 cm at 0.5 m cells on smooth terrain) |
| Vegetation | at least 5 M candidate pts/s (normals rate) | 1 s | tile-bounded | Precision and recall over 90% on the synthetic trees, facades excluded |
| Contours | 16 M-cell raster under 1 s | instant | polylines-sized | Every vertex within 1 mm of the raster's interpolated height at the contour level; closed contours on a synthetic hill |
| Segment planes | 1,000 planes under 100 ms | instant | plane-sized | Every synthetic wall, floor, ceiling and roof labelled correctly in the generator building |

Measurement follows round 08 decision 22 (D15): phase timings in each operation report, criterion benches for CSF and the PCA features on 1 M and 10 M point fixtures, a manual orbit during each job, and the acceptance JSON in `docs/round-09-acceptance/`.

Round 08's generator in `convert/test_support.rs` gives walls and floors only. Plan 01 extends it with the terrain part (rolling terrain from a known function, box buildings with flat and pitched roofs, trees as noise blobs on trunks); plan 04 adds multi-storey interiors. Every accuracy check above is exact against that ground truth.

## 10. Decisions

- **D1. CSF on CPU, not GPU.** What: rayon over tiles and a Jacobi cloth. Why: roadmap principle 3 puts cloth simulation on the CPU, and the cloth is small. Cost if wrong: if the 30 M pts/s target fails, the classify pass (a raster lookup) moves to a compute shader; the cloth stays.
- **D2. Raster pass reads a coarse level.** What: the coarsest level with spacing at most a quarter of the cloth cell. Why: principle 2; the cloth only needs each cell's lowest point. Cost if wrong: the cloth floats a few centimetres over thin low features (kerbs); fall back to full resolution, which doubles the ground pass time.
- **D3. No slope post-processing.** What: dropped from the roadmap sketch. Why: the Steep terrain choice covers steep slopes, and post-processing adds a second classification rule to explain. Cost if wrong: small misclassification at break lines on steep sites; it is a later add-on to the classify pass.
- **D4. Terrain raster is the mean of ground points, cloth where empty.** What: accumulated in the classify pass. Why: free, and closer to the real surface than the cloth, which rigidness smooths. Cost if wrong: rough terrain shows cell-scale noise in contours; switch to the cloth height, a one-line change.
- **D5. 16 M cell cap.** What: refuse larger cloths. Why: keeps the raster about 200 MB with its sums and the cloth under a second per 100 iterations. Cost if wrong: a 4 km × 4 km site at 1 m cells is refused; tiled cloths are later work.
- **D6. One ground model per scene.** What: the latest run replaces it; stored as a raw little-endian f32 raster with a JSON header in the scene's edits folder, referenced from the scene file. Why: HAG and contours need one terrain, not a history. Cost if wrong: comparing two ground runs needs re-running; versioned models are additive later.
- **D7. HAG computed on decode, not stored.** What: a raster lookup in a `ScalarOverlay` closure when the node decodes; it is not a `.field` file, so LAS export skips it. Why: it is cheaper than reading a stored field and cannot go stale against the raster, and the overlay closure already runs per decoded node. Cost if wrong: users who want HAG in LAS ask for a "store as field" pass, about as long as the classify pass.
- **D8. Vegetation features recompute PCA.** What: reuse the shared PCA code for eigenvalues, not stored normals. Why: normals alone give no planarity or scatter, and storing eigenvalues would grow every point. Cost if wrong: vegetation is slower than 5 M pts/s on dense canopies; store λ ratios in a later converter option.
- **D9. Ground model in Results, filters in their dialogs.** Decision: the ground model shows as one row on round 06's Results panel ("Ground model · cell 0.50 m · 61 % ground", Show chart, Export report…, no Remove because a new run replaces it, like the georeference); Vegetation, HAG and Segment planes keep "Export report…" in their dialogs like the existing filters. Why: round 06 builds the panel and rows are views over scene records; the ground model is one, filters leave only a pending selection. Cost if wrong: a filter run record type later.
- **D10. Vegetation defaults set by calibration.** What: scatter 0.05 and planarity 0.5 start values, final values fixed in plan 02 on the synthetic scene. Why: the roadmap's 0.4 scatter is not backed by the survey. Cost if wrong: real canopies need other values; they are dialog fields, and the report shows the distributions to tune them.
- **D11. Contours extend round 06's DXF writer.** Decision: add R12 POLYLINE/VERTEX/SEQEND to the hand-written writer round 06 plan 10 builds, layers `CIRRUS_CONTOURS` and `CIRRUS_CONTOURS_INDEX`. Why: round 06 already writes R12 with layers and comments, and its decision 8 names POLYLINE/VERTEX as the extension. Cost if wrong: none expected.
- **D12. Floor, ceiling and roof by stacking rules, user-correctable.** What: the table in section 8, with a per-plane label chooser. Why: normals are unoriented and scan positions are unknown, so only geometry is available; the chooser fixes the cases the rules miss (an indoor-only scan's top ceiling reads as Roof). Cost if wrong: the user relabels planes in the list; no data is touched until Assign.
- **D13. Wall, Floor, Ceiling and Roof as user classes.** What: codes from 64 to 255, created by name on first use. Why: ASPRS 1.4 has no such codes, and 6 Building would lose the split. Cost if wrong: a consumer that expects 6 Building needs the user to assign 6 instead, which works today.
- **D14. Scope is visible, unclipped points.** What: the same `eligible()` rule as the existing filters; the roadmap's "Current selection" scope is dropped for ground. Why: the clip box already restricts area, and one rule is simpler. Cost if wrong: a user who wants ground on a lassoed area sets a clip box first.
- **D15. No `--job` harness.** Decision: measure as round 08 decision 22 does (report phase timings, criterion benches, manual orbit). Why: the roadmap's `--job` harness was never built. Cost if wrong: frame time under load is read by hand once per round.

## 11. Testing

- Unit: cloth convergence on a flat plane and a tilted plane; classify pass on generator terrain within the error target; bilinear raster lookup at cell edges and outside the extent; eigenvalue features on synthetic planes, lines and blobs; marching squares on a cone (concentric closed contours) and on saddle cells; segment chaining; DXF output parsed back by a small reader in the test; segmentation labels on the generator building.
- Fixture (`#[ignore]`): ground, HAG and vegetation on a 10 M point generated octree, checking accuracy targets and that peak memory stays raster-sized.
- Real app: ground, vegetation and contours run on the 2B+ project with their report timings recorded, and a `--screenshot` with HAG colouring and contours shown.
- Owner acceptance: the acceptance JSON meets section 9, and the DXF opens in the owner's CAD tool with contours at the right elevations.

## 12. Left to the builder

Type and command names, the raster file header fields, the cloth time step and gravity constants within the CSF paper's values, how the preview chooses its loaded nodes, panel layout within the design system, and the exact eigen solver (closed-form 3×3 is expected).

## 13. Proposed plan split

Plans in `docs/plans/done/round-09/`, one at a time, each ending in the gate and its own checks. Rounds 06 and 08 must be complete before this round starts (plan 01 adds the ground model's Results row; plan 03 needs the DXF writer).

1. **Plan 01, ground.** Depends on: round 06 plan 09 (Results panel); round 08 (test generator). Tasks: (1) synthetic terrain scene generator with buildings and trees; (2) raster pass and cloth simulation in `cirrus-core` with unit tests; (3) classify pass and terrain raster as a `FilterSpec` variant with `FilterInfo` and the CSF citation; (4) ground model file, scene reference and Results row; (5) Ground dialog with coarse preview, job, pending selection and report; (6) criterion bench and accuracy fixture test.
2. **Plan 02, height above ground and vegetation.** Depends on: plan 01; round 07 plan 03 (PCA code); round 08 (scalar-field layer). Tasks: (1) HAG lookup and range filter; (2) HAG scalar field on decode with sequential ramp and stale-model warning; (3) PCA eigenvalue features from the converter normal code; (4) vegetation filter with bands and Assign suggestions; (5) calibrate defaults on the generator and record them; (6) reports and bench.
3. **Plan 03, contours.** Depends on: plan 01; round 06 plan 10 (DXF writer). Tasks: (1) marching squares and segment chaining with tests; (2) POLYLINE entity in round 06's DXF writer, read back with its test reader; (3) Export contours dialog; (4) viewport contour lines; (5) real-app screenshot check.
4. **Plan 04, geometric segmentation and round acceptance.** Depends on: round 08 (plane detection); plans 01 to 03 for the acceptance run only. Tasks: (1) generator multi-storey building with known walls, floors, ceilings and roofs; (2) labelling rules with tests; (3) user classes created by name; (4) Segment planes dialog with per-label Select and per-plane chooser; (5) report; (6) round acceptance run on the 2B+ project into `docs/round-09-acceptance/` and `PROGRESS.md` close.
