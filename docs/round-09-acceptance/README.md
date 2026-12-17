# Round 09 acceptance (classify)

Status: CPU numbers measured on a machine without a GPU; laptop and 2B+ acceptance owed

## Machine

- CPU: QEMU Virtual CPU version 2.5+, 64 cores / 64 threads
- RAM: 512 GB
- OS: Windows 11 Pro 10.0.26200 (QEMU VM, Q35 chipset)
- GPU: none (Microsoft Remote Display Adapter). This is not the RTX 4050 laptop.
- Commit: ba2edf2 (round 09 merge)
- Date: 2026-12-15
- Criterion medians and release-profile tests, all rows from one session.

## Spec section 9 table

| Operation | Target | Measured here | Accuracy check (target) | Measured accuracy | Laptop / 2B+ |
|---|---|---|---|---|---|
| Ground (CSF) | at least 30 M pts/s | 1 M: 10.5 M pts/s; 10 M: 27.7 M pts/s (MISSED) | total error under 5 % (`ground_scene_error_under_5_percent`, `ground_10m_meets_accuracy` in `tests/ground.rs`) | 400 k scene: 0.56 %; 10 M: 0.90 % (met) | owed |
| Height above ground | at least 50 M pts/s | 10 M: 102 M pts/s (met) | within 1 cm of the terrain function (`hag_is_within_a_centimetre`) | passes (met) | owed |
| Vegetation | at least 5 M candidate pts/s | 1 M: 2.68 M candidate pts/s (0.146 s, 392 k candidates); 10 M: 2.22 M candidate pts/s (1.77 s, 3.92 M candidates) (MISSED) | precision and recall over 90 %, facades excluded (`vegetation_precision_and_recall_over_90_percent`) | precision 97.0 %, recall 97.1 %, walls 0.48 % (met) | owed |
| Contours | 16 M-cell raster under 1 s | 45 ms, 107 contours (met) | vertices within 1 mm, closed contours on a hill (`contour.rs` unit tests) | passes (met) | owed |
| Segment planes | 1,000 planes under 100 ms | 1.5 ms (met) | every synthetic wall, floor, ceiling and roof labelled (`two_storey_building_labels` in `tests/segment.rs`) | 12 of 12 planes (met) | owed |

Commands: `cargo bench -p cirrus-core --bench ground --bench vegetation`;
`cargo test --release -p cirrus-core --test ground --test segment -- --include-ignored --nocapture`;
`cargo test --release -p cirrus-core --lib -- --include-ignored --nocapture sixteen_million thousand_planes`.

Targets missed here: Ground (27.7 M against 30 M pts/s, plan 01 ruling R6) and
Vegetation (2.2 M against 5 M candidate pts/s, plan 02 ruling R17). Nothing was
optimised in this round-close; the laptop run on the 2B+ project decides whether
the misses are real.

## Not measured here

- The 2B+ project, on the reference laptop.
- Orbit p95 during each job, cancel within 500 ms, first progress within 2 s.
- First preview and peak memory beyond budget.

## Owner checks

- On the laptop: `cargo bench -p cirrus-core --bench ground --bench vegetation` and the release tests above.
- Ground, Height above ground and Vegetation on the 2B+ project: throughput from the report phase timings, a manual orbit during each job, cancel, peak memory.
- Real app (`cargo run -p cirrus-app -- --open <octree>`): Ground, Height above ground and Vegetation dialogs, the HAG scalar field, Export contours with the viewport overlay, and Segment planes with Select and Export report.
- Open an exported contours DXF in the owner's CAD tool and check the elevations.

## Desktop run, 2026-12-16

AMD Ryzen 9 7950X (16 cores), 31 GB RAM, NVIDIA RTX 4070 Ti, Windows 11
10.0.26200, commit 1eb61d1. CPU operations, Criterion medians, release
profile. Not the reference laptop or the 2B+ project.

| Operation | Measured | Target |
|---|---|---|
| Ground (CSF) | 1 M: 10.2 M pts/s; 10 M: 18.4 M pts/s | MISSED (30 M pts/s) |
| Height above ground, 10 M | 58 M pts/s | met |
| Vegetation | 1 M: 2.4 M candidate pts/s; 10 M: 1.6 M candidate pts/s | MISSED (5 M) |
| Segment planes, 1,000 planes | 4.1 ms | met |

The ground and segment accuracy tests pass (10 M ground error 0.90 %).
Contour timing was not re-measured. The real-app checks are still owed.

Ground after splitting work inside nodes and dropping the unused statistics
pass (2026-12-17, same desktop): 1 M: 19.2 M pts/s; 10 M: 43.7 M pts/s.
Target of 30 M met at 10 M, missed at 1 M. The 18 ground tests pass.

Vegetation after a faster k-d tree build and parallel region decoding
(2026-12-17): 1 M: 2.50 M candidate pts/s; 10 M: 1.71 M. Target of 5 M missed.
Next lead: each bounded tile is read and indexed twice.
