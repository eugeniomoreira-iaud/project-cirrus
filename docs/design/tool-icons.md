# Tool icons, revision 2

Status: design, 2026-12-13. Implemented by round 06 plan 02 (updated 2026-12-13). Board: "04 · Icon system & controls", section "Tool icons rev 2" (https://claude.ai/artifact/YcAAGhkZRjwrCC4nM4YdS2#artboard-Icons, artifact version 1797175091-afc3); boards 09 and 10 already draw the new icons. This file overrides the Icon column of section 3 in [toolbars.md](../specs/done/round-06/toolbars.md).

## Rules

- Phosphor regular stays the only icon family: outline, 256 grid, 16-unit stroke (1.5 px at 24 px), round caps and joins, dots as filled circles of radius 12.
- An icon changes only where it read as something else to a surveyor or architect. Another Phosphor glyph is the first choice. A custom glyph is drawn only where no Phosphor glyph fits and no Lucide (ISC), Tabler (MIT) or Material Symbols (Apache 2.0) glyph offered a clearer metaphor to redraw. Searched for section marks, normals, point-cloud distance and spirit levels; none of the three sets has a glyph for them that beats the drawings below, so nothing third-party is redrawn.
- One metaphor per concept, one glyph per command. Where a swap took a glyph from another command, that command moved too (Area takes POLYGON from Plane, Height takes ARROWS_VERTICAL from M3C2, Polyline takes LINE_SEGMENTS from Export section, Thin overlaps takes INTERSECT from Fine align, Detect planes takes STACK_SIMPLE from Thin overlaps).
- Point-cloud commands share one motif: rows of dots stand for clouds (Cloud-to-cloud, M3C2), beside the existing DOTS_NINE (Subsample).

## Changed

16 of 41 tool and command icons change; 6 of them are custom glyphs. Phosphor names are `egui_phosphor::regular` constants (egui-phosphor 0.11, Phosphor 2.1, MIT).

| Group | Tool | Old | New | Source, license | Why |
|---|---|---|---|---|---|
| Select | Plane | `POLYGON` | `PARALLELOGRAM` | Phosphor, MIT | A plane in perspective. The node polygon read as a polygon lasso. |
| Clip | Clip box | `BOUNDING_BOX` | `CUBE_TRANSPARENT` | Phosphor, MIT | A 3D box, not a 2D frame with handles. |
| Clip | Section | `KNIFE` | custom `section` (U+F000) | Custom on Phosphor grid, after the drawing section mark | The architect's section mark: a cut line with view arrows. The kitchen knife said cut, not profile. |
| Measure | Polyline | `PATH` | `LINE_SEGMENTS` | Phosphor, MIT | Straight legs with vertices, as picked. PATH read as a route. |
| Measure | Area | `RECTANGLE_DASHED` | `POLYGON` | Phosphor, MIT | Picked vertices closing a shape. The dashed rectangle read as marquee select. |
| Measure | Height | `ARROW_LINE_UP` | `ARROWS_VERTICAL` | Phosphor, MIT | A vertical dimension. The old arrow read as "move to top". |
| Register | Fine align (ICP) | `INTERSECT` | `MAGNET` | Phosphor, MIT | ICP pulls the moving cloud onto the reference; the Fine align panel already uses MAGNET, so tool and panel share one metaphor. |
| Register | Georeference | `GLOBE_HEMISPHERE_WEST` | `MAP_PIN_AREA` | Phosphor, MIT | A control point on the ground. The globe read as web or language. |
| Filters | Compute normals… | `ARROW_FAT_UP` | custom `normals` (U+F001) | Custom on Phosphor grid | Arrows standing off a curved surface. The fat arrow read as upload. |
| Filters | Thin overlaps… | `STACK_SIMPLE` | `INTERSECT` | Phosphor, MIT | Two scans and their overlap. |
| Classify | Height above ground… | `ARROWS_DOWN_UP` | custom `height-above-ground` (U+F002) | Custom; Phosphor `ARROW_LINE_UP` mirrored (MIT) plus ground hatch | Rise from the ground line. The old pair read as sort. |
| Analyse | Cloud-to-cloud distance… | `GIT_DIFF` | custom `cloud-distance` (U+F003) | Custom; dots as in Phosphor `DOTS_NINE` (MIT) | Two clouds as dot rows and the distance between them. GIT_DIFF read as version control. |
| Analyse | M3C2 distance… | `ARROWS_VERTICAL` | custom `m3c2` (U+F004) | Custom; dots as in Phosphor `DOTS_NINE` (MIT) | The same two clouds with M3C2's projection cylinder. |
| Analyse | Detect planes… | `SQUARES_FOUR` | `STACK_SIMPLE` | Phosphor, MIT | Parallel planes. Four squares read as an app grid. |
| Analyse | Segment planes… | n/a | `BUILDINGS` | Phosphor, MIT | A building: walls, floors, roofs. |
| Analyse | Flatness and verticality | `LINE_VERTICAL` | custom `level` (U+F005) | Custom on Phosphor grid | A spirit level, the builder's check for level and plumb. A bare line read as a divider. |
| Export | Export section… | `LINE_SEGMENTS` | `BLUEPRINT` | Phosphor, MIT | A section leaves as a drawing. |

## Kept

Navigate `HAND`, Lasso select `LASSO`, Move `ARROWS_OUT_CARDINAL`, Rotate `ARROW_CLOCKWISE`, Scale `RESIZE`, Distance `RULER`, Angle `ANGLE`, Inspect point `INFO`, Align by pairs `CROSSHAIR` (pick a target; the pairs dialog's re-pick button uses `CROSSHAIR_SIMPLE`, the same family), Statistical outlier removal `FUNNEL`, Radius outlier removal `CIRCLE_DASHED`, Small-cluster removal `CIRCLES_THREE`, Subsample `DOTS_NINE`, Assign last class `TAG`, Restore all deleted `ARROW_COUNTER_CLOCKWISE`, Ground `MOUNTAINS`, Vegetation `TREE`, Segment walls, floors, roofs `BUILDINGS`, Contours `WAVES`, Compare epochs `CALENDAR`, Export LAS/LAZ `EXPORT`, Export processing report `FILE_TEXT`, Export orthophoto `IMAGE_SQUARE`, Export E57 `FILE_ARROW_UP`, Fit selected `FRAME_CORNERS`.

Not toolbar icons, so nothing to change: the transform History panel keeps `CLOCK_COUNTER_CLOCKWISE`; the matrix dialog opens from a text button ("Matrix…"); the residual map is the "Colour by residual" checkbox with its legend.

## Custom glyphs

Paths on the 256 grid. Strokes are 16 wide with round caps and joins; `dots` are filled.

| Id | Code point | Stroke paths | Filled |
|---|---|---|---|
| `section` | U+F000 | `M32 88H80M104 88H152M176 88H224M48 88V184M24 160L48 184L72 160M208 88V184M184 160L208 184L232 160` | |
| `normals` | U+F001 | `M32 192Q128 128 224 192M128 160V64M104 88L128 64L152 88M80 168L57 100M45 125L57 100L82 113M176 168L199 100M174 113L199 100L211 125` | |
| `height-above-ground` | U+F002 | `M128 184V48M80 96L128 48L176 96M40 184H216M88 184L64 216M144 184L120 216M200 184L176 216` | |
| `cloud-distance` | U+F003 | `M128 84V172M100 112L128 84L156 112M100 144L128 172L156 144` | dots r 12 at x 48, 101, 155, 208 on y 48 and y 208 |
| `m3c2` | U+F004 | `M128 76a32 32 0 0 1 32 32v40a32 32 0 0 1-64 0v-40a32 32 0 0 1 32-32zM128 100V156` | same dots |
| `level` | U+F005 | `M40 88H216a16 16 0 0 1 16 16v48a16 16 0 0 1-16 16H40a16 16 0 0 1-16-16v-48a16 16 0 0 1 16-16zM100 108V148M156 108V148M116 128a12 12 0 1 0 24 0a12 12 0 1 0-24 0` | |

## How custom glyphs ship

As a second icon font, not as images. The rail, flyouts, menus and palette draw icons as text (`&str` constants through `icon_button` and `menu_command`), so a glyph in a font keeps the same anti-aliasing, size, baseline and text colour as Phosphor with no change to those painters. The egui SVG image loader would add `resvg` through `egui_extras`, rasterise each icon per size into a texture, need tinting to follow text colour, and need a separate image path in every painter.

- Source: one SVG per glyph in `crates/nebula-app/assets/icons/`, the paths above, 256 × 256.
- Build, once and by hand: a short Python script in `scripts/` outlines the strokes (`picosvg`, which uses `skia-pathops`) and writes `crates/nebula-app/assets/fonts/cirrus-icons.ttf` with `fontTools.fontBuilder`, units per em 256 and Phosphor's ascent and descent, glyphs at U+F000 to U+F005 (Private Use Area, above Phosphor 2.1's last code point U+EE82). The TTF is committed; the build needs no new crate and no `build.rs`.
- Runtime: the TTF is added to `FontDefinitions` and pushed onto the same font families right after Phosphor, so it acts as a fallback for the six code points. `icons.rs` gains six constants (`SECTION = "\u{F000}"` and so on) beside the Phosphor re-exports.
- License: the glyphs are the project's own. The one derived shape (`height-above-ground` from Phosphor `ARROW_LINE_UP`) is MIT; Phosphor's notice already ships with egui-phosphor.

## Calls for the owner

1. **Fine align becomes MAGNET.** This drops `INTERSECT` from the registration split plan, which is being built on `feat/reg-split`. It is a one-constant change there or after merge.
2. **Clip box becomes a 3D cube.** `BOUNDING_BOX` is what design tools use for a selection frame; a clip box in a point-cloud viewer is a 3D volume.
3. **Detect planes takes STACK_SIMPLE**, which is close to the Scene panel's `STACK`. They never share a surface (Analyse flyout against the icon strip and Window menu); a seventh custom glyph would separate them.
4. **Inspect point keeps INFO.** Photoshop's `EYEDROPPER_SAMPLE` fits the "Measure group as Photoshop" reasoning but reads as colour picking to most users.
5. **Rotate keeps ARROW_CLOCKWISE.** A 3D orbit arrow (after Lucide `rotate-3d`, ISC) would be clearer but adds a seventh custom glyph for a member still queued.
