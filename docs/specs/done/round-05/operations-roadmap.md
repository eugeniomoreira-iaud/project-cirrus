# Cirrus operations roadmap

Status: roadmap, updated 2026-12-15. Round 05 (registration) is done (plans 01 to 06). Round 06 is done (plans 01 to 12): transform handles, dock and tools, measures, the Results panel, sections with line fitting and DXF, orthophoto export, and georeference with EPSG; owner real-app checks are pending. Round 07 (render and camera path) is done (plans 01 to 04): quality stills, looks and presets, normals and light, saved views and camera-path video. Round 08 (analyse) is done (plans 01, 02, 04, 05 and 06; plan 03, GPU C2C, deferred): scalar fields, C2C and M3C2, flatness and verticality, plane snapping, plane detection and overlap thinning; laptop acceptance and owner real-app checks are pending. Round 09 (classify) is done (plans 01 to 04): ground (cloth simulation), height above ground, vegetation, contours and geometric segmentation; vegetation misses its throughput target, ground meets it at 10 M but not at 1 M (`70d2287`), and laptop, 2B+ and owner real-app checks are pending ([round-09-acceptance](../../../round-09-acceptance/README.md)). Meshing (round 10 below) is on hold by owner decision; the round 10 number went to automatic Fine align. Scope: every operation an architect or heritage surveyor needs from a point-cloud tool, the algorithms Cirrus should use, how each one looks in the app, how its speed is tested, and the order of rounds that builds them. Registration comes first and has its own design, [registration-design.md](registration-design.md); this roadmap summarises it and does not repeat it.

Sources. Algorithm choices and citations come from [the operations survey](../../../research/point-cloud-operations-survey.md), cited by section as `[S A1]` to `[S A7]` and `[S B]`. Items the survey marks "background" were not verified by search and are flagged "(verify)" here. UI vocabulary comes from [the design system](../../../design/design-system.md), cited as `[DS §n]`.

## 1. Purpose and principles

Cirrus already opens and streams 2B+ point projects, cleans them, classifies them by hand and exports edited LAS/LAZ with a processing report. The next rounds turn it into a tool that produces the deliverables architects are paid for: registered projects, sections, plans and elevations, deviation analyses and classified clouds. Every operation follows the same principles.

1. **Fast on big data.** No operation loads a whole cloud. Work is streamed node by node or tile by tile from the octree, under the CPU cache budget that the adaptive memory tiers already compute.
2. **Coarse to fine through octree levels.** The octree already stores every level of detail, so a subsample at a given spacing is free. Each operation picks the coarsest level whose spacing serves its output (a 2 cm ortho never reads 1 mm points) and refines only where needed. Previews run on the loaded level first, then the full pass follows.
3. **GPU compute where it pays.** wgpu compute is used for regular, data-parallel work with small per-point state: nearest neighbours on a hash grid, distance fields, rasterisation for orthos and sections. Branchy or graph-like work (RANSAC, region growing, pose graphs, cloth simulation) stays on the CPU with rayon. CPU is always the reference implementation and the fallback.
4. **Background jobs.** Every operation that can exceed 100 ms runs as a job: a row in the Activity popover with progress, an estimate when one exists, and a cancel that returns within 500 ms. The viewport keeps orbiting while a job runs [DS §11].
5. **Bounded memory.** Peak memory is set by the tier budget and the size of the output, never by N. Thread count follows the memory probe, not a fixed cap (filter notes, finding 3).
6. **Select-first.** Operations that pick points (filters, ground, plane fits) build a pending selection; the user commits it with Delete or Assign [DS §8]. Operations that measure a region act on the current selection or the clip box.
7. **Non-destructive.** Results land in layers: edit layers for deletions and classes, per-cloud transforms for registration and georeferencing, a new derived scalar-field layer for distances and deviations, and files for extracted geometry. Source points change only on export.
8. **Reproducible reports.** Every operation records its inputs, parameters, algorithm and citation, phase timings and metrics, and can export a mini report. One shared mechanism, introduced by registration, serves all operations (section 3.1).

## 2. Operations map

Status: **built** (in `main`), **planned** (in a numbered round below), **later** (after round 10, or only on demand). Compute: CPU means rayon over octree tiles; GPU means wgpu compute or render passes. N is points processed, k neighbours, M output cells.

