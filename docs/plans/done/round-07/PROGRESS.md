# Round 07 Progress

```
Round 07  🟩🟩🟩🟩🟩🟩🟩🟩🟩🟩  25/25

Plan 01   🟩🟩🟩🟩🟩🟩🟩🟩🟩🟩  7/7
Plan 02   🟩🟩🟩🟩🟩🟩🟩🟩🟩🟩  6/6
Plan 03   🟩🟩🟩🟩🟩🟩🟩🟩🟩🟩  6/6
Plan 04   🟩🟩🟩🟩🟩🟩🟩🟩🟩🟩  6/6
```

Round 07 complete.

Spec: [render-and-camera-path.md](../../../specs/done/round-07/render-and-camera-path.md).
Plans are written one at a time, in the order of the spec's section 10:
01 render core, 02 looks and presets, 03 normals and light, 04 views and path.

Update the row's status and short SHA in the same commit as the task.

## Plan 01 — Render core

File: [01-render-core.md](01-render-core.md)

| # | Task | Status | Commit |
|---|---|---|---|
| 1 | Selection status and detail factor | done | 813dcec |
| 2 | Look, sample offsets and the sample camera | done | 2e55f1a |
| 3 | Quality renderer — solid flat, EDL, fog, image controls, readback | done | 3faf8f7 |
| 4 | See-through mode, edge lines and depth of field | done | 6e12c3b |
| 5 | Still job | done | 672f65c |
| 6 | `--render` launch hook and the app job driver | done | 845659c |
| 7 | Render still dialog and progress | done | 9eabcdb |

Task 6 real-app check: `--open` of a 90 000-point synthetic octree (`.shots/wave.octree`) `--render .shots/r01.png` exited 0 in 5 s (launch to exit) and wrote a 1920 × 1080 PNG. `--open-scene` not run: no scene file at hand.

Task 7 real-app check pending: needs the GUI (File > Render still…, 3840 × 2160, See-through, point size 0.5).

### Plan 01 rulings (owner to review)

Rulings (what — why — cost if wrong):

