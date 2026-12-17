# Round 11 plan: geometric features (v0.4.0)

Spec: [geometric-features.md](../../../specs/done/round-11/geometric-features.md).
Run the tasks in order; each ends with the gate from `AGENTS.md` and one commit
that also updates [PROGRESS.md](PROGRESS.md).

## Task 01: engine (`cirrus-core`)

- New `features.rs`: `Feature` enum (15 features, name and unit) and one
  function that computes the requested features over the eligible points and
  writes each through a caller-supplied callback per node, as
  `plane::flatness` does.
- Neighbours as `radius_tile` in `edits/filter.rs` does (`tiles`, `region` with
  margin = radius, hash grid). Sort neighbour indices before the covariance.
- Intensity anomaly needs intensity: give the region an optional intensity,
  loaded only when that feature is ticked, so other filters use no more memory.
- Points within a tile run in parallel; results do not depend on thread count.
- Tests: plane, line, ball, floor and wall values; brute-force match across a
  tile border; cancel returns `Cancelled`.
- Bench `benches/features.rs`: all features, default radius, 10 M points;
  print mean neighbours.

## Task 02: job and dialog (`cirrus-app`)

- `features_job.rs` following `flatness_job.rs`: one `FieldWriter` per feature,
  run and field records, report; partial files removed on cancel or error.
- Dialog from **Analyse > Geometric features…** and the command palette:
  radius (default as the spec says), check boxes, Run. The estimate is
  `π · (radius / spacing)² / 10` neighbours, spacing being the finest level
  spacing times the cloud's scale; the `/ 10` matches one real SLAM cloud
  (6.4 neighbours at 4.7 spacings, 44 at 11.8).
- Run captures the camera position and stores it in the run parameters.
- Tests: job writes one readable field per feature; cancel leaves none; the
  command lists in one menu.

## Task 03: ramps and hiding (`cirrus-render`, `cirrus-app`)

- `ColorMode::Scalar` gains `ramp` and `hide_outside`; ramp stops come from a
  uniform in `points.wgsl`; picking honours hiding.
- Ramp chooser and check box beside the histogram; legend and histogram use
  the ramp; both saved with the scene and with saved views, with serde defaults.
- Tests: scene round trip, old scene loads, GPU ramp and hidden-pick tests
  (`#[ignore]`d; run them locally).

## Task 04: docs, check, release

- `docs/site/src/tools/features.md` in `SUMMARY.md`, saying what the roughness
  sign and dip direction are relative to; README status.
- `--screenshot` of a real cloud showing a feature field.
- Speed row in `docs/round-11-acceptance.md`.
- Version 0.4.0 in `Cargo.toml`, `Cargo.lock` and `CITATION.cff`, gate, push, CI green, `release.yml` dry run, tag `v0.4.0`.