### 2.1 Ingest and georeference

| Operation | For the architect | Status | Best algorithm, why, source | Complexity, memory | Compute |
|---|---|---|---|---|---|
| Convert to octree (LAS, LAZ, E57, PLY) | Open any scan, any size | built | Out-of-core counting sort into an octree | O(N), disk-bound, bounded RAM | CPU |
| Stream, EDL, colour modes | Look at the whole project at once | built | LOD streaming under a point budget | Bounded by tier | GPU |
| Keep E57 scan stations | Station origins orient normals and seed registration | planned (05) | Read per-scan pose from E57 headers (`e57` crate, already a dependency) [S A6] | O(scans) | CPU |
| Georeference from control points | Put the project in site or national coordinates | planned (06) | Horn/Umeyama on 3+ surveyed points, residual per point; f64 local origin, f32 render offset [S B] | O(points picked) | CPU |
| CRS tag and reprojection | Deliver in the client's EPSG | planned (06) tag, later reprojection | Store the EPSG code as metadata; reprojection through `proj` (native PROJ) or `proj4rs` (pure Rust) (verify) [S B] | O(N) on export | CPU |
| Subsample to a spacing | Unify TLS and drone density, lighten deliverables | planned (07) | Take the octree level whose spacing matches; voxel centroid only below it [S B] | O(N), free at level spacings | CPU |
| Normals | Needed by point-to-plane ICP, planes, M3C2, meshing | planned (07) | PCA of k-NN covariance at 2-3x working spacing, oriented to the scan station [S B] | O(N k log N), tile-bounded | CPU, GPU later |

### 2.2 Register

| Operation | For the architect | Status | Best algorithm, why, source | Complexity, memory | Compute |
|---|---|---|---|---|---|
| Point-pair alignment | Always-works manual fallback | planned (05) | Umeyama, optional scale, per-pair residual [S A1] | O(pairs) | CPU |
| Gravity-aware coarse alignment | Levelled TLS needs only yaw and translation | later | 4-DoF search on a top-down density raster [S A1] | O(raster) | CPU or GPU raster |
| Automatic coarse alignment | Link scans without picking | later | FPFH + RANSAC or FGR on a 2-5 cm level [S A1] | O(n k) on the sample | CPU |
| Fine alignment | Millimetre fit of overlapping scans | planned (05) | Multi-scale point-to-plane or GICP over octree levels, robust kernel, trimmed overlap [S A2] | O(n log n) per iteration on 10^5-10^6 sampled points | CPU (kiddo), GPU hash grid later |
| Multi-scan network | Register a whole campaign at once | later | Pose graph, Levenberg-Marquardt with robust edge weights (Choi et al. 2015) [S A3] | O(scans + links) | CPU |
| Drone to TLS with scale | Fuse photogrammetry with laser scans | planned (05), opt-in | 7-DoF from trimmed inliers, bounded scale, reported with sigma [S A2, A4] | as fine alignment | CPU |
| Non-rigid drone correction | Remove photogrammetric doming | later | Patch-wise rigid transforms on a 5 m grid, smoothed [S A4] | O(cells) | CPU |
| Robust global solver | Unknown scale, extreme outliers | later | TEASER++ port (MIT, no Rust binding) [S A1] | ms after matches | CPU |

Registration in one paragraph: the user links scans in a top-down view (point pairs or automatic coarse alignment), refines each link with multi-scale robust ICP that reads coarse-to-fine octree levels, then optimises the whole network as a pose graph. Links are coloured green, yellow or red from RMSE and overlap. Results are per-cloud transforms, so nothing is rewritten. The registration report (RMSE, overlap, inlier ratio, convergence chart, residual histogram, scale with sigma) is the first user of the shared operation report. Details, UI and acceptance are in [registration-design.md](registration-design.md).

### 2.3 Clean

