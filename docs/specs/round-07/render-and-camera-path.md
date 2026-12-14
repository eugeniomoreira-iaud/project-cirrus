# Quality render, looks and camera path

Owner-agreed design (December 2026). Cirrus gains a render mode that turns
the live, decimated view into presentation images, a set of looks the owner
controls parameter by parameter and saves as presets, and saved views
joined into a keyframed camera path that renders to an image sequence and a
video.

This round replaces the roadmap's round 07 ("analyse"), which moves to round
08; classify and monitor move to 09 and 10. The analyse round's normals pass
is delivered here, in the converter.

## 1. Why

The owner wants images and fly-throughs good enough to present, of the kind
the owner has so far only made with Blender Cycles. Two looks matter most:

- **Solid**: surfaces with light, cast shadows and edge lines, on a dark or a
  white background.
- **See-through**: points so light that walls become translucent and the
  interior shows through, like an architectural X-ray.

Every parameter of the look must be under the owner's control, with smart
built-in presets and the owner's own saved presets.

## 2. Evidence: the spike

A throwaway renderer (December 2026) rendered `TEXTURIZADO_01.octree` (19 M
points, SLAM scan of a church) at 3840 × 2160 on the dev Mac (Apple M5). The
source is kept for reference only, not built: [spike/hq-spike.rs](spike/hq-spike.rs).
Its shaders are a working starting point for plans 01 and 03.

| Image | What it shows |
|---|---|
| [a-live-today.jpg](img/a-live-today.jpg) | Today's live renderer at 4K: 2 M points, adaptive point size. Blobby discs, dark speckle. |
| [b-daylight.jpg](img/b-daylight.jpg) | 32 jittered samples, all points at 1.2 px, PCA normals, sun light, soft shadows, ambient occlusion, filmic tone map. |
| [c-illustration.jpg](img/c-illustration.jpg) | The same plus edge lines on a white background. |
| [d-xray-dark.jpg](img/d-xray-dark.jpg) | See-through, lit, on dark. |
| [e-xray-white.jpg](img/e-xray-white.jpg) | See-through on white. |

What it measured and taught:

- **Accumulating jittered samples beats supersampling.** Rendering at 4× size
  and downscaling needs a 15360 × 8640 target (past the 8192 limit of many
  GPUs) and still showed blobs, because adaptive point size grows points to
  the octree spacing. Drawing the image 16 to 64 times at output size, each
  with a sub-pixel camera offset, and averaging gives clean edges, exact
  partial coverage for points smaller than a pixel, and no texture limit.
  Depth of field and soft shadows come from the same loop.
- **Point size sets the look.** Fixed points of 0.25 to 0.5 output pixels
  give the see-through look by themselves; 1 to 2 px give closed surfaces.
  Adaptive point size must be off in renders.
- **Normals and lighting are the biggest gain for solid surfaces.** PCA over
  16 neighbours took 6 s for 19 M points in memory (kd-tree 0.8 s).
- **Classic EDL fails at high strength** on accumulated renders: small holes
  and scan noise read as depth steps and dirty the walls. Edge lines that
  ignore small holes and draw only real depth steps and silhouettes worked
  (§5.6).
- **Ambient occlusion is subtle** next to shadows; it mostly darkens corners.
- **Cost on the M5 at 4K:** 90 to 200 ms per sample, so 32 samples take 4 to
  7 s. Loading all 19 M points at 4× detail took 40 to 70 s through the
  streaming engine.
- **Blended and paraboloid splats are not needed** at these point sizes:
  accumulation already blends sub-pixel points, and see-through mode blends
  by design.

## 3. Goals, non-goals, anti-goals

Goals:

- Still render to PNG from the current view, with the look applied.
- Looks: every parameter in §5 editable, previewed in the viewport, saved
  with the scene, and saved as named presets per user.
- Smart built-in presets that adapt to the scene (§6).
- Views (camera plus full view state plus look) and one path through them,
  with everything that has a value interpolated and on/off changes faded.
- Path output: a PNG sequence, plus an MP4 when `ffmpeg` is on `PATH`.
- Normals estimated by PCA in the converter.
- Works on Windows and macOS, with or without a discrete GPU.

Non-goals:

- Pull-push hole filling (the owner does not want it).
- Global illumination, reflections, path tracing.
- Blended or paraboloid splats (§2).
- Tiled renders larger than the GPU texture limit (print sizes). A later
  round can add tiles if prints are needed.
- More than one path per scene; thumbnails of views; a built-in video
  encoder; EXR or 16-bit output.
