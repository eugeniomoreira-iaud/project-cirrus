"""Dev-time generator for the nebula mark (design-system.md section 14).

Run from the repo root:
    python -I docs/design/brand/make_brand.py
Writes nebula-<size>.svg, nebula.ico, crates/cirrus-app/assets/icon-256.png and mark-16@2x.png.
"""

import math
import random
from pathlib import Path

from PIL import Image, ImageDraw

BLUE = "#163C8C"
SEED = 7
AXIS = math.radians(-45)
# size: (dots, optical scale of dot radius); the loose stars use 1.0 above 32 px, 1.4 at 32 px and below.
CUTS = {512: (900, 1.0), 128: (600, 1.0), 64: (330, 1.0), 48: (200, 1.0), 32: (110, 1.9), 24: (60, 1.9), 16: (34, 1.9)}
# (x, y, r): waist star first, then one at each lobe tip.
STARS = [(50, 50, 3.0), (30, 70, 1.3), (70, 30, 1.3)]


def _g(x, y, cx, cy, sx, sy, rot):
    c, s = math.cos(rot), math.sin(rot)
    u, v = (x - cx) * c + (y - cy) * s, -(x - cx) * s + (y - cy) * c
    return math.exp(-0.5 * ((u / sx) ** 2 + (v / sy) ** 2))


def density(x, y):
    """Two lobes along the axis, a bright waist and a faint halo (about 0 to 2.4)."""
    lobes = 0.9 * _g(x, y, 38, 62, 13, 8, -0.8) + 0.9 * _g(x, y, 62, 38, 13, 8, -0.8)
    waist = 1.2 * _g(x, y, 50, 50, 5, 5, 0.0)
    halo = 0.35 * _g(x, y, 50, 50, 24, 20, -0.8)
    return lobes + waist + halo


def dots(size):
    """Dots (x, y, r, alpha) in a 100 x 100 box; gas first, stars last."""
    n, k = CUTS[size]
    rnd = random.Random(SEED)
    out, tries = [], 0
    while len(out) < n and tries < n * 400:
        tries += 1
        x, y = rnd.uniform(12, 88), rnd.uniform(12, 88)
        d = min(1.0, density(x, y))
        if rnd.random() < d**1.2 and d > 0.03:
            out.append((
                round(x, 2),
                round(y, 2),
                round(k * (0.7 + 1.5 * d**0.6) * (0.8 + 0.4 * rnd.random()), 2),
                round(0.3 + 0.7 * d**0.7, 2),
            ))
    ks = 1.0 if size > 32 else 1.4
    return out + [(x, y, r * ks, 1.0) for x, y, r in STARS]


def svg(ds):
    body = "".join(f'<circle cx="{x:g}" cy="{y:g}" r="{r:g}" fill="#FFFFFF" fill-opacity="{a:g}"/>' for x, y, r, a in ds)
    return (
        '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 100">'
        f'<rect width="100" height="100" rx="22" fill="{BLUE}"/>{body}</svg>\n'
    )


def raster(ds, size):
    s, k = size * 4, size * 4 / 100
    img = Image.new("RGBA", (s, s), (0, 0, 0, 0))
    ImageDraw.Draw(img).rounded_rectangle((0, 0, s - 1, s - 1), radius=22 * k, fill=BLUE)
    lay = Image.new("RGBA", (s, s), (0, 0, 0, 0))
    d = ImageDraw.Draw(lay)
    for x, y, r, a in ds:
        d.ellipse(((x - r) * k, (y - r) * k, (x + r) * k, (y + r) * k), fill=(255, 255, 255, int(255 * a)))
    return Image.alpha_composite(img, lay).resize((size, size), Image.LANCZOS)


if __name__ == "__main__":
    assert len(dots(32)) == 110 + 3
    root = Path(__file__).resolve().parents[3]
    brand = root / "docs" / "design" / "brand"
    for size in CUTS:
        ds = dots(size)
        (brand / f"nebula-{size}.svg").write_text(svg(ds), encoding="utf-8")
        print(f"nebula-{size}.svg: {len(ds)} dots")
    ico = [(16, 16), (24, 24), (32, 32), (48, 48), (64, 64), (128, 128), (256, 512)]
    imgs = [raster(dots(c), s) for s, c in ico]
    # Pillow drops sizes larger than the primary image, so save from the 256 one.
    imgs[-1].save(brand / "nebula.ico", format="ICO", sizes=[(s, s) for s, _ in ico], append_images=imgs[:-1])
    raster(dots(64), 256).save(root / "crates" / "cirrus-app" / "assets" / "icon-256.png")
    raster(dots(32), 32).save(root / "crates" / "cirrus-app" / "assets" / "mark-16@2x.png")