| Operation | For the architect | Status | Best algorithm, why, source | Complexity, memory | Compute |
|---|---|---|---|---|---|
| Statistical outlier removal | Remove isolated noise | built | Mean k-NN distance z-score [S B] | O(N k), tile-bounded | CPU |
| Radius outlier removal | Remove sparse speckle | built | Neighbour count in radius | O(N k), tile-bounded | CPU |
| Small-cluster removal | Remove floating fragments | built | Voxel connected components | O(N), tile-bounded | CPU |
| Overlap thinning after registration | Merged scans double the density in overlaps | planned (07) | Keep the point from the closest station per voxel at working spacing | O(N), tile-bounded | CPU |
| Mixed-pixel (edge) filter | Remove TLS "ghost" points behind edges | later | Range-angle test per station (verify) [S B] | O(N) | CPU |
| Moving-object filter | Remove people and cars seen by one scan only | later | Visibility check across registered stations (verify) | O(N) per station pair | GPU depth maps |

### 2.4 Classify and segment

| Operation | For the architect | Status | Best algorithm, why, source | Complexity, memory | Compute |
|---|---|---|---|---|---|
| Manual classes (lasso, plane, assign) | Separate building, terrain, vegetation by hand | built | Edit layers, select-first | O(selected) | CPU + GPU highlight |
| Ground classification | Terrain models, site plans, height above ground | planned (08) | Cloth Simulation Filter: few parameters, 4.58% mean error on ISPRS (Zhang et al. 2016) [S B] | O(N) streaming + small cloth grid | CPU |
| Height above ground | Vegetation bands, building heights | planned (08) | Ground raster from CSF, then z minus interpolated ground | O(N), raster-sized | CPU or GPU |
| Vegetation | Strip trees from facades and roofs | planned (08) | Height above ground plus planarity and scatter from local PCA [S B] | O(N k) | CPU |
| Plane and primitive detection | Walls, floors, roofs, columns as BIM inputs | planned (07) | Efficient RANSAC (Schnabel et al. 2007) for planes and cylinders; region growing as the cheap path [S B] | about 1 M points/min on a selection | CPU |
| Geometric segmentation (walls, floors, roofs, openings) | First pass of Scan-to-BIM | planned (08) | Detected planes classified by normal and height band; openings as holes in wall planes (verify) [S B] | O(planes + N) | CPU |
| Learned segmentation | Fine semantic classes | later | RandLA-Net or KPConv via ONNX (verify); out of the core build [S B] | GPU, model-sized | GPU |

### 2.5 Analyse and measure

| Operation | For the architect | Status | Best algorithm, why, source | Complexity, memory | Compute |
|---|---|---|---|---|---|
| Distance measure, inspect point | Quick dimensions and attributes | built | Nearest loaded point | O(1) per pick | GPU pick |
| Polyline, area, height | Room perimeters, facade areas | planned (06) | Polyline on picks; area projected to the best-fit plane [S B] | O(picks) | CPU |
| Plane-intersection snapping | Exact corners where points are sparse | planned (07) | Intersect two or three fitted planes [S B] | O(selection) | CPU |
| Flatness and verticality | Wall plumb, floor level, slab flatness | planned (07) | PCA or RANSAC plane fit; tilt to gravity; residual distribution; straightedge method (Bosché 2014) [S B] | O(selection) | CPU |
| Cloud-to-cloud distance (C2C) | Fast deviation heatmap, registration QA | planned (07) | Nearest neighbour within a cutoff; exact on a hash grid with cell = cutoff, 27-cell scan [S A6, B] | O(N) on GPU, grid-sized memory | GPU, kiddo fallback |
| M3C2 distance | Robust, signed change with level of detection | planned (07) | Normal-oriented cylinder at scale D, d (Lague et al. 2013) on core points [S A5, B] | O(cores k) | CPU |
| Change detection between epochs | Monitoring cracks, settlement, losses | planned (09) | Stable-area ICP, then M3C2 with registration-aware level of detection [S B] | as M3C2 | CPU |
| Cloud-to-mesh distance | Scan versus design model | later | Point-to-triangle with a BVH [S B] | O(N log T) | CPU, GPU later |
| Volume | Earthworks, rubble, cavities | later | Heightfield or voxel count [S B] | O(N), raster-sized | CPU |

### 2.6 Extract and document