- Overlays in renders (measures, clip box outlines, handles, view cube).
- Animating cloud transforms. Applying a view never moves a cloud.

Anti-goals (failure even if it works):

- A render that captures a frame before the requested detail has loaded.
- A path that flickers: shadows, edges or fades that change between frames
  when nothing in the scene moved.
- Sizing defaults, memory or limits to the dev Mac. An integrated GPU with an
  8192 texture limit and about 2 GB of shared memory must render 1080p and
  4K stills and paths without device loss, only slower.
- Slowing the live view when the Render tool is not open.

## 4. Render engine

### 4.1 One engine, one job at a time

The live `ViewerEngine` renders the job (owner's choice). Nodes already
loaded are reused, so GPU memory is spent once. While a still or a path
renders, the viewport shows a progress dialog and does not respond; Cancel
stops the job at the next sample.

### 4.2 Detail and the selection-complete signal

- The job sets the view at output size with a **detail** factor `k` (1 to
  4): node selection behaves as if the image were `k` times taller, so it
  picks finer levels. The point budget still stops selection.
- The draw cap is off during a job (`set_draw_cap(u64::MAX)`), and adaptive
  point size is off.
- The engine gains an explicit `selection_complete()` (name is the
  builder's): true when the published selection belongs to the current view
  revision and every selected node is decoded and resident on the GPU.
- If the GPU byte budget cannot hold the selection, the engine reports
  **budget-limited** instead of waiting forever. The job then renders with
  what is resident and records "detail limited by GPU memory" in the job
  report and the status line.
- Each still and each path frame waits for `selection_complete()` or
  budget-limited, with a timeout (default 120 s, a setting). A timeout renders
  anyway and is recorded per frame.
- The job's point budget may exceed the live budget. The Look panel shows an
  estimate of GPU memory (points × bytes per point plus render targets) and
  caps the budget to what the device's budget allows (`performance.rs`
  tiers and `gpu_memory.rs`).

### 4.3 The sample loop

For each image (a still or one path frame):

1. For sample `s` of `N`: a camera offset inside the pixel (Halton 2, 3), a
   lens offset on the aperture disk when depth of field is on, and a sun
   direction offset inside the sun's angular size when shadows are soft.
2. **Solid mode**:
   - shadow pass: points into a depth map from the sun;
   - G-buffer pass: points drawn once into colour, normal and linear depth
     targets, depth-tested;
   - shading pass (full screen): lighting, shadows, ambient occlusion, EDL,
     edge lines and fog, added into the accumulation target with weight
     `1/N`.
3. **See-through mode**: points drawn without depth test with additive
   blending, accumulating `Σα·colour` and `Σα`; a resolve pass composites
   `colour/Σα · (1 − e^(−density·Σα)) + background · e^(−density·Σα)` and adds
   it with weight `1/N`. Lighting, if on, is applied per point.
4. After `N` samples: exposure, contrast, saturation and tone map, then sRGB
   encode into the output target, read back, and written to PNG.

Targets at output size, about 32 bytes per pixel (300 MB at 4K) plus the
shadow map. The builder picks formats; accumulation must not band at 1024
samples (`Rgba32Float` where blendable, else `Rgba16Float` with weighted
adds as in the spike).

Output size is capped by the device's `max_texture_dimension_2d`; a larger
request is refused in the dialog with the limit shown. Video sizes are
rounded to even numbers.

### 4.4 Normals

- **Converter.** `cirrus-convert --normals` and an "Estimate normals" option
  in the app's open/convert flow (default on; the builder chooses where it
  sits) estimate a normal per point by PCA over its 16 nearest neighbours
  at full resolution, before sampling into levels, so every node's points
  carry their own normal.
- The converter is out of core, so neighbours across chunk boundaries come
  from a halo around each chunk. Memory stays within the converter's memory
  budget.
- Normals are written as the Potree `normal` attribute (float × 3), which
  the reader already decodes; the record layout is schema-driven, so node
  sizes follow. This costs 12 bytes per point on disk, accepted for the
  default-on option.
- Sources that already have normals keep them unless "Recompute normals" is
  ticked.
- PCA cannot tell inside from outside. Normals are stored as computed;
  the renderer flips each normal towards the camera (two-sided lighting).
- **GPU.** Normals are uploaded when a cloud has them, packed in 4 bytes
  (octahedral or snorm8), so a point grows from 20 to 24 bytes.
