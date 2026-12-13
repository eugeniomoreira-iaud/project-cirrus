# Round 03 — Non-destructive cleaning, classes and LAS export

**Status:** implemented by round 03 plans 01, 02, 04 and 05; plan 03 amended it (updated 2026-12-13). Approved by the user (2026-12-10).

## 1. Intent

Heritage professionals clean scans before modeling: they remove vegetation and
noise, then export LAS into a modeling tool. Cirrus must let them do this on
the full-resolution cloud (30 M to 2B+ points) while the viewer only ever holds
a capped subset, and without ever modifying the source data.

Success: a user opens a scan, removes vegetation with the lasso and plane
tools, removes noise with documented filters, checks what each step removed,
and exports a LAS file that the modeling tool opens with no trees, no stray
points and nothing missing. Every automated step names its algorithm and the
papers behind it.

## 2. Goals

1. **Classes.** Every selection tool assigns points to a class. Classes have a
   name, a colour, a visibility toggle and an include-in-export toggle.
2. **Deletion is a class.** Deleting assigns points to a deletion class that
   names the process that deleted them (section 5).
3. **Selection tools:** screen lasso through all depths; plane from 3 clicked
   points with a distance tolerance.
4. **Noise filters:** Statistical Outlier Removal, Radius Outlier Removal and
   small-cluster removal, run on the full resolution in the background, with a
   red preview before the result is applied.
5. **Declared science (MeshLab-style).** Each filter shows a description,
   parameter help and full citations in its dialog and in Help → Filters.
6. **Non-destructive edit layers.** Edits are stored beside the scene; the
   source octree and source files are never written.
7. **LAS export** of the full resolution with class codes, plus a processing
   report.
8. **Keep source classification.** The converter carries the source LAS
   classification into the octree.

## 3. Non-goals

- Automatic vegetation classification (a later round).
- Registration (the round after this one, per the roadmap).
- Local-plane-distance noise filters: they round off carved detail.
- Scan-geometry filters such as ScOR: they need per-scan origins the octree
  does not keep.
- Export formats other than LAS/LAZ.
- Python scripting, meshing, normals.

## 4. Anti-goals

- Any edit that silently changes or loses source points.
- A filter whose result differs between the preview, the viewer and the
  export.
- A filter that runs on the loaded level of detail instead of the full
  resolution (coarse levels are sparse by design, so density-based filters
  would judge them wrongly).
- Undo that takes minutes.

## 5. Classes

### 5.1 Class table

The scene holds one class table shared by all clouds.

- **Standard classes,** ASPRS LAS 1.4 codes: 1 Unclassified, 2 Ground,
  3 Low Vegetation, 4 Medium Vegetation, 5 High Vegetation, 6 Building,
  7 Low Noise, 18 High Noise, always present. Points with no source
  classification have code 0 (Created, never classified); they display under
  Unclassified and export as 0.
- **Source classes** (decided while writing): any other code found in a
  source is registered automatically when the cloud opens, named from the
  LAS 1.4 R15 table for codes 0–22 and `Class N` otherwise. A source code
  in 64–255 becomes a class with that code.
- **User classes,** created from the class panel with a name and a colour,
  take the lowest free code in 64–255.
- **Deletion classes** (below).

Each class has: table index (`u16` in the scene, separate from the LAS code;
the GPU carries it as a `u32`, see 7.4), LAS code
(none for deletion classes), name, colour (RGB), visible (bool), export
(bool). Standard and source classes default to visible and exported. The
table holds at most 65,535 entries; a deletion class whose layer is undone
and discarded on save is removed from the table.

### 5.2 Deletion classes

Every deleting edit creates its own deletion class entry. The entry name
records the process and its parameters, for example
`Deleted — SOR #2 (k = 8, n = 2.0)` or `Deleted — Lasso #5`. Each defaults to
hidden and not exported, and has its own visibility toggle so the user can
show exactly what one process removed.

Deletion classes are entries in the scene's class table, not LAS codes. A
deletion class's own export toggle is the only control (there is no separate
master switch in the export dialog, which lists the same toggles). Deleted
points that are exported carry the LAS **withheld** flag and the class code
the point would have with every deletion layer removed from the stack.

### 5.3 Display

A new **Classification** colour mode joins RGB, Intensity, Elevation and
Uniform and paints each point with its class colour. Visibility applies in
every colour mode. Toggling visibility or colour must not reload or re-upload
point data: the shader reads class colour and visibility from a small lookup
table.

## 6. Tools

