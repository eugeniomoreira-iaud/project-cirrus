# The Nebula brand

## The name

Nebula is Latin for mist or cloud. A point cloud is a cloud of points, and the
mark shows exactly that: a cloud drawn as dots.

## The mark

![The Nebula mark at 512 px](images/brand/nebula-512.svg)

The mark is a white cloud of dots on a rounded blue tile. It has no outline.

- The cloud has two soft lobes on one diagonal, from top right to bottom left,
  that meet at a bright waist. The shape follows bipolar planetary nebulae
  such as NGC 6302 and M2-9.
- Dot size and opacity follow the local density. Dense gas is large and
  opaque, thin gas is small and faint, and the edge dissolves into loose dots.
- Three stars are fixed and fully opaque: one on the waist and one at the tip
  of each lobe.
- The dots are white only. Depth comes from opacity, not from a second colour.

Each size has its own cut, drawn for that size. A small mark is never the big
one scaled down, because that blurs into a grey patch.

| Size | What you see |
|---|---|
| 512 px, 128 px | The full cloud with lobes, waist and halo |
| 64 px, 48 px | The lobes and the waist, with fewer dots |
| 32 px and below | Fewer, larger dots; the mark reads as a lit diagonal mass |

![The 128 px cut](images/brand/nebula-128.svg)
![The 64 px cut](images/brand/nebula-64.svg)
![The 32 px cut](images/brand/nebula-32.svg)
![The 16 px cut](images/brand/nebula-16.svg)

## Colour

| Colour | Hex | Use |
|---|---|---|
| Nebula blue | `#163C8C` | The tile of the mark and the app icon (`NEBULA_BLUE`) |
| Point blue | `#2F6FED` | The accent colour inside the app |
| Gas white | `#FFFFFF` at 100, 65 and 38 % opacity | The dots of the mark |
| Ink | `#14161A` | The wordmark on light backgrounds |

## The wordmark

The name is written "nebula", all lower case, in Roboto Slab Bold with a
tracking of -0.01 em. It has one colour: Ink on light backgrounds, white on
dark ones.

- The wordmark and the mark never replace each other. Do not build the name
  from the mark, and do not use the mark as a letter.
- Horizontal lockup: the mark on the left, the wordmark on the right, centred
  vertically. For example a 64 px mark beside a 44 px wordmark.
- Stacked lockup: the mark above the wordmark, centred. For example a 96 px
  mark over a 36 px wordmark.
- On a dark background the mark keeps its blue tile, and the wordmark is white.

## Clear space and minimum size

Keep a clear margin around the mark of at least a quarter of the tile's corner
radius on every side. This rule is provisional: it has not been tested on the
ragged edge of the cloud.

Below 32 px the lobes and the waist are lost. The 24 px and 16 px cuts still
need a hand-tuned version before they are used as a favicon or a tray icon.

## Do and don't

- Do use the cut made for the size you need.
- Do keep the blue tile and the white dots.
- Do use the wordmark in one colour.
- Don't scale a large cut down or a small cut up.
- Don't recolour the dots, add an outline or change the tile colour.
- Don't stretch or rotate the mark.

## Logo files

The files are in the repository under `docs/design/brand/`: SVG cuts at 512,
128, 64, 48, 32, 24 and 16 px (`nebula-<size>.svg`) and `nebula.ico` for
Windows. A 256 px PNG is also on this site:
[nebula-256.png](images/brand/nebula-256.png).