| Operation | For the architect | Status | Best algorithm, why, source | Complexity, memory | Compute |
|---|---|---|---|---|---|
| Sections and slices | Cut plans and sections at any height or line | planned (06) | Slab culling in the octree, project to the plane [S B] | O(points in slab) | GPU preview, CPU extract |
| Section polylines and wall outlines | Clean lines for CAD | planned (06) | RANSAC line fit on the slab's 2D points; marching squares for contours [S B] | O(slab points) | CPU |
| Orthophoto plan and elevation | Scaled images for drawings and reports | planned (06) | Orthographic render to tiles at a set GSD, level spacing at most GSD/2, world file [S B] | O(points in view), tile-sized | GPU |
| Depth and height rasters | Relief of facades, floor level maps | planned (06) | Same tiles, distance-to-plane channel | as ortho | GPU |
| Contours | Terrain and vault relief lines | planned (08) | Marching squares on the ground or height raster [S B] | O(M) | CPU |
| Edge and feature lines | Mouldings, cornices, openings | later | Plane-plane intersections, curvature (verify) [S B] | O(N k) | CPU |
| Mesh | Visual reference, 3D print, BIM context | later | Screened Poisson (Kazhdan, Hoppe 2013), trimmed by density; ball pivoting for clean TLS [S B] | linear, high memory | CPU |
| Colourise from photos | TLS without colour, better drone colour | later | Project into calibrated images, best view with a depth test (verify) [S B] | O(N images) | GPU |

### 2.7 Export

| Operation | For the architect | Status | Best algorithm, why, source | Complexity, memory | Compute |
|---|---|---|---|---|---|
| LAS/LAZ with processing report | Deliver the cleaned, classified cloud | built | LAS 1.4 PDRF 6/7, deleted layers left out | O(N), streamed | CPU |
| Scalar fields in LAS | Keep distances and deviations in the file | planned (07) | LAS extra bytes | O(N) | CPU |
| E57 with stations | Hand registered scans to ReCap, Cyclone, SCENE | planned (09) | `e57` crate writer, one scan per cloud with its pose [S A6, B] | O(N), streamed | CPU |
| PLY, XYZ/PTS | CloudCompare, MeshLab, scripts | planned (09) | Plain writers | O(N) | CPU |
| DXF section lines | Sections and outlines in AutoCAD, Revit | planned (06) | Minimal DXF R12 writer (LINE, LWPOLYLINE, layers) | O(lines) | CPU |
| PNG + world file, GeoTIFF | Orthos in CAD and GIS | planned (06) PNG, later GeoTIFF | `image` (already a dependency) plus a .pgw sidecar | O(M) | CPU |
| RCP/RCS, IFC point clouds | Autodesk and BIM natives | not planned | Proprietary SDK; IFC 4.3 stores no dense clouds [S B]. E57 and LAS cover these users | | |

## 3. UX and UI

### 3.1 Shared pieces

Every operation family reuses five pieces. The first one ships with registration; the rest arrive with the round that first needs them.

- **Operation report (round 05).** One record per run: operation, version, inputs (cloud names, point counts, octree identity), parameters, algorithm with citation, per-phase timings, metrics, charts and data tables. "Export report…" writes a folder: `report.md`, chart images, and one CSV per table. The record lives in the scene file so a saved scene can re-export it. Registration defines the format [registration-design.md]; later operations only add their own metrics, charts and tables. The existing LAS processing report stays as is and links the operation reports that touched the exported clouds.
- **Results tab (round 06).** A third left-panel tab next to Scene and Measures, with a count badge. One row per run: icon, "#4 C2C · Scan 3 to Scan 1", key metric in mono ("RMS 3.1 mm"). Right-click: Show chart, Colour by this, Export report…, Remove. Selecting a row frames its region and highlights its output.
- **Chart window (round 05).** A non-modal window like the filter dialog: histogram, convergence curve or profile, with axis units and the cutoff marked. Charts are drawn by the same code that writes the report images, so the screen and the file never disagree.
- **Scalar colour mode (round 07).** The Display popover gains "Scalar" with a field chooser (C2C, M3C2, height above ground, deviation from plane), a diverging ramp centred on zero, clamp fields and an inline histogram. Points beyond the clamp or without a value draw grey. The legend shows units and the level of detection when the field has one.
- **Job row and preview.** Each job shows in the Activity popover. When an operation has parameters, it previews on the loaded level of detail first (badge "Preview · coarse") and runs the full pass on the primary button.