**Tools act only on visible points (user decision).** A lasso, plane or
filter considers only points whose effective class is visible at the moment
the edit is created and not clipped by the clip box; hidden and deleted
points are never selected, and filters do not count them as neighbours. The
layer records the class visibility it ran with. Layers keep their stored
members as computed: undoing an earlier layer does not re-run later ones,
and the processing report lists layers in order so this dependency is
documented.

All tools act on the selected cloud(s) and respect the clip box: points the
clip box hides are not selected. Each tool produces one edit (section 7) that
assigns its member points to a target class chosen in the tool panel, or to a
new deletion class when the user presses Delete.

Tools and filters run per cloud, in that cloud's local coordinates; a filter
over several selected clouds produces one layer per cloud and never takes
neighbours from another cloud. SOR statistics are per cloud.

### 6.1 Lasso

The user draws a closed polygon on screen. Members are all points of the
cloud, at every octree depth, whose projection with the camera at the time of
drawing falls inside the polygon, through the full depth. Depth is limited by
the clip box, as in CloudCompare. The edit stores the polygon and the full
view-projection matrix so the result can be recomputed at full resolution.

### 6.2 Plane (3 points)

The user clicks three points on the cloud (picking from Round 02). Cirrus
builds the plane through them and selects every point within ± tolerance of
it (the slab). The plane is unbounded; the clip box bounds it. Tolerance is a
numeric field in scene units with a live slab preview. Collinear picks are
rejected with a message.

### 6.3 Noise filters

Each filter runs in the background on the full resolution. When it finishes,
its hits show in red over the cloud; the user then applies them (to a
deletion class or a chosen class) or discards them. Parameters can be changed
and the filter rerun before applying.

Neighbour searches run node by node with a margin: each octree node is
processed together with the points of neighbouring nodes within the search
radius (or within the distance needed for k neighbours), so results equal a
whole-cloud search while memory stays bounded.