- R1: Plans follow the spec's section 10 split; 01 is the render core — the spec proposes it — none.
- R2: `selection_complete()` is `selection_status() -> SelectionStatus { Loading, Complete, BudgetLimited }` — one call answers both signals the job needs — a rename.
- R3: BudgetLimited means the wanted bytes exceed `RenderLimits.gpu_bytes` and no load is pending — a deterministic rule, testable without timing — a load failure on a node that fits also ends as "limited" only after the 120 s timeout; a stuck upload queue would wait for the timeout too.
- R4: Detail `k` scales the viewport handed to the selection worker on both sides — keeps the frustum aspect and changes no `select_nodes` signature — none; the point budget still caps selection as the spec says.
- R5: Samples never call `set_view`; the quality renderer writes its own jittered uniforms into its own buffer — `set_view` per sample would republish the selection and reset completeness every sample — one extra uniform buffer per job.
- R6: Accumulation is a running mean in two ping-pong `Rgba32Float` targets read with `textureLoad` — portable (no `FLOAT32_BLENDABLE`, no float filtering) and exact at 1024 samples — about 52 B/px for solid (≈430 MB at 4K) against the spec's estimate of 32 B/px; fall back to `Rgba16Float` sums if integrated GPUs run out.
- R7: Exposure, contrast, saturation and tone map run per sample on point pixels before accumulation, not once after — keeps the background untouched by construction and anti-aliases tone-mapped edges — highlights average slightly differently than the spec's order; not visible at these ranges.
- R8: Edge lines are drawn in solid mode only — see-through has no nearest-depth target, and the spec allows this limit — plan 02 adds a depth pre-pass if the owner wants edges on X-ray.
- R9: Depth of field is ignored in orthographic views — a lens has no meaning there — none.
- R10: `Look` lives in `cirrus-render` as a plain struct without serde, holding only plan 01's parameters; `focus_distance: None` stands for Auto — the renderer has no serde dependency; plan 02 adds Auto toggles and the scene DTO, plan 03 the light fields — plan 02 reshapes the struct slightly.
- R11: `--render` also accepts `--open <octree>`, not only `--open-scene` (which is new) — the real-app check then needs no scene file — none.
- R12: Until plan 02 stores looks and render settings in the scene, `--render` uses `Look::default()` (Classic: flat colour plus live EDL) on the live background, 1920 × 1080, 16 samples, detail 1, Auto budget; `--view` is parked for plan 04 — the spec's fallback values — none.
- R13: Auto point budget is `Tier::max_budget(memory)` of the current tier; the GPU byte budget stays the engine's `RenderLimits.gpu_bytes`, so a selection over it reports BudgetLimited — no engine rebuild per job — renders of huge scenes may say "detail limited" where a larger byte budget would have fitted; plan 02 shows the estimate and can rebuild.
- R14: The job does not remember live settings; the app re-applies them after Done or Cancel — the app already owns them — none.
- R15: While a job runs the viewport is not driven (engine passed as `None`); the progress modal covers it — spec 4.1 says the viewport does not respond — the last live image may show stretched under the modal.
- R16: The minimal dialog (Task 7) exposes size, samples, detail, mode, point size and transparency only; the full Look panel is plan 02 — spec 10 item 1 asks for a minimal dialog — none.
- R17: Normal G-buffer target is `Rgba8Unorm` holding `n * 0.5 + 0.5`, not `Rgba8Snorm` — `Rgba8Snorm` is not renderable without a wgpu feature — plan 03 must decode `* 2 - 1`.
- R18: Colour G-buffer target is `Rgba8UnormSrgb` — linear colour in 8-bit unorm bands dark tones; same cost — none.
- R19: The `R32Float` depth target holds 0..1 depth; the shade pass converts it to view distance with near/far — portable across backends — none.
- R20: EDL in the quality shade pass ignores background neighbours (a point is never darkened by the background) — counting them as 100 blacked out sparse points with the default look — no silhouette outline from EDL; edge lines (Task 4) draw silhouettes.
- R21: The transparent finish subtracts `background * (1 - a)` before dividing by `a` — transparency is known only at `finish_image` — none; equals the plan's formula.
- R22: `Look::validate` also rejects `focus_distance` unless it is greater than 0 — the lens shear divides by focus — none.
- R23: Tasks 6 and 7 do not rebase on `main` — another controller is working on `main`; the owner merges round-07 — merge conflicts surface at merge time instead.
- R24: Two ignored GPU tests (`real_adapter_upload_at_a_full_gpu_budget_drains`, `real_engine_streams_uploads_draws_and_reaches_idle`) fail on this machine's adapter on clean `main` too — pre-existing, out of scope — none for round 07.
- R25: Each row's commit cell is filled by the next commit — a commit cannot hold its own SHA — none.
- R26: An edge line is drawn where any of the 8 neighbours is background, not 5 of 8 — a straight silhouette has only 3 background neighbours, and with R20 it would get no line — lines sit 1 px outside the points.
- R27: The edge line falls on the background pixel just outside the points and raises its alpha — finish un-premultiplies it correctly — none.
- R28: Edge sensitivity sets the depth step as `0.1 − 0.095 · s` (log2 units) — simple linear map — high sensitivity may line oblique terrain; retune in plan 02.
- R29: See-through mode has no fog; opacity is the blend constant — the see-through formula has no fog term — fog in X-ray needs a later pass.
- R30: Edge neighbour offsets use at least 1 px, so the 0.5 px minimum thickness still draws a line — WGSL `round` takes 0.5 to 0 — none.
- R31: Quality release is proven with `ViewerEngine::quality_resident()`, not `stats().viewport_bytes` — the stat counts only the live viewport targets — none.
- R32: The hook also waits for the engine and requests a repaint every second while waiting — an idle window would otherwise never reach the 120 s exit — none.
- R33: After a job the app restores the budget with `set_point_budget(scene.limits.point_budget)`, not `sync_budget()`, and skips the per-frame draw cap, adaptive size and background writes while a job runs — `sync_budget()` does not see the job's change; the per-frame writes would overwrite the job — one frame of stale live settings after a job.
- R34: The ignored `performance_popover` UI snapshot differs on this machine only in host memory figures and is left as is; `menu_file_open` is re-recorded for `Render still…` — the round does not touch the popover — none.
- R35: The render report line sits below edit and selection messages in the status line and clears on the next command — it otherwise stayed for the whole session — none.
- R36: While a job loads, the live viewport targets take the output size, so peak memory is live plus quality targets — loading reuses `prepare_frame` — a custom size near the GPU limit may run out of memory; plan 02 can load without the live draw.

