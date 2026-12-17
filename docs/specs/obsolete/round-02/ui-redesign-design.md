# Round 02 amendment: viewer UI redesign and eye-dome lighting

Status: implemented in round 02 (updated 2026-12-13; theme and layout later superseded by round 04 `design-system-adoption-design.md`). Approved by delegation (2026-12-09): user chose layout A and asked to proceed autonomously; section 7 lists Claude's calls for later review. Amends
[desktop-viewer-design.md](../../round-02/desktop-viewer-design.md), which deferred eye-dome
lighting (section 4) and left the screen layout open.

## 1. Intent

The first smoke test on the TJA drone cloud (30.7 M points) showed the viewer
works but the screen is crowded and confusing: one top toolbar holds every
action as text buttons, and one right panel stacks metadata, display,
transform, and clip settings. Clouds without RGB or normals (most TLS and many
photogrammetry exports) also read flat.

Cirrus targets a public release for heritage professionals who work with many
scans per project (TJA: 70+ BLK360 setups plus a drone cloud). The redesign
should make the common path (open clouds, look, toggle, fit, inspect) obvious,
keep editing tools one click away, and stay usable with dozens of clouds.

## 2. Goals, non-goals, anti-goals

Goals:
- Layout A (approved): docked panels with an icon rail.
- Icon buttons with tooltips everywhere a text button sits today.
- Eye-dome lighting (EDL) as a render option, on by default.
- A clickable view cube.
- One consistent dark theme.

Non-goals:
- New tools. Measurements and scene save/open (Plan 03 Tasks 3 and 4) are
  built after this, directly into the new layout.
- Light theme, localization, user-configurable layouts, panel undocking.
- Registration UI (later round).

Anti-goals (failure even if it works):
- The viewport loses interactivity while panels change, or frame time rises
  noticeably with EDL off.
- Any existing behaviour from Plans 01 to 03 Task 2 regresses (open, close,
  rebuild, shutdown, transforms, clip, undo, inspect).
- A control becomes reachable only by hovering an unlabeled icon with no
  tooltip.

## 3. Constraints

- egui/eframe 0.33.3 and wgpu 27.0.1 pins stay. No other UI framework.
- New dependency allowed: `egui-phosphor = "0.11"` (the release built against
  egui 0.33), regular variant only.
- No filesystem work or blocking readback on the UI or render thread
  (unchanged from the round 02 spec).
- EDL must fit the 512 MiB GPU budget accounting: its extra target is a
  viewport-sized texture and counts like the existing color and depth targets.
- Picking (Plan 03 Task 2) renders without EDL; EDL is display-only.

## 4. Approaches

Icons:
1. Icon font crate (`egui-phosphor`). Chosen: one dependency, consistent
   outline set, renders as text so it follows DPI and theme colors.
2. Embedded SVG files via `egui_extras` loaders. Rejected: more code, manual
   tinting, no gain for this use.
3. Unicode text glyphs. Rejected: what makes the current UI look cheap.

EDL:
1. Full-screen post pass in `cirrus-render` reading the point pass depth.
   Chosen: standard Potree-style technique, small, isolated in the renderer.
2. Per-point shading in the point shader. Rejected: needs neighbour depth,
   which a single pass cannot see.

View cube: drawn with the egui painter in the viewport corner. Chosen over a
GPU-rendered cube: no renderer change, hit-testing is trivial.

## 5. Design

### 5.1 Layout (approved mockup A)

```
+----------------------------------------------------------------------+
| Cirrus  [open][save*] | [undo][redo]            tja-drone - 30.7 M pts |  title bar
+---+-----------+----------------------------------------+-------------+
|sel|  Scene    |                                [cube]  | Properties  |
|mov|  o drone  |                                        | v Display   |
|clp|  o blk-01 |          viewport (EDL)                | > Transform |
|ins|  - blk-02 |                                        | > Clip box  |
|mea|  + drop   |       [fit][persp][EDL][color]         | > Info      |
+---+-----------+----------------------------------------+-------------+
| status / job progress                    drawn pts | CPU | GPU MiB   |
+----------------------------------------------------------------------+
```
`save*` and `mea` (measure) appear only once Plan 03 Tasks 3 and 4 land.

