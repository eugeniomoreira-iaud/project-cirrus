"""Dev-time generator for the Cirrus ring mark (design-system.md section 14).

Port of the Curl brand board's `ring()`. Run from the repo root:
    python -I docs/design/brand/make_brand.py
Writes ring-<size>.svg, cirrus.ico and crates/cirrus-app/assets/icon-256.png and ring-16@2x.png.
"""

import math
from pathlib import Path

from PIL import Image, ImageDraw

BLUE = "#163C8C"
HALF = math.pi / 3
# key: (R, inner, n, rows, gap, dot, drift, shrink, extra)
_P = {
    "master": (33, 0.62, 520, None, None, 1.9, 11, 0.5, 34),
    "p128": (32, 0.6, 330, None, None, 2.4, 10, 0.45, 22),
    "p64": (31, 0.58, 170, None, None, 3.3, 10, 0.4, 12),
    "p48": (30, 0.6, None, 3, 8.4, 3.1, 11, 0.35, 7),
    "p32": (29, 0.66, None, 2, 10.5, 4.2, 9, 0.3, 4),
    "p24": (28, 0.7, None, 1, 11, 5.4, 8, 0.25, 3),
    "p16": (27, 0.7, None, 1, 14.5, 6.6, 7, 0.15, 2),
}
_KEYS = ("R", "inner", "n", "rows", "gap", "dot", "drift", "shrink", "extra")
P = {k: dict(zip(_KEYS, v)) for k, v in _P.items()}


def _round(v):
    """JS Math.round (half up), not Python's banker's rounding."""
    return math.floor(v + 0.5)


def _q(v):
    return _round(v * 100) / 100


def _rnd(i):
    s = math.sin(i * 12.9898 + 4.1) * 43758.5453
    return s - math.floor(s)


def ring(p, drift=1.0, sector_deg=-45.0, density=1.0):
    """Dots (x, y, r) in a 100 x 100 box; ring points first, loose points last."""
    sector = sector_deg * math.pi / 180
    rows = p["rows"]
    R = p["R"]
    inner = p["inner"] * R
    out = []

    def weight(a):
        d = a - sector
        d = math.atan2(math.sin(d), math.cos(d))
        return 0.5 + 0.5 * math.cos(math.pi * d / HALF) if abs(d) < HALF else 0.0

    def place(r, a, u, i):
        w, rr = weight(a), _rnd(i)
        r2 = r + drift * p["drift"] * w * (rr * 1.1 - 0.15)
        feather = 1 if rows else 1 - abs(2 * u - 1)
        rad = p["dot"] * (1 if rows else 0.55 + 0.6 * feather) * (1 - p["shrink"] * w * rr)
        out.append((_q(50 + r2 * math.cos(a)), _q(50 + r2 * math.sin(a)), _q(rad)))

    if rows:
        for k in range(rows):
            r = (inner + R) / 2 if rows == 1 else inner + (k / (rows - 1)) * (R - inner)
            n = max(6, _round((2 * math.pi * r / p["gap"]) * density))
            for j in range(n):
                place(r, (j + k * 0.5) / n * 2 * math.pi, 0.5, k * 97 + j)
    else:
        n_total = _round(p["n"] * density)
        for i in range(n_total):
            r = R * math.sqrt((i + 0.5) / n_total)
            if r < inner:
                continue
            place(r, i * 2.39996, (r - inner) / (R - inner), i)
    for j in range(p["extra"]):
        a = sector + (_rnd(j + 500) - 0.5) * HALF * 1.2
        r = R + 1 + _rnd(j + 700) * drift * p["drift"] * 0.9
        out.append((
            _q(50 + r * math.cos(a)),
            _q(50 + r * math.sin(a)),
            _q(p["dot"] * (0.35 + 0.3 * _rnd(j + 900))),
        ))
    return out


def svg(dots):
    body = "".join(f'<circle cx="{x:g}" cy="{y:g}" r="{r:g}" fill="#FFFFFF"/>' for x, y, r in dots)
    return (
        '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 100">'
        f'<rect width="100" height="100" rx="22" fill="{BLUE}"/>{body}</svg>\n'
    )


def raster(dots, size):
    s = size * 4
    k = s / 100
    img = Image.new("RGBA", (s, s), (0, 0, 0, 0))
    d = ImageDraw.Draw(img)
    d.rounded_rectangle((0, 0, s - 1, s - 1), radius=22 * k, fill=BLUE)
    for x, y, r in dots:
        d.ellipse(((x - r) * k, (y - r) * k, (x + r) * k, (y + r) * k), fill="#FFFFFF")
    return img.resize((size, size), Image.LANCZOS)


if __name__ == "__main__":
    assert len(ring(P["p32"])) == 32
    assert ring(P["p32"])[0] == (69.5, 50.0, 4.13)

    root = Path(__file__).resolve().parents[3]
    brand = root / "docs" / "design" / "brand"
    for size, key in [(512, "master"), (128, "p128"), (64, "p64"), (48, "p48"), (32, "p32"), (24, "p24"), (16, "p16")]:
        dots = ring(P[key])
        (brand / f"ring-{size}.svg").write_text(svg(dots), encoding="utf-8")
        print(f"ring-{size}.svg: {len(dots)} dots")
    ico = [(16, "p16"), (24, "p24"), (32, "p32"), (48, "p48"), (64, "p64"), (128, "p128"), (256, "master")]
    imgs = [raster(ring(P[k]), s) for s, k in ico]
    # Pillow drops sizes larger than the primary image, so save from the 256 one.
    imgs[-1].save(
        brand / "cirrus.ico",
        format="ICO",
        sizes=[(s, s) for s, _ in ico],
        append_images=imgs[:-1],
    )
    raster(ring(P["p32"]), 256).save(root / "crates" / "cirrus-app" / "assets" / "icon-256.png")
    raster(ring(P["p16"]), 32).save(root / "crates" / "cirrus-app" / "assets" / "ring-16@2x.png")
