#!/usr/bin/env python3
"""Builds crates/nebula-app/assets/fonts/cirrus-icons.ttf from assets/icons/*.svg.

One-off, by hand, from the repo root:
    pip install picosvg fonttools
    python scripts/build-icon-font.py

picosvg outlines the strokes to fills; fontTools writes the TrueType font.
Metrics follow Phosphor (960 / -64 at 1024) scaled to 256 units per em.
"""
from pathlib import Path

from fontTools.fontBuilder import FontBuilder
from fontTools.pens.cu2quPen import Cu2QuPen
from fontTools.pens.transformPen import TransformPen
from fontTools.pens.ttGlyphPen import TTGlyphPen
from fontTools.svgLib.path import parse_path
from picosvg.svg import SVG

ROOT = Path(__file__).resolve().parent.parent
ICONS = ROOT / "crates/nebula-app/assets/icons"
OUT = ROOT / "crates/nebula-app/assets/fonts/cirrus-icons.ttf"
NAMES = ["section", "normals", "height-above-ground", "cloud-distance", "m3c2", "level"]
UPM, ASCENT, DESCENT = 256, 240, -16


def glyph(name):
    svg = SVG.parse(str(ICONS / f"{name}.svg")).topicosvg()
    pen = TTGlyphPen(None)
    # SVG y runs down; glyph y = ASCENT - svg y.
    tpen = TransformPen(Cu2QuPen(pen, 1.0), (1, 0, 0, -1, 0, ASCENT))
    for shape in svg.shapes():
        parse_path(shape.as_path().d, tpen)
    return pen.glyph()


glyph_order = [".notdef"] + [n.replace("-", "_") for n in NAMES]
cmap = {0xF000 + i: n.replace("-", "_") for i, n in enumerate(NAMES)}
glyphs = {".notdef": TTGlyphPen(None).glyph()}
glyphs.update({n.replace("-", "_"): glyph(n) for n in NAMES})

fb = FontBuilder(UPM, isTTF=True)
fb.setupGlyphOrder(glyph_order)
fb.setupCharacterMap(cmap)
fb.setupGlyf(glyphs)
fb.setupHorizontalMetrics({n: (UPM, 0) for n in glyph_order})
fb.setupHorizontalHeader(ascent=ASCENT, descent=DESCENT)
fb.setupNameTable({"familyName": "Cirrus Icons", "styleName": "Regular"})
fb.setupOS2(sTypoAscender=ASCENT, sTypoDescender=DESCENT, usWinAscent=ASCENT, usWinDescent=-DESCENT)
fb.setupPost()
OUT.parent.mkdir(parents=True, exist_ok=True)
fb.save(str(OUT))
print("wrote", OUT)