- **Title bar** (top): app name, open (file and folder in one menu), undo,
  redo, and on the right the selected cloud's name and point count.
- **Tool rail** (far left, icons only): Select (default, navigation only),
  Transform, Clip box, Inspect. Exactly one tool is active. The active tool
  decides what left-click does in the viewport and which property section is
  expanded. Esc returns to Select.
- **Scene panel** (left, resizable, default 200 px): one row per cloud with an
  eye toggle, name, and a state badge (opening, converting with %, error).
  Row click selects; double-click fits it; right-click menu holds Fit, Close,
  Rebuild cache. Empty state invites dropping files.
- **Viewport** (center): view cube top-right; a floating pill bottom-center
  with Fit all, Perspective/Orthographic toggle, EDL toggle, and color mode
  menu. The inspect result shows as a small card near the bottom-left of the
  viewport instead of a floating window.
- **Properties panel** (right, resizable, default 260 px): collapsible
  sections for the selected cloud: Display (color mode, point size, EDL
  strength and radius, global), Transform, Clip box, Info (metadata, source,
  attributes). Sections remember open/closed state for the session.
- **Status bar** (bottom): left = current message or job progress (errors stay
  until dismissed or replaced); right = drawn points / budget, CPU MiB, GPU
  MiB.

Every icon button has a tooltip with its name and shortcut. Keyboard:
Ctrl+O open, Ctrl+Z / Ctrl+Y / Ctrl+Shift+Z, F fit selected, Shift+F fit all,
1/3/7 front/side/top, 5 perspective toggle, E EDL toggle, Esc select tool.
Shortcuts never fire while a text field has focus (existing rule).

### 5.2 View cube

A 64 px cube in the viewport's top-right, drawn with the egui painter from
the current camera rotation. Clicking a face snaps to that face's preset
(Top/Front/Side exist; Bottom/Back/Left are added as their opposites).
Hover highlights the face. It never consumes drags meant for the viewport
outside its rectangle.

### 5.3 Eye-dome lighting

- Point pass depth texture gains `TEXTURE_BINDING` usage. Point colors render
  to an intermediate target; an EDL pass samples color plus linear depth of
  8 neighbours at `radius` pixels and darkens by
  `exp(-strength * 300 * sum(max(0, log2(d_center) - log2(d_neighbour))))`
  (Potree formula). Background pixels pass through.
- Settings: enabled (default on), strength (default 1.0, 0 to 5), radius
  (default 1.4 px, 1 to 3). Global for the viewport, not per cloud.
- With EDL off, the extra pass is skipped entirely.
- Picking keeps its own targets and never runs EDL.

### 5.4 Theme

One `theme.rs` sets egui `Visuals` and `Style` once at startup: dark
surfaces, a single blue accent for selection and the active tool, 4 px
corner radius, consistent 6/8/12 px spacing, phosphor font installed. No
per-widget color literals elsewhere.

## 6. Decided by the user

- Layout A over a floating, viewport-first layout.
- EDL is wanted.
- Icons required; crowding is the main complaint.

## 7. Claude's calls (correct if wrong)

- Phosphor icons; dark theme only.
- EDL on by default; global settings.
- Tool rail replaces the toolbar Transform/Clip/Inspect toggles; editing a
  transform or clip box needs its tool active.
- Measurements and scene save land after this redesign, in the new layout.
- Inspect card replaces the floating Inspect window.

## 8. Left to the builder

Exact icon choices, spacing values, panel default widths within reason,
EDL target formats, and how app.rs is split into modules (`theme.rs`,
`panels.rs`, `view_cube.rs` suggested; keep it to what reduces app.rs size).

## 9. Acceptance

- All existing tests and the full gate pass; new unit tests cover view cube
  hit-testing and face-to-preset mapping, and EDL settings validation.
- A real-adapter test renders a two-depth scene with EDL on and checks edge
  pixels are darker than interior pixels, and that EDL off reproduces the
  plain render.
- Manual smoke on `tja-drone.octree`: every tool reachable, every icon has a
  tooltip, EDL toggle visibly changes the image, frame time with EDL on stays
  within the round 02 interaction target.
