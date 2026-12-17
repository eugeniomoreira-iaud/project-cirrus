# Round 08 acceptance (analyse)

Status: CPU numbers measured on a machine without a GPU; laptop acceptance owed

## Machine

- CPU: QEMU Virtual CPU version 2.5+, 64 cores / 64 threads
- RAM: 512 GB
- OS: Windows 11 Pro 10.0.26200 (QEMU VM, Q35 chipset)
- GPU: none (Microsoft Remote Display Adapter). This is not the RTX 4050 laptop.
- Commit: 3d97067 (plus the `export_las` bench of this commit)
- Date: 2026-12-15
- Criterion medians, release profile, all rows from one session.

## Spec 14 table

| Operation | Target | Measured here | Accuracy check | Laptop |
|---|---|---|---|---|
| C2C, CPU | measured, recorded | 1 M: 5.36 M pts/s; 10 M: 8.81 M pts/s | `distances_match_brute_force_with_ties`, `small_cells_match_brute_force_on_a_surface` (`c2c.rs` unit tests) | owed |
| C2C, GPU | at least 50 M pts/s | `deferred: plan 03` | `deferred: plan 03` | owed |
| M3C2 | at least 200 k core points/s | 1 M: 277 k cores/s; 10 M: 390 k cores/s (met) | analytic tests in `tests/m3c2.rs` (`offset_pair_reads_its_offset`); py4dgeo comparison owed | owed |
| Plane detection | 10 M point scope under 30 s | 13.7 s (met); 1 M: 1.44 s | `room_walls_found` (`tests/planes.rs`) | owed |
| Flatness and verticality | 10 M point selection under 2 s | 1.73 s (met) | `wall_tilt_lean_and_rms` (`tests/plane.rs`) | owed |
| Plane snapping | under 50 ms per pick | 21.5 ms (met) | `corner_of_three_planes` (`tests/snap.rs`) | owed |
| Overlap thinning | at least 20 M pts/s | 1 M: 11.3 M pts/s; 10 M: 42.1 M pts/s (met) | `one_cloud_left_per_voxel` (`tests/thin.rs`) | owed |
| LAS export with fields | at least 20 M pts/s uncompressed | 10 M: 6.89 M pts/s (1.45 s) (MISSED) | `scalar_fields_round_trip_bit_exact` (`tests/export_las.rs`) | owed |

Thinning pts/s counts the points of both clouds (2 n). The 1 M thinning row
runs on one tile, so one thread.

Target missed here: LAS export with fields (6.89 M pts/s against 20 M pts/s).
Nothing was optimised in this round-close; the VM has no GPU, a virtual disk
and a QEMU CPU model, so the laptop run decides whether the miss is real.

## Not measured here

- Orbit p95 during each job.
- Cancel within 500 ms on the laptop.
- First preview, first progress.
- Peak memory.
- The 2B+ project.
- Every GPU row (C2C GPU, plan 03).

## Owner commands

- On the laptop: `cargo bench -p cirrus-core --bench c2c --bench m3c2 --bench ransac_planes --bench plane_fit --bench thin_overlaps --bench export_las`
- The real-app checks of plans 01 to 06 listed in `docs/plans/done/round-08/PROGRESS.md`
  (`cargo run -p cirrus-app -- --open <octree> ...`).
- CloudCompare comparisons of C2C, M3C2, plane fit and plane detection, and the
  py4dgeo comparison of M3C2 on a shared fixture.

## Desktop run, 2026-12-16

AMD Ryzen 9 7950X (16 cores), 31 GB RAM, NVIDIA RTX 4070 Ti, Windows 11
10.0.26200, commit 1eb61d1. CPU operations, Criterion medians, release
profile. Not the reference laptop or the 2B+ project.

| Operation | Measured | Target |
|---|---|---|
| C2C, CPU | 1 M: 3.73 M pts/s; 10 M: 7.58 M pts/s | recorded |
| M3C2 | 1 M: 176 k cores/s; 10 M: 216 k cores/s | met at 10 M, missed at 1 M |
| Plane detection, 10 M | 18.7 s (1 M: 1.45 s) | met |
| Flatness and verticality, 10 M | 2.82 s | MISSED (under 2 s) |
| Plane snapping | 29.5 ms per pick | met |
| Overlap thinning | 1 M: 7.8 M pts/s; 10 M: 25.8 M pts/s | met at 10 M |
| LAS export with fields, 10 M | 4.45 M pts/s; 21.5 M pts/s with parallel encoding (2026-12-17) | met |

C2C against CloudCompare 2.14.0: Almofala drone mesh registered on the SLAM
cloud, 1,763,149 compared and 1,866,890 reference points (sampled), 0.5 m
cutoff, `c2c` of `cirrus-core` (not the app dialog). Unsigned distances.

| Value | Cirrus | CloudCompare |
|---|---|---|
| Matched under 0.5 m | 1,744,709 | 1,744,710 |
| Mean | 0.05894 m | 0.05894 m |
| Median | 0.03650 m | 0.03650 m |
| p75 | 0.05761 m | 0.05761 m |
| p95 | 0.21096 m | 0.21096 m |

Still owed: M3C2, plane fit and plane detection comparisons, py4dgeo, the
real-app checks.

Flatness after running the straightedge lines in parallel (2026-12-17, same
desktop): 10 M: 1.44 s (target under 2 s, met).