- **Clouds without normals** render with a camera-facing normal. The Look
  panel names them: "No normals in scan_01: reconvert with normals for
  lighting." Existing octrees must be reconverted; an in-app pass over an
  existing octree is later work.

### 4.5 Edge lines

The spike's rule: for each pixel, look at 8 neighbours at the thickness
radius. A line where a neighbour is farther by more than the sensitivity (a
relative depth step, as `log2` depth difference) or where most neighbours
are background (a silhouette). Holes smaller than a point must not draw
lines: the builder closes small holes in a copy of the depth used only for
edge detection (for example a 3 × 3 min filter of valid depths). Lines are
drawn over the lit colour in the edge colour, so they work in both modes
(in see-through mode they use the depth of the nearest point; the builder
may limit edges to solid mode if that looks wrong).

## 5. Looks

A **look** is a plain struct of the appearance parameters below. The scene
stores the current look, every view stores its own look, and presets store
looks. Settings that change node selection, memory or the passes a job runs
are not part of the look; they are **render settings** (§5.2), one set for
stills and one for the path, and they never interpolate.

### 5.1 Parameters

| Group | Parameter | Range | Notes |
|---|---|---|---|
| Points | Size | 0.25 to 8 output px | fixed size, round points |
| Mode | Solid / See-through | | |
| See-through | Opacity | 0.005 to 1 | **Auto**: from the measured overlap so a typical wall reaches about 0.5 coverage |
| See-through | Density | 0.1 to 4 | absorption in the composite |
| Light | Lighting | 0 to 1 | 0 is flat colour, 1 fully lit; a mix, so it fades |
| Light | Sun azimuth, elevation | degrees | **Auto**: from the camera (§6.2) |
| Light | Sun intensity, sun colour | 0 to 5, colour | |
| Light | Sky intensity, sky colour | 0 to 2, colour | ambient term |
| Shadows | Strength | 0 to 1 | |
| Shadows | Softness | 0 to 10° | sun's angular size |
| Shadows | Area | metres | **Auto**: visible bounds (§6.2) |
| Occlusion | Strength, radius | 0 to 3, metres | **Auto** radius from camera distance |
| EDL | Strength, radius | as live view | for the classic look |
| Edges | Strength, thickness, colour, sensitivity | 0 to 1, 0.5 to 4 px, colour, 0 to 1 | |
| Depth of field | Aperture | 0 to a scene-scaled maximum | 0 is off |
| Depth of field | Focus distance | metres | **Auto**: camera target; or click a point in the viewport |
| Fog | Depth fade, fog colour | 0 to 1, colour | fades far points to the fog colour |
| Image | Exposure | −4 to +4 EV | |
| Image | Contrast, saturation | 0 to 2 | |
| Image | Tone map | Filmic, None | the background colour is not tone-mapped |
| Image | Background colour | colour | |

Every parameter marked **Auto** has an Auto toggle. When Auto is on, the
value is computed from the current view at preview and render time and
shown greyed in its field; editing the field turns Auto off. A preset keeps
Auto as Auto, which is what makes presets work in any scene.

Point colours still come from each cloud's colour mode, class colours and
clip boxes, as in the live view.

### 5.2 Render settings

| Setting | Range | Notes |
|---|---|---|
| Output size | presets 1920 × 1080, 3840 × 2160, or custom | capped by the device texture limit |
| Samples | 1 to 1024 | defaults: still 64, path frame 16 |
| Detail | 1 to 4 | §4.2; default 2 |
| Point budget | 1 M to device cap | **Auto**: the largest that fits the device budget |
| Shadow map size | 2048, 4096, 8192 | default from the performance tier |
| Load timeout | seconds | default 120 (§4.2) |
| Transparent background | stills only | PNG alpha from coverage |
| Output file or folder and name | | |

Stills and the path each keep one set in the scene file. The `--render` test
hook (§8) uses the scene's still settings, or 1920 × 1080, 16 samples, detail
1 and Auto budget when the scene has none, and the scene's look, or Draft when
the scene has none.

### 5.3 Rendered preview

- While the Render tool is open (§8), the viewport shows the current look:
  one sample per frame while the camera or any parameter changes, then
  accumulating up to a preview sample count (default 64) when still, like
  Cycles' viewport.
- The preview uses viewport size, detail 1 and the live point budget, so it
  stays responsive on integrated GPUs. Shadows use a smaller map while
  moving.
- A frame guide masks the area outside the output aspect ratio.
- Leaving the Render tool returns to the live view. The live renderer is
  unchanged.

## 6. Presets

