# Round 11: geometric features as scalar fields

Target release: v0.4.0.

## Goal

Compute per-point geometric features, as CloudCompare's *Compute geometric
features* does, keep them as scalar fields, and let the user style them: pick a
colour ramp and cut the tails of the histogram.

## What already exists

- Scalar field files (`cirrus_core::field`), one `f32` per point, `NaN` = none.
- The `Field` chooser, `Low` / `High` and the histogram with draggable handles
  (`app/fields.rs`).
- Tiled neighbourhoods with a margin (`edits::tiles`, `filter::bounded`), the
  k-d tree in `vegetation.rs`, `pca_eigenvalues` in `convert/normals.rs`.
- Job pattern: `flatness_job.rs` (field file, records, report).
- Fixed-radius neighbours over a tile: `radius_tile` in `edits/filter.rs` (hash
  grid, tile margin equal to the radius). Reuse it; the k-nearest tree in
  `vegetation.rs` and its margin-growing loop are not needed.
- Rendered stills and videos compile `points.wgsl` together with
  `quality.wgsl`, so they follow the viewport colouring.

## Features

With covariance eigenvalues `l1 >= l2 >= l3` of the neighbourhood inside the
radius (the point included), and `e_i = l_i / (l1 + l2 + l3)`:

| Feature | Value | Unit |
|---|---|---|
| Linearity | (l1 - l2) / l1 | |
| Planarity | (l2 - l3) / l1 | |
| Sphericity | l3 / l1 | |
| Anisotropy | (l1 - l3) / l1 | |
| Omnivariance | (e1 e2 e3)^(1/3) | |
| Eigenentropy | -sum e_i ln e_i | |
| Surface variation | l3 / (l1 + l2 + l3) | |
| Verticality | 1 - abs(n_z), n the eigenvector of l3 | |
| Roughness | distance from the point to the plane fitted to its neighbours, itself excluded | m |
| Density | neighbours in the sphere / sphere volume | pts/m³ |
| Signed roughness | Roughness with a sign: positive towards the camera position at Run | m |
| Dip | angle of the fitted plane from horizontal, 0 to 90 | ° |
| Dip direction | azimuth the surface faces, clockwise from +Y, 0 to 360 | ° |
| Intensity anomaly | the point's intensity minus the median intensity of its neighbourhood | |
| Point spacing | distance to the nearest neighbour | mm |

The camera position at Run orients the normal for Signed roughness and Dip
direction, as Flatness does; it is stored with the run, so a rerun from the same
record gives the same values. Dip direction is `NaN` where Dip is under 1°.
Intensity anomaly is `NaN` on a cloud without intensity (its check box is
disabled) and is only comparable within one scan. Point spacing is `NaN` with no
neighbour inside the radius.

A point with fewer than 3 neighbours, or `l1 = 0`, gets `NaN` (Density still
gets its count). Verticality uses the file's Z after the cloud's transform.

## Units and limits

- The radius is in scene metres. A cloud whose transform has a scale is
  searched in its own frame at `radius / scale`; Roughness and Density are
  reported in scene units. Verticality applies the transform's rotation to the
  normal.
- Default radius: 12 times the finest level spacing of the cloud, times its
  scale, rounded to 0.01 m, at least 0.01 m; editable. On a real SLAM scan
  (finest spacing 4.2 mm) 5 times gave 6 neighbours per point and 9 %
  Planarity `NaN`; 12 times (0.05 m) gives 44 and 0.7 %.
- The dialog shows the estimated neighbours per point for the chosen radius and
  warns above 500. It does not forbid a larger radius.
- `0 ln 0` counts as 0 in Eigenentropy.
- A rerun with the same radius adds new fields; the older ones stay, as other
  analyses do.

## Behaviour

- **Analyse > Geometric features…**: the selected cloud, `Radius` in metres,
  one check box per feature, Run. One run computes all ticked features in one
  pass over the neighbourhoods and adds one scalar field per feature, named
  `<Feature> (r=<radius>)`.
- Only eligible points (not deleted, inside the clip) are computed and count as
  neighbours.
- Progress, cancel and the job row work as in the other analyses. Cancel or
  error leaves no field file behind.
- A run entry appears in Results with the parameters and point counts.
- Deterministic: the same input gives the same values at any thread count.

## Display

- **Ramp** chooser beside the histogram: `Blue-red` (current, default), `Grey`,
  `Viridis`, `Rainbow`. The legend and histogram use the chosen ramp. The renderer takes
  the ramp stops from a uniform (`ColorMode::Scalar` gains a ramp field).
- **Hide outside range** check box, off by default. Off: points outside
  `Low..High` draw grey as today. On: they are not drawn and cannot be picked.
  `NaN` points are hidden too.
- Both are saved with the scene. Old scene files open with the defaults.
- The viewport and rendered stills and videos agree.

## Not in this round

Feature values as filters that delete or classify points, several radii in one
run, k-nearest neighbourhoods, custom ramps, export of fields beyond what LAS
export already does.

## Speed

Measured and recorded, no target: candidate points per second for all features
at the default radius on 10 M points, and the mean neighbours per point of that
run.

## Acceptance

- Unit tests on synthetic plane, line and volume: planarity near 1 on a plane,
  linearity near 1 on a line, sphericity near 1 in a filled ball; verticality 0
  on a floor and 1 on a wall.
- Results match a brute-force computation on a small cloud within a tolerance,
  including across a tile border.
- A scene with ramp and hide set round-trips; an older scene loads.
- Gate passes; a `--screenshot` of a real cloud shows a feature field.