| Filter | Rule | Parameters (defaults are the builder's call) |
| --- | --- | --- |
| Statistical Outlier Removal | For each point, mean distance to its k nearest neighbours; remove points whose mean exceeds the global mean + n·σ of all means | k, n |
| Radius Outlier Removal | Remove points with fewer than N neighbours within radius r | r, N |
| Small-cluster removal | Build connected components of occupied voxels of size v (26-connectivity); remove components with fewer than M points | v, M |

SOR needs two passes: one to compute every point's mean distance and the
global statistics, one to mark points.

### 6.4 Declared science

Each filter is described by a static record:

- name, one-paragraph plain description, what it removes and what it misses;
- per-parameter help text and units;
- citations: authors, title, venue, year, DOI or URL.

The filter dialog shows the description and citations; Help → Filters lists
every filter. The same records feed the processing report (section 9).

Initial citations (the builder must verify each DOI before release):

- SOR: R. B. Rusu, Z. C. Marton, N. Blodow, M. Dolha, M. Beetz, "Towards 3D
  Point Cloud Based Object Maps for Household Environments", *Robotics and
  Autonomous Systems* 56(11), 2008, doi:10.1016/j.robot.2008.08.005.
- ROR: R. B. Rusu, S. Cousins, "3D is here: Point Cloud Library (PCL)",
  IEEE ICRA 2011, doi:10.1109/ICRA.2011.5980567.
- Small-cluster removal: M. Ester, H.-P. Kriegel, J. Sander, X. Xu, "A
  Density-Based Algorithm for Discovering Clusters in Large Spatial Databases
  with Noise", KDD 1996, pp. 226–231; and R. B. Rusu, "Semantic 3D Object Maps
  for Everyday Manipulation in Human Living Environments", PhD thesis, TU
  München, 2009 (Euclidean cluster extraction).

## 7. Edit layers (chosen approach)

### 7.1 Approaches considered

- **A. Edit layers on disk (chosen by the user).** Each edit stores its member
  points as sparse lists per node. The viewer and the export merge layers the
  same way. Undo drops a layer. Disk use grows with edited points, not cloud
  size.
- B. Replay geometry live: lasso and plane tested per point in the shader,
  filters cached. Rejected: two code paths (GPU and export) must agree point
  for point, and camera-space lassos become fragile at full resolution.
- C. Copy-on-write octree per edit. Rejected: gigabytes per edit at 2B points
  and slow undo, against the non-destructive goal.

### 7.2 Point identity

A point is identified by `(cloud, node name, index within node)`, where the
node name is the octree path (`r0716…`). `NodeId` values from the reader are
assigned in lazy-expansion order and are not stable across sessions, so they
must not be stored. Octrees are immutable after conversion, so the key is
stable for one octree. Each point lives in exactly
one node, so the union of all nodes is the full resolution.

### 7.3 Layer format

Each edit is one layer: `{ id, kind, parameters, target class, members }`.
Members are stored per node as sorted `u32` index lists (or a bitmap when
denser than a threshold; builder's call). Layers live in a folder next to the
scene file (`<scene>.cirrus-edits/`), one file per layer, written through a
temporary file and renamed. The scene file lists layers in order and records
each source's identity; a layer whose source identity no longer matches is
reported and disabled, never applied to the wrong data.

Layers are tied to one octree. Reconverting a source produces a new octree,
and its existing layers are disabled with a warning. Cirrus offers the
reconversion of section 8 only for clouds with no layers, or warns that
the reconversion will disable them. Source identity is the existing Round 02
`SourceIdentity` of the octree.

### 7.4 Merge rule

For each point, the effective class is the target class of the **last** layer
in the stack that contains it; if none does, the source classification. The
viewer computes this per loaded node into a class index per point and
uploads it as an extra vertex attribute.

Every point of every loaded node always carries its class index on the GPU,
even with no edits, so class display needs no layout switch. The GPU carries
the index as a 4-byte `u32` per point (counted in the GPU budget). In plan 01
it is the raw LAS code: indices 0-255 are LAS codes, and indices of 256 and
above are reserved for deletion classes.

### 7.5 Progress

Edits run as background jobs, one at a time in a queue. A lasso or plane
edit is applied at once to the loaded nodes and fills in the rest of the
cloud in the background; a filter shows its preview only when complete.
Saving during a job stores the layer as incomplete; on reopen the job
resumes. Export waits for queued jobs. Cancelling a job discards its layer.

### 7.6 Undo

Adding a layer is one undo step on the Round 02 undo stack. Undo removes the
layer from the stack (the layer file stays until the scene is saved, so redo
is instant) and recomputes only the loaded nodes the layer touched.

### 7.7 Transforms

Members are computed in the cloud's local coordinates. Lasso and plane
geometry is transformed into local space when the edit is created, so moving
a cloud later does not change which points an edit selected.

## 8. Converter change

The converter keeps the source LAS classification as an octree attribute
(`classification`, `uint8`). E57 and PLY sources have no classification;
when merged with a source that has one, their points get 0. A pure E57 or PLY
conversion has no classification attribute and displays as 0.
Octrees converted before Round 03 have no classification attribute and are
treated as all 0; Cirrus offers to reconvert but does not require it. The
metadata version stays "2.0": Potree 2.0 already allows a `classification`
attribute, so its presence is the signal.

## 9. LAS export

- Output: LAS 1.4, point format 7 (RGB) or 6 (no RGB), optionally LAZ.
  The `las` crate already in `cirrus-core` writes both.
- Scope: one file per cloud, or merged (user's choice in the dialog).
- Contents: every point at full resolution whose effective class has export
  on, with the cloud transform applied, the effective class code, RGB and
  intensity. Deleted points are excluded unless the user includes them, in
  which case they carry the withheld flag (section 5.2).
- Coordinates: scale and offset chosen to preserve the source precision; the
  builder documents the rule.
- Export runs in the background with progress and cancel, streaming node by
  node with bounded memory.
- **Processing report:** a Markdown file next to each export listing source
  files and identities, the edit stack in order (kind, parameters, target
  class, point counts) and the citations of every filter used.

## 10. Scene file

Scene format version 2 adds the class table and the ordered layer list.
Version 1 scenes open unchanged (no layers, default class table). Version 2
scenes are refused by older builds with a clear message.

## 11. Constraints

- Full-resolution work runs off the UI thread with progress, cancel and
  bounded memory, sized for 2B+ point projects. Budget (decided while
  writing): edit jobs use at most 2 GiB beyond the tier's caches, spilling to
  disk beyond that. Layer members switch from index lists to a per-node
  bitmap when that is smaller.
- Toggling class visibility or colour costs no reload.
- Filters are deterministic: the same parameters on the same source give the
  same members in the preview, the viewer and the export.
- Gate per AGENTS.md; GPU and fixture tests stay `#[ignore]`d.

## 12. Left to the builder

- Filter parameter defaults and limits.
- Neighbour-search structure inside a node (k-d tree, voxel hash).
- Exact UI layout of the class panel and tool panels, following the Round 02
  redesign.
- LAS scale/offset rule.