Placement follows the one-command-one-menu rule [DS §7]. New items:

| Where | Items |
|---|---|
| Tool rail, last group | Register (R), Section (S) |
| Filters menu | Ground (cloth simulation)…, Height above ground…, Vegetation… (all produce a pending selection) |
| New Analyse menu, after Filters | Cloud-to-cloud distance…, M3C2 distance…, Flatness and verticality (acts on the selection), Detect planes…, Compare epochs… |
| File menu | Export orthophoto…, Export section…, Export E57…, Export report… (for the selected Results row) |
| Edit menu | Georeference… |
| Measure tool options bar | Mode: Distance, Polyline, Area, Height; Snap to: Nearest point, Plane, Plane intersection |

Each addition is a design-system change and goes through the divergence log before it is built [DS "How to change this file"].

### 3.2 Sections and slices

```
Rail: Section (S)
Options bar: [Horizontal | Vertical | Free]  Height 3.200 m  Thickness 0.05 m
             Step 0.50 m  [ ] Series  Show: (Slab only | Slab + context dimmed)
Canvas:      click a point (horizontal: sets the height)
             or two clicks (vertical: the section line), arrow on the view side.
             The slab draws in PENDING; points outside dim, as the clip box does.
             Drag the slab handle to move it; the height or offset label follows.
Inspector:   Section #2 · horizontal at 3.200 m · 0.05 m · 1,204,330 points
             [Look along section]  [Fit lines]  [Export section…]
```

"Look along section" switches to an orthographic camera facing the plane, like the Top view, so the section reads as a drawing. "Fit lines" runs RANSAC lines on the slab and draws them in `GUIDE`; the user deletes stray lines with a click before export. "Series" makes a stack of sections at the step, one row each in Results. Export section writes DXF (points as a layer, fitted lines and polylines as separate layers), an optional PNG at a set scale, and the report: slab definition, point count, fitted line list with residuals as CSV, and a chart of line-fit residuals.

### 3.3 Orthophoto plan and elevation export

```
File > Export orthophoto…   (dialog, 420 wide)
  View:        (Top plan | Current section plane | Elevation from two picks)
  Area:        (Clip box | Current view | Selection bounds)    24.10 x 17.80 m
  Resolution:  [ 2 ] mm/px   ->  12,050 x 8,900 px · 1 file · about 320 MB
  Channels:    [x] Colour (RGB | Intensity | Class)  [ ] Depth from plane  [ ] EDL shading
  Gaps:        Fill holes up to [ 3 ] px
  Output:      [x] PNG + world file  [ ] Split into tiles of 8192 px
  Folder:      D:\survey\orthos   Choose…
  Note: points are read at the level whose spacing is 1 mm or finer.
  Footer:      Cancel   Export orthophoto
```

The preview is the viewport itself: when the dialog is open the camera switches to the chosen orthographic view, and the export frame draws in `SKY`. The job renders tile by tile on the GPU, so memory is set by the tile, not the image. The report records view, plane, GSD, level used, point count and coverage: a chart of the share of pixels with data, plus a coverage mask image, so gaps are visible rather than hidden by hole filling.

### 3.4 Cloud-to-cloud distance and deviation heatmap

```
Analyse > Cloud-to-cloud distance…   (non-modal, like the filter dialog)
  Compared:   Scan 3 (moving)   Reference: Scan 1          [swap]
  Method:     (Nearest point C2C | M3C2)
  Cutoff:     [ 0.10 ] m   points beyond it get no value
  M3C2 only:  Normal scale D [ 0.20 ] m  Cylinder d [ 0.10 ] m  Core spacing [ 0.05 ] m
  Applies to: (Visible part | Whole cloud | Selection)
  Footer:     Result becomes a scalar field   Cancel   Compute distances
```

"Visible part" computes in about a second on the loaded level and is the preview. "Whole cloud" runs the full job. When it finishes, the moving cloud switches to Scalar colour mode with a diverging ramp and the chart window opens with the signed histogram, mean, median, RMS, the 95th percentile and the share of points within a tolerance band the user sets. Dragging the clamp handles on the histogram changes the ramp live. The report holds the histogram image, a CSV of bins, the summary statistics, and for M3C2 the level of detection and the share of significant change. Registration reuses this view for its residuals.