### 6.1 Built-in presets

| Preset | Look |
|---|---|
| Draft | flat colour, EDL as in the live view, 4 samples; fast checks |
| Daylight | solid, lit, soft sun shadows, occlusion, filmic, dark background (b-daylight) |
| Illustration | Daylight plus edge lines on a white background (c-illustration) |
| Studio white | lit, very soft shadows, high sky light, white background, no edges |
| X-ray | see-through, lit, dark background (d-xray-dark) |
| X-ray white | see-through on white (e-xray-white) |
| Cinematic | Daylight plus depth of field focused on the camera target |
| Classic | the live viewer's look: flat colour plus EDL |

Built-in presets cannot be changed; "Duplicate" makes an editable copy.

### 6.2 What makes them smart

Auto values computed from the view and the scene:

- **Sun**: for a still, 35° elevation, 40° to the left of and behind the
  camera's view direction, so faces towards the camera are lit at an angle
  and shadows fall visibly. A "Place sun for this view" button freezes the
  current Auto direction into fixed values.
- **Shadow area**: the visible part of the scene bounds, so the shadow map's
  resolution is spent where the camera looks.
- **Occlusion radius**: about 1 % of the camera distance, clamped to between
  2 and 50 times the finest visible point spacing.
- **Focus distance**: the camera's target distance.
- **See-through opacity**: from the first sample's overlap, so the result is
  neither empty nor solid regardless of point density.

In a path, Auto values are computed at each key and interpolated like any
other value, so they change smoothly and cost no pre-pass. The exception is
the shadow area, which is fixed for the whole path to the union of the keys'
visible bounds, so the shadow map's resolution never changes between
frames.

### 6.3 Saved presets

- "Save look as preset…" stores the current look under a name. Presets can be
  renamed, overwritten and deleted.
- They are per user, in `looks.json` beside `layout.json` in `dev_log::data_dir`
  (versioned like the layout file; an unreadable file is kept aside and
  reported once, never overwritten silently).
- Applying a preset replaces the current look; the scene's look is not linked
  to the preset afterwards.

## 7. Views and the camera path

### 7.1 A view

A named snapshot of:

- the camera (all `Camera` fields);
- per cloud, by persistent cloud id: visibility, colour mode, uniform colour,
  point size, cloud clip box;
- the scene clip box;
- folder visibility, by persistent folder id. Folder ids are saved in the
  scene file from this round (`TreeNodeDto::Folder` gains `id`, assigned on
  load when missing);
- class visibility and class colours, by class code;
- the look.

Clouds added after a view was saved keep their live state when the view is
applied. Ids that no longer exist are ignored. Transforms are not part of a
view.

### 7.2 The path

- An ordered list of views. Each step has a duration in seconds and each view
  an optional hold in seconds. Frame rate 24, 30 or 60.
- **Camera**: target and eye positions follow centripetal Catmull-Rom splines
  through the keys; yaw, pitch and distance are derived from them; field of
  view interpolates. Within a step, motion is re-parametrised by arc length
  so speed has no jumps. Speed eases to zero at the first and last key and
  at holds.
- **Everything with a value interpolates**:
  - clip boxes: centre and size lerp, yaw along the shortest arc;
  - colours (uniform, class, background, sun, sky, edges, fog) in linear RGB;
  - numbers: point size, every look parameter, colour ranges.
- **On/off changes fade** over the step, with the same easing. Items that
  fade out stay selected and resident until the step ends, so memory during a
  fade can be higher. Dissolves and colour blends exist only in the render
  job and the rendered preview, never in the live view:
  - a cloud, folder or class shown or hidden, and a clip box switched on or
    off: points dissolve by a stable per-point threshold (a hash of the point
    and cloud), so the same points go first in every frame and nothing
    flickers;
  - a colour-mode change: each point blends from its old colour to its new
    one in the shader;
  - look toggles are strengths that go to or from 0 (shadows, occlusion,
    edges, lighting, depth of field), so they fade too;
  - solid and see-through modes cross-fade: both images render during the
    step and are mixed by the step's progress. That step costs about twice as
    much time and one more accumulation target.
- **Snaps at the step's midpoint**: perspective against orthographic, a clip
  box's keep-inside against keep-outside, tone map on or off.

### 7.3 Path render

- Output folder plus name; frames are `name_00001.png` onward.
- Each frame: apply the interpolated state, wait for selection complete
  (§4.2), render the frame's samples, write the PNG. There is no pre-pass or
  prefetch: consecutive frames share most nodes, so after the first frame the
  waits are short. Total time is recorded, not targeted.
