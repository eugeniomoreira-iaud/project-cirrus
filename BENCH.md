# Benchmarks

Criterion benchmarks for `cirrus-core`. Run them with:

```
cargo bench -p cirrus-core
```

HTML reports land in `target/criterion/`. Numbers below are the criterion mean;
fill a new row after each run rather than overwriting history.

2026-09-05 machine: Intel Core i9-13900H, 14 cores / 20 logical processors,
51,151,126,528 bytes RAM (47.64 GiB), MSI M450 1TB and WD PC SN560 NVMe,
Windows 11 Home 10.0.26200, rustc 1.98.1 (2026-09-01).

## Definition of done (spec §7)

| Target | Value |
|---|---|
| `Octree::open` | < 50 ms |
| `read_node` of a 50k-point node (page cache warm) | < 2 ms |
| Convert throughput, LAS | >= 3M points/s (plan 04) |
| Convert throughput, LAZ | >= 1.5M points/s (plan 04) |

## Results

| Date | Machine | Bench | Mean | Target | Pass |
|---|---|---|---|---|---|
| 2026-09-04 | TARS, Windows NT 10.0.26200.0, AMD64/x86_64, 20 logical processors | `read_node_50k` | 180.83 µs | < 2 ms | yes |
| 2026-09-04 | TARS, Windows NT 10.0.26200.0, AMD64/x86_64, 20 logical processors | `open_single_node` | 116.32 µs | < 50 ms | yes |
| 2026-09-04 | TARS, Windows NT 10.0.26200.0, AMD64/x86_64, 20 logical processors | `expand_8_proxy_chunks` | 69.548 µs | — (baseline) | n/a |
| 2026-09-05 | i9-13900H, Windows 11, NVMe | `read_node_50k` | 162.26 µs | < 2 ms | yes |
| 2026-09-05 | i9-13900H, Windows 11, NVMe | `open_single_node` | 78.527 µs | < 50 ms | yes |
| 2026-09-05 | i9-13900H, Windows 11, NVMe | `expand_8_proxy_chunks` | 50.382 µs | — (baseline) | n/a |
| 2026-09-05 | i9-13900H, Windows 11, NVMe | `convert/ply_10m` | 2.5951 s (3.8534 Melem/s) | — (PLY baseline) | n/a |

| 2026-09-05 | i9-13900H, Windows 11, NVMe | `read_node_50k` | 154.52 µs | < 2 ms | yes |
| 2026-09-05 | i9-13900H, Windows 11, NVMe | `open_single_node` | 79.783 µs | < 50 ms | yes |
| 2026-09-05 | i9-13900H, Windows 11, NVMe | real LAZ, 289.2M points | 107.079 s (2.7008 M points/s) | >= 1.5 M points/s | yes |

`expand_8_proxy_chunks` has no target yet; it is recorded as the baseline for
the hierarchy-expansion regression gate, which is added once the numbers
stabilise (spec §6).

## 289-million-point LAS run

The repository-local `.pointclouds/THEATRO JOSE DE ALENCAR REV00 1.1 CROP
DEC.las` fixture is LAS 1.2 point format 2: 289,203,828 points and 7,519,299,755
bytes. The release CLI was run with 8 threads while process working set was
sampled every 500 ms.

At `--memory 19G`, the converter rejected the single large chunk because its
conservative reservation was 32,235,693,458 bytes. It exited after 33.298 s,
peaked at 924,061,696 bytes RSS, and published no output.

At `--memory 32G`, conversion completed in 56.201 s (5.146 M points/s), peaked
at 1,367,396,352 bytes RSS (1.273 GiB), and produced 5,786,571,353 bytes across
110,662 nodes at depth 9. A separate release reader pass reopened the output,
decoded every node, and counted all 289,203,828 points.

The same survey was recompressed to a 1,155,936,670-byte LAZ fixture and
converted with 8 threads and `--memory 32G`. Conversion completed in 107.079 s
at 2.7008 M points/s, passing the 1.5 M points/s LAZ target. Sampled peak RSS
was 1.377 GiB. The output held 289,203,828 points in 110,691 nodes at depth 9;
a full reader pass decoded the exact metadata point count.

This is substantial bounded-memory evidence from a real survey dataset.

## 2-billion-point acceptance runs

A deterministic binary PLY containing exactly 2,000,000,000 position-only
points was first generated as 2,000 repetitions of a uniformly distributed
100 x 100 x 100 lattice. The input was 24,000,000,124 bytes. The release CLI
ran with `--memory 19G --threads 8`; process working set was sampled every
500 ms.

Conversion completed in 258.109 s at 7.7487 M points/s. Sampled peak RSS was
0.829 GiB. The output contained 24,000,000,000 bytes of point records plus a
15,523,398-byte hierarchy: 24,015,524,460 bytes total, 672,841 nodes, depth 7.
A separate release reader pass traversed every node, decoded all 24 GB of point
records, and matched 2,000,000,000 decoded points to `metadata.points`.

The exact multi-file requirement was then exercised with eight 250,000,000-point
PLY files totaling 24,000,000,984 bytes. With the same release CLI options and
RSS sampling, conversion completed in 179.760 s at 11.1260 M points/s and
peaked at 2.030 GiB. The output again held 2,000,000,000 points in 672,841 nodes
at depth 7. It occupied 24,015,525,515 bytes. A separate release reader pass
traversed every node and decoded exactly 2,000,000,000 points.

The release reader opened this 2B result 20 times. The first open took
6.029 ms; the median was 2.467 ms, with a 2.104 to 6.029 ms range. This passes
the 50 ms definition-of-done target on the actual acceptance output.

The exact multi-file conversion was repeated after the system reported
38,820,495,360 bytes (36.154 GiB) available. During the run, available memory
fell to 30.938 GiB, below the specified 32 GiB environment ceiling. With
`--memory 19G --threads 8`, conversion completed in 170.921 s at 11.7013 M
points/s and peaked at 2.273 GiB sampled RSS. The output contained exactly
2,000,000,000 points in 672,841 nodes at depth 7, and a separate full reader
pass decoded the same total. Opening this final output took 2.945 ms on the
first attempt and a 2.016 ms median, passing the 50 ms target.

These runs prove the 2B workload stays below both the explicit 19 GiB process
budget and 32 GiB of effective system availability.

## Potree viewer acceptance

On 2026-09-05, output was opened in Potree 1.8 at revision `5636cd4` using
Chrome 152.0.7977.76 with WebGL enabled. The 289,203,828-point LAS output
rendered at the expected scale and position. Potree displayed 1,942,615 points
from 39 visible nodes at the 2-million-point budget, requested hierarchy and
octree data with HTTP range requests, and reported no browser errors. This
visually verifies that hierarchy proxies resolve while deeper nodes load.

The LAS source stores zero in every RGB channel, so a separate 160,000-point
colored surface was converted to check RGB metadata and decoding. Potree used
the `rgba` attribute, displayed all 160,000 points from 41 visible nodes, and
rendered the full red/green/blue gradient without browser errors.