### 3.5 Plane detection, flatness and verticality

```
Select first: lasso a wall, or Analyse > Detect planes… to find them.
Analyse > Detect planes…   min area [ 1.0 ] m²   max distance [ 0.01 ] m   normal tol [ 10 ]°
  -> planes listed in Results, each drawn as an outline in GUIDE; click one to select its points.
Analyse > Flatness and verticality (on the pending selection)
Inspector: Plane fit · 412,880 points
  Tilt from vertical  0.42°  (24 mm over 3.2 m)   lean direction N 32° E
  Flatness            RMS 2.8 mm · p95 6.1 mm · max 14.0 mm
  Straightedge 2 m    worst gap 7 mm (sample count 1,240)
  [Colour by deviation]  [Export report…]
```

Colour by deviation writes a scalar field "distance to plane" and turns on Scalar mode, so bulges and bellying show as a heatmap on the wall itself. The chart window shows the deviation histogram and a profile along the wall's height. Tolerance classes (for example a national flatness standard) are an owner decision; until then the report gives raw numbers only.

### 3.6 Ground and vegetation classification

```
Filters > Ground (cloth simulation)…   (non-modal)
  Terrain:     (Flat | Gentle slope | Steep)   sets cloth rigidness
  Cloth cell   [ 0.50 ] m   Max distance to cloth [ 0.20 ] m   [ ] Slope post-processing
  Applies to:  (Visible clouds | Current selection)
  Footer:      Result becomes a pending selection   Cancel   Find ground
Filters > Height above ground…
  Range [ 0.5 ] to [ 2.0 ] m above ground        (needs a ground result first)
Filters > Vegetation…
  Height above ground over [ 0.3 ] m · scatter over [ 0.4 ] · not planar
```

Each result is a pending selection, so the user checks it, adds or subtracts with the lasso, and presses Enter to assign "2 Ground", "3 Low vegetation" and so on, with the existing undo and edit layers. The ground run also keeps its terrain raster, which feeds height above ground, contours and the plan ortho's depth channel. Its report shows the cloth parameters, the share of points per class and a chart of residuals to the cloth.

## 4. Performance test plan

### 4.1 Reference setup

- Dataset: the 2B+ acceptance project (`synthetic-2b-multi.octree` until the owner names a real 2B+ survey, which should replace it).
- Machine: the RTX 4050 laptop on mains power, release build, High tier. The owner records its CPU, RAM and disk once in `docs/round-05-acceptance/environment.txt`; targets below assume 8+ cores, 16+ GB RAM and an NVMe disk.
- Never measure in a debug build, over Remote Desktop, or on WARP (filter notes, finding 5; round 02 acceptance).

### 4.2 Targets that bind every operation

| Metric | Target |
|---|---|
| Frame time while a job runs | Orbit p95 at most 33.3 ms, same as the viewer acceptance, with the job at full speed |
| Cancel latency | At most 500 ms from click to the job row closing |
| Latency to first preview | At most 1 s on the loaded level of detail |
| Peak memory | RSS at most idle RSS plus the tier's CPU cache budget plus the declared output size, plus 10% |
| Progress | First progress update within 2 s, estimate within 10 s, no pre-pass that reads the cloud only to count |

### 4.3 Targets per operation

Throughput is points processed per second, end to end, on the full 2B+ project unless stated.