- **Resume**: frames already in the folder are skipped when "Resume" is
  ticked, so a cancelled render can continue.
- After the last frame, if `ffmpeg` is on `PATH` (checked with
  `ffmpeg -version`), the app runs
  `ffmpeg -y -framerate F -i name_%05d.png -c:v libx264 -pix_fmt yuv420p -crf 18 name.mp4`
  and reports the result. Without `ffmpeg`, the report says so and shows the
  same command. The user manual documents it.
- The job report lists frames, total time, per-frame waits, timeouts and
  budget-limited frames.

## 8. Interface

A **Render** tool on the rail, using round 06's contextual panels:

- **Look panel** (dock): preset picker (built-in, then saved), Save /
  Duplicate / Rename / Delete, then the parameter groups of §5.1 as
  collapsible sections, each with its Auto toggles. "Render still…" opens
  the output section: size (presets 1920 × 1080, 3840 × 2160, custom),
  samples, transparent background, file name.
- **Views panel** (dock): the list of views (name; Apply; Update from current;
  Delete; drag to reorder), the selected step's duration and hold, frame rate,
  total duration, and "Render path…".
- **Timeline strip** along the bottom of the viewport while the tool is open:
  time ruler, key markers, playhead, play/pause, loop. Scrubbing applies the
  interpolated state to the rendered preview. Dragging a key marker changes
  the duration of the step before it.
- Viewport: rendered preview and frame guide (§5.3); click with the focus
  picker sets the focus distance.
- The File menu gets "Render still…" and "Render path…", which open the Render
  tool at the matching section. The palette finds both.
- A test hook like `--screenshot`: `cirrus-app --open-scene <file> --render
  <png> [--view <name>]` renders the scene's current look (or a view) at its
  output settings and exits, for real-app checks.

All UI follows `docs/design/design-system.md`.

## 9. Storage

- Scene file: new optional fields, `#[serde(default)]`, no version bump:
  `look`, `views`, `path` (step durations, holds, frame rate) and the two sets
  of render settings (§5.2). Folder ids as in §7.1.
- Per user: `looks.json` (§6.3).
- Look edits are not undoable, like EDL settings today. Adding, updating,
  deleting and reordering views and editing the path are undoable: a new
  `EditCommand` variant holds the views and path before and after (a
  snapshot; they are small).

## 10. Phasing

One plan at a time, each ending in the gate and its own checks.

1. **Plan 01, render core.** Selection-complete and budget-limited signals,
   detail factor, the sample loop with jitter and accumulation, solid flat
   and see-through modes, EDL, edge lines, depth of field, fog, image
   controls and tone map, PNG still output, the `--render` test hook, and a
   minimal Render dialog to drive it. The G-buffer already has its normal
   target (camera-facing normals until plan 03) and the shading pass its final
   structure, so plan 03 fills in terms rather than reworking passes.
2. **Plan 02, looks and presets.** The Render tool, Look panel, rendered
   preview, frame guide, Auto values, built-in and saved presets, looks in
   the scene file.
3. **Plan 03, normals and light.** Converter normals (with halo), GPU normal
   upload, lighting, sun shadows, occlusion; the Daylight, Illustration,
   Studio white and Cinematic presets become complete.
4. **Plan 04, views and path.** Views, folder ids, the path, interpolation and
   fades, timeline strip, path render, resume, ffmpeg.

## 11. Testing

- Unit: interpolation (splines, arc length, shortest-arc yaw, linear-RGB
  lerp, fades and midpoint snaps), Auto value rules, look and preset
  serialisation, scene round trip with views and folder ids, PCA normal on
  synthetic planes and edges, halo correctness across chunk boundaries.
- GPU (`#[ignore]`): the job waits for selection complete on a test octree;
  budget-limited is reported instead of hanging; transparent-background alpha;
  accumulation of N samples equals the mean of N single renders within
  tolerance; edge lines absent on a closed plane with small holes.
- Real app: `--render` on a fixture scene at 1080p and 4K, Daylight and X-ray.
- Owner acceptance: the church renders match the spike images in look, and a
  10-second path renders without flicker. Timings recorded on the dev Mac and
  on a Windows machine with an integrated GPU, in the round's acceptance
  record.

## 12. Left to the builder

Texture formats, shader structure, how the job is wired into `prepare_frame`,
the selection-complete implementation, the halo size, the exact Auto
formulas within the rules above, panel layout details within the design
system, and the names of types and commands.
