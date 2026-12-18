# Geometric features

**Analyse > Geometric features…** describes the shape of the cloud around each
point and keeps every description as a scalar field you can colour by, as
CloudCompare's *Compute geometric features* does. Use it to tell flat surfaces
from edges and vegetation, to find rough or damaged areas of a wall, or to map
which way the faces of a slope point.

## Run it

1. Select one cloud.
2. Choose **Analyse > Geometric features…**.
3. Set **Radius** and tick the features you want, then click **Run**.

For every point, the features look at the neighbours within **Radius** of it,
in scene metres. The default is 12 times the cloud's finest point spacing,
which gives some 40 to 50 neighbours per point on a typical scan. Under the
radius the dialog shows the estimated neighbours per point; above 500 it warns
that the run will be slow, but it does not stop you.

Deleted points, points of hidden classes and points outside an active clip
box are neither computed nor counted as neighbours; they get no value. Progress and **Cancel** are in the jobs list of the
status line; a cancelled run leaves nothing behind.

Each ticked feature adds one scalar field named after the feature and the
radius, for example `Planarity (r=0.05 m)`. The run appears in
[Results](../results.md) with its parameters, the point counts and the mean
neighbours per point; **Export report…** in its menu saves them. Running again
with another radius adds new fields and keeps the older ones.

## The features

Most features come from the spread of the neighbourhood along its three main
directions. A point with fewer than 3 neighbours gets no value.

| Feature | Reads high on | Unit |
|---|---|---|
| Linearity | edges, cables, thin poles | 0 to 1 |
| Planarity | walls, floors, roofs | 0 to 1 |
| Sphericity | foliage, scattered points | 0 to 1 |
| Anisotropy | anything not scattered evenly | 0 to 1 |
| Omnivariance | volume-filling neighbourhoods | |
| Eigenentropy | disordered neighbourhoods | |
| Surface variation | corners and rough patches | 0 to 1/3 |
| Verticality | walls (1); floors read 0 | 0 to 1 |
| Roughness | distance from the point to the plane fitted to its neighbours | m |
| Signed roughness | Roughness with a sign, see below | m |
| Density | neighbours per cubic metre | pts/m³ |
| Dip | slope of the fitted plane from horizontal | 0 to 90° |
| Dip direction | bearing the surface faces, clockwise from +Y | 0 to 360° |
| Intensity anomaly | point intensity minus the median intensity of its neighbours | |
| Point spacing | distance to the nearest neighbour | mm |

**Verticality** and **Dip** use the scene's Z, after the cloud's transform.

## Which side is positive

Two features need to know which side of a surface is its front. Nebula takes
the camera position when you click **Run**, as
[Flatness and verticality](flatness.md) does, and records it with the run.
Run again from another place and these two features may change sign or
direction.

- **Signed roughness** is positive on the side towards the camera position at
  Run: bumps towards you are positive, dents are negative.
- **Dip direction** on a surface dipping 45° or less is the bearing its upper
  face points to. On a surface steeper than 45°, the face that points towards
  the camera position at Run is taken. A steep slope or wall seen from behind,
  facing away from the camera, therefore reads 180° off. Dip direction has no
  value where Dip is under 1°.

## Intensity anomaly

**Intensity anomaly** is unavailable on a cloud without intensity. Intensity
depends on range and incidence angle, so the values compare only within one
scan: do not compare them across clouds or merged scans.

## Show and style a feature

Choose **Display > Scalar** in the viewport bar and pick the field under
**Field** (see [Navigation and selection](../navigation.md#view-bar)).
Then:

- pick a colour ramp under **Ramp**: Blue-red, Grey, Viridis or Rainbow;
- cut the tails by dragging the histogram handles, or typing **Low** and
  **High**;
- tick **Hide outside range** to stop drawing the points outside Low to High,
  and those without a value, for example to keep only the planar points.

The ramp and the hiding are saved with the scene and with saved views, and
rendered stills and videos show them as the viewport does.
