# Round 11 acceptance (geometric features)

Status: measured on the desktop; laptop and 2B+ project runs owed.

## Machine

- CPU: AMD Ryzen 9 7950X, 16 cores / 32 threads
- RAM: 32 GB
- GPU: NVIDIA GeForce RTX 4070 Ti
- OS: Windows 11 Pro 10.0.26200
- Date: 2026-12-17

## Speed

The spec sets no target; it asks for the rate and the mean neighbours per
point.

| Run | Points | Radius | Mean neighbours | Features phase | Rate |
|---|---|---|---|---|---|
| Bench `features/all_10m` (synthetic terrain, all 15 features) | 10 M | 0.2 m, fixed | 303.1 | 7.65 s (Criterion median) | 1.31 M pts/s |
| App job on `slam001` (real SLAM scan, 15 features), cold disk cache | 19.0 M | 0.05 m, the dialog default | 44.3 | 14.6 s (eligible 2.8 s, write 0.1 s, total 17.8 s) | 1.31 M pts/s |
| Same, run again with a warm cache | 19.0 M | 0.05 m | 44.3 | 9.2 s (total 12.2 s) | 2.06 M pts/s |

The bench uses a fixed 0.2 m radius, because the dialog default (12 finest
level spacings) is about 1 mm on the synthetic scene, far below its 0.04 m
point spacing. Its neighbourhoods are therefore about 7 times larger than at
the default radius on a real scan. The app job runs at the dialog default.

The app job on 19.0 M points wrote 15 field files, 1.14 GB in all, into the
temporary folder (`%TEMP%\cirrus-fields`). Saving the scene copies them into
the scene's edits folder.

Commands: `cargo bench -p cirrus-core --bench features`; the app job ran from
a temporary release-mode test that opens the cloud, runs the job as the dialog
does and saves a scene (removed afterwards).

## Real-app checks

- `cargo run --release -p cirrus-app -- --open-scene <scene> --screenshot
  <png> --screenshot-after 20`: the viewport shows `slam001` coloured by
  `Planarity (r=0.05 m)` with the Viridis ramp, and the legend names the field
  and the ramp.
- `--render <png> --view feat` on the same scene, where the saved view shows
  `Verticality (r=0.05 m)` with the Rainbow ramp while the scene shows
  Planarity: the still draws Verticality in Rainbow (roofs blue, walls red) on
  its first render, so stills from saved views follow the view's field.

## Owed

- The reference laptop and the 2B+ project.
- Orbit p95 during the job, cancel within 500 ms.
