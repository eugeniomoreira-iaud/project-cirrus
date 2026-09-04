# Benchmarks

Criterion benchmarks for `cirrus-core`. Run them with:

```
cargo bench -p cirrus-core
```

HTML reports land in `target/criterion/`. Numbers below are the criterion mean;
fill a new row after each run rather than overwriting history.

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

`expand_8_proxy_chunks` has no target yet; it is recorded as the baseline for
the hierarchy-expansion regression gate, which is added once the numbers
stabilise (spec §6).

Benches added by later plans: `convert.rs` (10M synthetic points, plan 04).