### Plan 01 parked items

- None yet.

## Plan 02 — Looks and presets

File: [02-looks-and-presets.md](02-looks-and-presets.md)

| # | Task | Status | Commit |
|---|---|---|---|
| 1 | LookDto, Auto values, render settings and built-in presets | done | `9bf6dd3` |
| 2 | Looks and still settings in the scene file and the `--render` hook | done | `b534cd9` |
| 3 | Saved presets in `looks.json` | done | `61fcbd2` |
| 4 | Engine preview output | done | `bb68e3f` |
| 5 | Render tool and Look panel | done | `6786ccc` |
| 6 | Rendered preview and frame guide | done | 6ff4a82 |

### Plan 02 rulings (owner to review)

- R37: Auto is `None` in `LookDto` (opacity, focus, aperture), no separate toggle fields — one field per parameter, presets keep Auto by construction — none.
- R38: Auto see-through opacity is estimated on the CPU from visible points, point size and viewport area (`1 − 0.5^(1/n)`), not measured from the first sample's overlap — no GPU readback or extra pass — sparse or off-frame scenes get a rough opacity; measure overlap on the GPU if the owner sees empty or solid X-rays.
- R39: Built-in presets in plan 02 carry no light (plan 03 adds it); Draft's "4 samples" is not stored, since samples are a render setting, not part of the look — none.
- R40: Aperture gets an Auto value, 2 % of the target distance, used by Cinematic — the spec's "scene-scaled maximum" needs a scale that works in any scene — Cinematic blur may be too strong or weak; tune the factor.
- R41: The Render tool has no shortcut — `R` is Register's — none.
- R42: Only the still render settings are stored now (`render_still`); the path set arrives with plan 04 — nothing uses it before — none.
- R43: When the output is wider than the viewport, the still narrows the vertical field of view so it shows exactly the frame guide — fixed vertical FOV would otherwise show more than the guide — none.
- R44: An unreadable `looks.json` is renamed to `looks.json.bad` (replacing an older one) — the spec says "kept aside"; layout.json only reports — one older bad file is lost.
- R45: The plan 01 settings modal is removed; the Look panel's Output section replaces it and File > Render still… opens the Render tool — spec section 8 — none.
- R46: `resolve` always yields a focus distance (Auto clamped to at least 0.001) and clamps a set see-through opacity into range — keeps every resolved look valid — none.
- R47: The hook defaults the look and the still settings independently (`look_from_file`, `render_still_from_file`) — spec 5.2 names both fallbacks separately — none.
- R48: (superseded by R45) The plan 01 settings dialog was kept in Task 2 and removed in Task 5 — none.
- R49: A failed rename of a bad `looks.json` leaves saved looks in memory only for the session, and `delete` of an unknown name is `Ok` — never overwrite an unreadable file — presets silently not persisted that session.
- R50: The preview counter is a process-wide generation number taken when quality targets are created — distinct across engines and recreations with no engine field — none.
- R51: `Command::RenderStill` is no longer gated on an engine or a shown cloud; it only selects the Render tool — the `Render still…` button carries that gate (with the size error) — a menu click without a cloud opens the panel instead of a disabled item.
- R52: The Render tool and the Look panel use `CAMERA`, shared with `Render still…` — one metaphor, the command now opens the tool — the icon-uniqueness test does not cover `RenderStill`; pick a distinct glyph if the owner wants one.
- R53: Existing UI snapshots are not re-recorded for the new rail button: all stay inside the 300-pixel tolerance and the harness only rewrites failing ones — they show no camera icon until next re-record.
- R54: `Render` is also listed in the Tools menu after Fine align (the menu test requires every command in one menu) — none.
- R55: Load timeout is not exposed in the panel (not in the Output list); it keeps its default or the scene's value — none.
- R56: The preview is drawn inside `viewport::show` right after the live `prepare_frame`, not next to `poll_render` — the sample and the texture swap land in the same frame as the live view they replace — none.
- R57: The quality output gains an `Rgba8Unorm` view (`view_formats`) and `preview_view` returns it, as `color_view` does for the live target — egui then shows the preview with the live view's colours — preview colours would be off by the sRGB curve.
- R58: `Camera` derives `PartialEq` for the preview key — smallest way to detect a moved view — none.
- R59: The guide scrim is `theme::BACKDROP` (INK 25 %, the dialog backdrop); the design system has no other scrim — the guide edge is faint over a dark viewport; add a darker token if the owner wants it.
- R60: The preview restarts whenever the quality targets are not resident (a finished or cancelled still releases them) — a still cannot leave a stale or wrongly sized image in the viewport — none.
- R61: `leaving_the_render_tool_releases_quality` builds a real wgpu engine in the harness and is `#[ignore]`d with the GPU tests — the default harness has no engine — it only runs with `--ignored`.
- R62: Real-app check (Render tool, X-ray preview inside the guide) is pending for the owner: no CLI flag selects the tool — none.
- R63: The preview restarts every frame while the selection is still Loading, and accumulates only once it is Complete or BudgetLimited — otherwise it froze a sparse image after 64 samples while detail streamed in — a node that never loads keeps the preview at one sample per frame.
- R64: `--render` keeps the scene camera unframed; only Render still… applies `frame_camera` — the hook has no frame guide to match — the same scene frames differently from the hook and from the panel when the output is wider than the window.
- R65: `Duplicate` and `Save as…` overwrite a saved look of the same name — spec 6.3 allows overwrite — a second Duplicate of one look replaces its first copy.