| Operation | Throughput | First preview | Peak memory beyond budget | Accuracy check |
|---|---|---|---|---|
| Registration, one link | ICP under 5 s per link on sampled levels | under 1 s (coarse level) | under 1 GB per link | Recovers a known transform to under 1 mm and 0.01° on synthetic pairs |
| Registration, network of 100 scans | Pose graph under 2 s | instant | negligible | Loop closure residual reported, no drift on a synthetic ring |
| SOR, ROR, small clusters (baseline today) | at least 10 M pts/s (2B in under 4 min) | 1 s on visible part | tile-bounded | Existing tests |
| Normals | at least 5 M pts/s | 1 s | tile-bounded | Angle error under 2° on synthetic planes and cylinders |
| C2C, GPU | at least 50 M pts/s | 1 s | grid under 1 GB | Equals CPU kiddo result exactly within the cutoff |
| M3C2 | at least 200 k core points/s | 2 s | tile-bounded | Matches py4dgeo on a shared fixture within 0.1 mm |
| Plane detection | 10 M point selection in under 30 s | 2 s | selection-sized | Finds every synthetic wall at over 1 m², normals within 0.5° |
| Flatness and verticality | 10 M point selection in under 2 s | instant | selection-sized | Recovers a known tilt to 0.01° and known RMS within 5% |
| Ground (CSF) | at least 30 M pts/s (2B in about 1 min) | 1 s | raster-sized | Total error under 5% on synthetic terrain with buildings and trees |
| Section, one slab | 2 s to full detail for a 5 cm slab across the project | 200 ms | slab-sized | Every point within the slab, none outside (exact test) |
| Orthophoto | at least 30 M pts/s into tiles; 150 Mpx facade under 3 min | the viewport | one tile plus one image row | Pixel positions within 0.5 px of projected points |
| LAS export | at least 20 M pts/s uncompressed, 5 M pts/s LAZ | n/a | streamed | Round trip equality (exists) |

These are starting targets. Round 05 measures the first real numbers on the laptop and the owner either confirms them or resets them once, in that round's acceptance record.

### 4.4 How to measure

- **Extend the acceptance harness.** Add `--job <recipe.json>` next to `--acceptance-report`. The recipe names the operation and its parameters. The app opens the octree, starts the 60 s orbit, starts the job 5 s in, and keeps orbiting until the job ends. The JSON report gains a `job` section: phase timings, points processed, throughput, first-preview latency, cancel latency (a second recipe cancels at 50%), peak RSS and GPU bytes, and the frame samples split into before and during the job. The same `failures` list applies the targets above. This one harness measures what the user feels.
- **Phase timing in the core.** Each job logs its parameters, phase durations, points read and hit counts (filter notes, "instrumentation to add first"). The operation report reuses the same numbers, so every exported report is also a benchmark record.
- **criterion benches on fixtures.** `crates/cirrus-core/benches/` already holds convert, hierarchy and read_node benches. Add one bench per algorithm (normals, kNN, ICP iteration, C2C, M3C2, CSF, RANSAC, slab extraction) on fixed fixtures of 1 M and 10 M points.
- **Synthetic generators.** Extend `convert/test_support.rs` with an architectural scene generator: rooms with walls of known tilt and flatness, floors, columns as cylinders, terrain with trees as noise blobs, and pairs of scans with a known rigid or similarity transform, partial overlap and noise. Ground truth makes every accuracy check above exact, and the generator can write any size up to 2B for scaling runs.

### 4.5 Regression gate policy

- **CI (GitHub runners, no GPU).** Unchanged gate: fmt, clippy, tests. Correctness and accuracy tests run on small synthetic fixtures. Benches compile (`cargo bench --no-run`) but timings are not gated, because shared runners are too noisy.
- **Local GPU run (the laptop), once per round close.** Run each operation's recipe on the 2B+ project and the criterion suite with `--save-baseline round-NN`, and store the JSON reports in `docs/round-NN-acceptance/`. A round does not close if any target fails or if, against the previous round, p95 frame time rises more than 10%, a throughput falls more than 15%, or peak RSS rises more than 10%. A justified regression is recorded in the acceptance record with the owner's decision.
- **Ignored tests.** GPU and 2B-scale tests stay `#[ignore]`d and run with `cargo test --workspace -- --ignored` on the laptop, as today.

## 5. Implementation list and plan

Order of rounds, one spec and plans per round as AGENTS.md requires. Sizes: S under a week of plans, M two or three plans, L four or more. New crates are flagged; versions and licences are checked on crates.io before adoption [S A6].