## Plan 03 — Normals and light

File: [03-normals-and-light.md](03-normals-and-light.md)

| # | Task | Model | Status | Commit |
|---|---|---|---|---|
| 1 | PCA normals with a halo | sonnet | done | 04c9cd7 |
| 2 | Normals pass in the converter, CLI and app option | opus | done | c05fa4a |
| 3 | Normal upload and two-sided G-buffer normals | opus | done | df66902 |
| 4 | Sun, sky and soft sun shadows | opus | done | cbbe25f |
| 5 | Ambient occlusion | opus | done | fea8ee9 (review fix 6dad440) |
| 6 | Light in looks, presets, Look panel and docs | sonnet | done | 3a0b5ae |

### Plan 03 rulings (owner to review)

- R66: Normals are a separate converter pass (`Pass::Normals`) between chunking and indexing that rewrites each chunk file in place — indexing deletes chunk files as it goes, so halos cannot be read there; positions are rewritten byte-identical, so concurrent halo reads stay correct — one extra read and write of all chunk data plus the halo reads.
- R67: Halo margin starts at cell edge / 64 and doubles while an owned point's 16th neighbour is farther than its distance to the chunk face, up to edge / 4 or a halo of 2 × the chunk's points — filter.rs's regrow rule with bounded memory — points in very sparse areas near a face get normals from a partial neighbourhood.
- R68: k = 16 includes the point itself; fewer than 3 points or zero spread stores `[0, 0, 0]` ("no normal") — matches the spike — none.
- R69: `Estimate` keeps source normals only when every input has them, else estimates every point; `Recompute` always estimates; the library default is `Off` (today's behaviour) — one rule, no per-file mixing — mixed inputs lose their source normals.
- R70: Estimated normals report metadata min −1 and max 1 per axis — no stats pass — readers that scale by min/max see the nominal range.
- R71: A cache without a `normal` attribute misses when normals are requested, and `Recompute` always misses — otherwise app caches never gain normals — every existing app cache reconverts once after the upgrade.
- R72: GPU normal is octahedral, two unorm16 in one `u32`, 0 reserved for "no normal"; `GpuPoint` grows by 4 bytes in the live view too — better precision than snorm8 with a free sentinel, one vertex format — about 4 B per point more live GPU memory.
- R73: Missing normals (whole cloud or single point) become the camera-facing normal in the vertex stage — no per-cloud uniform — none.
- R74: `lit = albedo · (sky · ao + sun · max(n·l, 0) · shadow · mix(1, ao, 0.5))` (spike) and `colour = mix(flat, lit, lighting)` — `lighting 0` stays bit-identical to plan 01/02 — occlusion has no effect on flat looks (Classic, Draft).
- R75: Shadow map `Depth32Float`, points drawn at 2.5 shadow texels, normal offset 2 texels, depth bias 2e-4 — spike values — acne or detached shadows in other scenes; tune.
- R76: Shadow area is the edge in metres of a square centred on the camera target that the sun's orthographic view covers; depth range from the selected nodes' bounds; Auto = smallest target-centred square containing the visible bounds, capped at 8 × target distance (no bounds: 8 × target distance) — shadow texels go where the camera looks — geometry outside the area casts no shadow.
- R77: Shadow map default High and Medium 4096, Low 2048; the preview always uses min(setting, 2048) instead of a smaller map while moving — no reallocation on every camera move — preview shadows are softer than the still's.
- R78: Soft shadows jitter the sun direction per sample inside the softness angle (halton 11 and 13, spike) — reuses the accumulation loop — soft shadows are noisy at low sample counts.
- R79: Occlusion is 16-tap screen-space AO on G-buffer depth and normals, rotated per sample, solid mode only (spike) — no extra pass — misses occluders off screen.
- R80: Auto sun azimuth is view azimuth + 140° (40° from straight behind, towards the left), elevation 35° — the spec's "40° to the left of and behind" — mirror the sign if it reads the other way.
- R81: See-through lighting is per point: sky plus sun `n·l`, no shadows or occlusion — no depth buffer to test against — X-ray looks flatter than the spike's d-xray.
- R82: X-ray and X-ray white also get `lighting 1` — spec 6.1 says "lit" — none.
- R83: Light defaults are the spike's: lighting 0, sun 1.6 white, sky 0.35 white, shadow strength 1, softness 0.5°, occlusion strength 1; render-side fallbacks sun az 225, shadow area 100 m, occlusion radius 0.4 m; Studio white uses sky 1.0, softness 6°, shadow strength 0.5 — tuned on the church — other scenes may want other values.
- R84: Looks saved before this plan load with `lighting 0` via `#[serde(default)]` — they render exactly as before — none.
- R85: "Estimate normals" (on) and "Recompute normals" sit in the Open dialog's Advanced section — conversion options already live there — users who never open Advanced do not see the option is on.
- R86: Shadow map size reaches the renderer as a `render_sample` parameter and a `StillSettings` field, not a `Look` field — spec 5.2 makes it a render setting — none.
- R87: Auto inputs for shadow area and occlusion come from `RenderStats.visible_bounds` and `finest_spacing` over the selected nodes — the engine already holds the selection — in perspective, far selected nodes widen the bounds until the R76 cap.
- R88: The no-normals message shows only while `lighting > 0` — irrelevant for flat looks — none.
- R89: `estimate` infers the halo reach from the halo itself (farthest halo point outside `cell`) and flags an owned point when its 16th neighbour is farther than its nearest face distance plus that reach; `k_nearest` returns others (self excluded, as `nearest` did), so `estimate` asks for 15 and adds the point — signature has no margin parameter — an underestimated reach (sparse halo edge) only over-flags, growing the halo more than needed; cloud boundary faces always flag, so the Task 2 caps must end the growth.
- R90: The chunker writes zero normals whenever the layout has `normal` and a batch has none, instead of `Error::Attr`; it gets no estimating flag — the attribute intersection makes this happen only when the normals pass will fill them — a reader that claims normals but yields none gets zeros instead of an error.
- R91: `normals_pass` also takes `cube_local` — the cell boxes need the cube edge, which `ChunkResult` does not carry — none.
- R92: A face with no non-empty chunk beyond it (cube edge or empty neighbours) is opened to infinity in the box given to `estimate`, so cloud-boundary points do not flag and such chunks finish after one halo read — no halo can add points there — none; the check is conservative (any neighbour across a face closes it).
- R93: When a doubled margin's halo exceeds 2 × the chunk's points, the previous complete halo's normals are kept; a first halo (margin e / 64) over the cap is cut in file order — memory stays within the reservation — a dense first halo can bias normals near a face.
- R94: Normals pass positions are `q × scale` in f64, not `dequantize_local`'s f32 — kilometre clouds keep millimetre neighbourhoods — none.
- R95: No `MemoryGate` peak helper exists; `normals_pass_respects_the_memory_budget` converts a 300 k plane under 96 MiB, the smallest budget a passing conversion test uses, and the gate never grants above its budget — none.
- R96: The two-sided flip happens once per point in the vertex stage (against the point centre's direction to the camera), not per fragment in `fragment_gbuffer`; the vertex stage gets the world-to-view rotation as `Uniforms.view_rows` (row 0's w flags orthographic), so `Uniforms` grows from 368 to 416 bytes — a splat is one point with one normal, and the see-through pass in Task 4 gets the flipped normal too — none; per-fragment flips would only differ inside one splat.
- R97: Until Task 6 wires `Tier::shadow_map`, stills pass a 4096 shadow map and the preview 2048 — the tier default is Task 6's interface — Low-tier stills allocate 64 MB for the map in the meantime.
- R98: The shadow map is 1 × 1 whenever no shadows are drawn (see-through, `lighting 0`, `shadow_strength 0` or nothing selected), and a size change re-creates the quality targets — flat stills allocate no map — switching shadows on in the preview restarts its accumulation.
- R99: The jittered sun direction lights `n·l` as well as the shadow (the spike lights with the unjittered sun) — one direction per sample, like an area light — none visible at softness ≤ 10°.
- R100: The sun's depth range spans the whole selected-node box along the sun direction plus 1 % padding, the eye at its sun-side end — simple and always encloses every caster — the 2e-4 depth bias scales with that range, so deep scenes may show detached shadows.
- R101: See-through light parameters ride on the point `Uniforms` (`light`, three vec4s; 416 → 464 bytes, stride stays 512) — that pass binds no quality parameters — none.
- R102: The ignored test `real_adapter_box_casts_a_shadow` uses a 20 m shadow area at 2048 texels — fixed 2.5-texel shadow splats (R75) leave gaps where texels are under 0.4 × the point spacing — sparse clouds under a small Auto area leak light through the shadow map.
- R103: Occlusion strength ranges 0 to 3 and radius above 0 with no upper bound — `strength 3.1` must fail and 3 × the default is ample; radius mirrors shadow area — a radius far above the scene's scale just washes everything grey.
- R104: The 16-tap rotation is one angle per sample for every pixel (`halton(index + 1, 17) · 2π`, uniform `occlusion.w`), not the spike's per-pixel hash; view positions come from a new `ndc_to_view` matrix (params 304 → 384 bytes) — accumulation averages the pattern away and the matrix covers orthographic and depth of field — single-sample previews show the fixed tap pattern as faint banding.
- R105: `real_adapter_occlusion_darkens_inner_corners` views a cube's inside corner along its diagonal and samples the pixel beside the corner pixel; the spike formula peaks at about 12 % there and falls under 10 % two pixels out — a top-down floor-and-walls corner sees too little wall for 16 taps — the > 10 % margin is thin.
- R106: Auto shadow area is `min(4 × the largest target-to-bounds offset, 8 × target distance)` (the plan's ±10 m → 40 m; the factor 4 leaves room for oblique suns), then raised to at least `0.4 × finest_spacing × 2048` — fixed 2.5-texel splats leak light when a texel is under 0.4 × the point spacing, so sparse clouds get a larger area even past the 8 × cap; the floor assumes the preview's 2048 map so preview and still agree — a still at 4096 or 8192 could hold a smaller area, and `finest_spacing` ignores the sparser coarse nodes, which can still leak.
- R107: `AutoInputs` also carries `target` (the camera target), because `auto_shadow_area` centres on it; it derives `Default`, so constructors spell only what they use — none.
- R108: Auto occlusion radius is 1 % of the target distance clamped to 2 to 50 × `finest_spacing` and never below 1 mm (the plan's three examples fit this) — none.
- R109: The lit presets (Daylight, Illustration, Studio white, Cinematic) set `occlusion_strength 2.0` instead of the default 1 — strength 1 darkens tight corners by only about 12 % (R105), invisible at preset scale — creases may read heavy on very rough clouds.
- R110: The preview keeps its literal 2048 shadow map: the setting is 2048, 4096 or 8192 (or Auto, 2048 to 4096), so `min(setting, 2048)` is always 2048 — no plumbing through `viewport::show` — a future smaller option would need it.
- R111: `LookDto::default()` is Auto for sun, shadow area and occlusion radius, so files without light fields resolve like a fresh Classic with `lighting 0`; the Look panel's sun azimuth and elevation share one Auto toggle and editing either fixes both — none.
- R112: Real-app check owed: `cargo run -p cirrus-app -- --open .shots/wave-n.octree --screenshot ...` exits 2 here (no Vulkan driver, no connected desktop), so the Daylight and X-ray `--render` runs at 1920 × 1080 and 3840 × 2160 and the GUI-only checks (Look panel Light, Shadows and Occlusion sections, Place sun, no-normals line) wait for the owner; `wave-n.octree` converted with `--normals` (90 000 points, normal attribute present) — none. `snapshot_look_panel` still passes unchanged (it shows the Classic look, so the new sections are below its crop).

## Plan 04 — Views and path

File: [04-views-and-path.md](04-views-and-path.md)

| # | Task | Model | Status | Commit |
|---|---|---|---|---|
| 1 | Views and folder ids in the scene file | sonnet | done | 7807a03 |
| 2 | Dissolve, colour blend, clip and class fades in the renderer | opus | done | 3c51329 |
| 3 | Path interpolation | opus | done | ba1578c |
| 4 | Path render, resume and ffmpeg | sonnet | done | db017e5 |
| 5 | Views panel and Render path… | sonnet | done | 53ca8a3 |
| 6 | Timeline strip, scrubbed preview, docs and round close | sonnet | done | eff17dd |

### Plan 04 rulings (owner to review)

- R113: Video is made by shelling out to `ffmpeg` on `PATH` (`std::process::Command`, checked with `ffmpeg -version`, run on a background thread) with the spec's exact arguments; the PNG sequence is always written and kept, and is the fallback when `ffmpeg` is absent or fails (the report shows the command) — no new heavy native dependency, the spec names this route — users without `ffmpeg` get frames only and must encode by hand.
- R114: Auto values in a path are resolved per key from the key's camera plus the live engine's stats (visible points, finest spacing); Auto shadow area is the largest per-key value, with visible bounds taken as the union of the bounds of clouds shown in any key — no pre-pass, one fixed shadow-map scale for the whole path (spec 6.2) — Auto X-ray opacity in a path can differ from a still rendered at the same key.
- R115: A solid/see-through cross-fade renders the frame twice (two `StillJob`s) and mixes the two finished 8-bit images on the CPU in linear RGB — no extra accumulation target or shader path — 8-bit rounding in the mix; invisible at video bit depth.
- R116: Easing per step: smoothstep when both ends stop (first key, last key or a held key), `u²(2 − u)` start-only, `1 − (1 − u)²(1 + u)` end-only, linear otherwise; fades use the same eased u — continuous speed into and out of keys that are passed through — speed can still change between consecutive steps of different length or duration.
- R117: The rendered preview shows the nearer mode during a mode cross-fade instead of mixing — the preview accumulates one look — the cross-fade is only seen in the final render.
- R118: Applying a view is not an undo step (like applying a preset); editing the view list and timings is — spec 9 lists only view and path edits — Ctrl+Z after Apply does not restore the previous camera and visibility.
- R119: Scrubbing writes the camera into `scene.camera` and sends fades, class styles and look to the preview only; any camera interaction detaches the playhead — navigation keeps working from the scrubbed pose — the live view briefly shows a scrubbed camera with live visibility.
- R120: Step duration (into a view) and hold are stored on each `ViewDto`; `PathDto` holds only the frame rate — reordering keeps each view's timing and no parallel arrays drift — a reorder moves a step duration with its view.
- R121: The path output folder, name and Resume are not stored in the scene — the still's output file is not stored either — the folder is picked again each session.
- R122: "Colour ranges" interpolate only where a stored value exists; no stored colour mode has a range today (`Scalar` is display-only) — nothing to interpolate — none.
- R123: Each path frame uses a fresh plan 01 `StillJob`, which releases the quality targets after the frame — reuse, no job rework — targets are re-created per frame; add a keep-targets flag if frame time shows it.
- R124: Path sizes round down to even, at least 2 — rounding up could pass the texture limit — one pixel row or column less than asked.

- R125: Folders loaded without an ID carry `UNNUMBERED` (`FolderId(u64::MAX)`) into `CloudTree::from_roots`, which numbers them above the highest saved ID — no `Option` in `Folder` — a hand-edited file with duplicate folder IDs is not rejected; the first folder with the ID wins when a view applies.
- R126: `snapshot` leaves `render_path` `None` and the app sets it after (`self.render_path`, default 16 samples) — keeps the dozen `snapshot` callers unchanged — any new caller that saves must set it too.
- R127: `neutral_fades_are_the_default` is split: `ClipBox::new` in render `types.rs`, `Scene::cloud_views` and `ClassTable::styles` in app `scene.rs` — render cannot see app types — none.
- R128: Every colour-mode blend mixes in linear RGB (both colours decoded, mixed, re-encoded), not only Uniform; the dissolve hash takes the low 32 bits of `CloudKey::id` (not `generation`, which changes on reload); class fades ride the palette as a second `u32` per class (`f32` bits) — one rule, stable across reloads, no new binding — a blend through a dark ramp looks brighter mid-way than an sRGB mix.
- R129: Task 2 real-app check owed: `--screenshot` exited 2 (no frame in 60 s, disconnected session, `vkCreateInstance: Found no drivers`); neutral fades are covered by `real_adapter_neutral_fades_match_plan_03` — run it in a connected session — a live-view regression would go unseen until then.
- R130: `speed_is_constant_inside_a_moving_step` uses four keys, not three: with three keys and no holds each step touches an end key and eases, so only a four-key middle step is linear — the test checks what the plan meant — none.
- R131: `PathFrames::new(views, auto)` drops the plan's `scene` argument (nothing reads it; `state` reads the live scene per frame for cloud, folder and class states) and exposes `timeline` as a public field for Tasks 4 and 6; a clip box present at one key only fades its strength in or out with the box of the other key; `Look` colours lerp directly (they are linear already) — smaller interface — a caller passing a scene must drop it.
- R132: Camera yaw and pitch come from eye − target as the plan says; two near-vertical (top-down) keys with different yaw turn through the tiny horizontal offset of the interpolated direction, which can swing quickly mid-step — no special case — add a yaw lerp for near-pole keys if top-down paths look jerky.
- R133: A path run is its own `PathRun` beside `render_job` (one `StillJob` at a time, two per cross-fade frame); the progress modal, status line, viewport gating and the per-frame class-style push all treat either as busy via `render_busy()` — the still driver stays untouched — two parallel run states to keep in step.
- R134: `start_path_render` refuses with a transient error when there are no views (`PathFrames::state` panics on none), and the video command text always says `ffmpeg` — a path needs at least one view — none.
- R135: Per-frame waits are appended to `name_report.txt` as `frame load_wait_s timed_out budget_limited` lines, and a resumed run appends to the existing file — plan wording left the format open — a stale file keeps old lines.
- R136: View list and timing edits work on a copy of `scene.views` and become one `EditCommand::Views` (`Scene::set_views`) once no drag runs and no text field has focus — one undo step per slider drag or typed value, not per frame — undoing while a field is still focused sees the state before the edit.
- R137: The `Render path…` command only opens the Render tool and scrolls to the path output; the panel button starts the job; the folder defaults to the scene file's folder, so an unsaved scene must pick one — keeps the command side-effect free like `Render still…` — an unsaved scene cannot render until a folder is picked.
- R138: `Panel::Views` is contextual beside `Look` (not closable, not saved in the layout); both share the Output rows through `output_rows`; the `look_panel` snapshot now clicks the Look tab because Views opens last — none.
- R139: Task 6 real-app check owed: `--screenshot` found no Vulkan driver (`vkCreateInstance: Found no drivers`, as R129), so `--render --view "View 2"`, the timeline `--screenshot` and the GUI 2 s path render with and without `ffmpeg` did not run; the harness tests and the `views_panel` snapshot cover the strip and scrub logic — run them in a connected session — a live-GPU scrub or encode regression would go unseen until then.
- R140: The scrub resolves `PathFrames` every frame while a time is set (arcs are 64 samples per step) and detaches when `scene.camera` differs from the camera the scrub wrote, so any camera change (orbit, cube, Apply, undo) leaves the playhead one frame later — no cache, no viewport-side interaction hook (the harness has no engine) — a very long path costs a little CPU per scrubbed frame.

Owed to the owner (spec 11): church renders, a 10-second path without flicker, and timings on the Mac and an integrated-GPU Windows machine; plus the R129 and R139 real-app checks.