| Round | Scope | Depends on | New crates | Size |
|---|---|---|---|---|
| 05 (done) | **Registration** per [registration-design.md](registration-design.md). Also: the shared operation report, chart window, job phase timing, `--job` harness, synthetic scene generator, and the filter-performance fixes (no counting pre-pass, threads from the memory probe, decoded-node cache, density-based default spacing) as a first small plan, because registration reads the same nodes | rounds 02-04 | `egui_plot` (flagged) for charts; no linear-algebra or k-d tree crate, per the registration design | L |
| 06 | **Extract and document**: Section tool and series, line fitting, DXF and PNG section export, orthophoto export with world file, polyline/area/height measures, Results tab, georeference from control points and EPSG tag | 05 (report, Results, point-pair solver reused for control points) | none (DXF R12 and world files are hand-written) | L |
| 07 | **Analyse**: normals pass, scalar-field layer and Scalar colour mode, C2C on GPU hash grid with CPU fallback, M3C2, plane detection, flatness and verticality, plane-intersection snapping, overlap thinning, LAS extra bytes | 05 (kiddo, nalgebra), 06 (Results) | none | L |
| 08 | **Classify**: CSF ground, height above ground, vegetation, contours, geometric segmentation of walls, floors and roofs | 07 (normals, planes) | none | M |
| 09 | **Monitor and interchange**: compare epochs (stable-area ICP and M3C2 with level of detection), E57 export with stations, PLY and XYZ export | 05, 07 | none (`e57` already present) | M |
| 10 and later | On demand: meshing, cloud-to-mesh, volume, non-rigid drone correction, TEASER++ port, colourisation from photos, edge lines, mixed-pixel and moving-object filters, GeoTIFF, CRS reprojection, learned segmentation | 07, 08 | possibly `proj`, `ort`, mesh code | L each |

Why this order:

- **05 first** because every later step assumes a registered project, and because it builds the report, job instrumentation and harness that every later round reuses.
- **06 before 07** because sections, plans and elevations are the deliverables architects produce every week, and they need nothing beyond the octree and the clip slab. They also put the Results tab in place early.
- **07 before 08 and 09** because normals, planes and the scalar-field layer are the building blocks of classification, segmentation and change detection.
- **10 is demand-driven**: each item has a heavy dependency or an open research question (meshing quality, non-rigid fits, ML runtimes) and none blocks the core workflow; E57 and LAS export already hand data to tools that mesh.

**Update, December 2026:** round 07 became the quality render, looks and camera path ([render-and-camera-path.md](../round-07/render-and-camera-path.md)), which also delivers the normals pass in the converter. Analyse moves to round 08, classify to 09, and monitor and interchange to 10.

A release readiness plan (licence, updater, release workflow, wider GPU testing) can be inserted between any two rounds; it is not tied to an operation.

### 5.1 Decisions for the owner

1. **Licence before the first public release.** The README still says TBD. Free code signing through SignPath needs an OSI licence. The choice also fixes which code can be reused: AGPL crates such as `rigidity` are out for a permissive licence [S A6], while MIT sources (TEASER++, FGR, PoissonRecon) can be ported either way.
2. **In-app updater.** Planned earlier (`self_update` from GitHub Releases) but not built; the Help menu already shows "Check for updates…". Decide whether it ships in the release readiness plan, before the first public release.
3. **Georeferencing CRS library.** Round 06 stores an EPSG code only, with no new dependency. Reprojection needs either `proj` (complete, but a native PROJ build on Windows) or `proj4rs` (pure Rust, narrower coverage, verify). Decide whether reprojection is needed at all, since surveyors usually deliver in the control network's own CRS.
4. **Round order 06 versus 07.** This roadmap puts sections and orthos before analysis. Swap if deviation analysis matters more to the first users than drawings.
5. **Flatness tolerance standard.** The survey did not confirm FF/FL or ACI 117 formulas [S B, caveats]. Name the standard the reports should grade against (for example a national flatness standard used by the target users), or keep raw numbers only.
6. **Meshing route (round 10).** Port Screened Poisson to Rust, call it through FFI, or leave meshing to CloudCompare and MeshLab via export.
7. **Learned methods.** Keep machine learning (learned registration, semantic segmentation) out of the core build, or allow an optional ONNX runtime (`ort`) feature later.
8. **Acceptance data.** Confirm a real 2B+ survey to replace the synthetic one, and record the laptop's CPU, RAM and disk so the targets in section 4 can be confirmed or reset in round 05.
