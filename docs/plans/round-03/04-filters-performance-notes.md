# Filter performance notes (smoke run 2026-12-11)

## What was measured

- Machine: dev Mac, 10 cores, 24 GB. Debug build (`target/debug/cirrus-app`).
- Cloud: `EXTERIOR_COMPLETO__REV02.octree` (drone, exterior of a building): 30 736 350 points, cube edge 46.5 m, hierarchy depth 10.
- Samples: `smoke/mem-20261211-091202.csv`. One filter run, 09:12:36 → about 09:14:45 (about 2 min 10 s):
  - 09:12:41: CPU about 830 %, RSS 0.7 GB. This is the eligible-count pre-pass, which runs on rayon's global pool (10 threads).
  - 09:12:47 → 09:14:40: CPU steady at about 400 %, RSS 1.4 → 2.8 GB. These are the filter tiles, on the 4-thread `FILTER_THREADS` pool.
  - After 09:14:50: CPU about 12 %, RSS back to 1.1–1.3 GB.
- Peak RSS 2.78 GB. That includes the renderer's caches; the idle baseline is about 0.3 GB before the cloud loads.
- `app-*.log` holds a single line. The filter code logs nothing, so we cannot tell which filter ran or how long each phase took.

## Finding 1: the default scale is about 15× too small (largest effect)

`default_filter` uses `s = level_spacing(hierarchy.depth)` = 0.363 / 2¹⁰ = **0.35 mm**. A probe on this cloud (scratchpad `probe`, nearest neighbour inside sampled leaf nodes) gives:

- Points per level: L4 3.6 M, L5 7.9 M, **L6 10.3 M**, L7 4.4 M, L8 2.3 M, L9 0.8 M, L10 1 519 points. The depth is set by a handful of deep points.
- Real nearest-neighbour distance: p10 1.1 mm, **median 5.3 mm**, p90 18 mm. That matches the level that holds the most points: L6 spacing = 0.363 / 64 = 5.7 mm.

So the defaults are:
- ROR r = 1.4 mm, N = 4. Most points have fewer than 4 neighbours within 1.4 mm, so most of the cloud becomes a hit.
- Small cluster v = 0.7 mm, M = 50. About one voxel per point, so components are tiny and nearly every point is a hit.
- SOR is unaffected (no length parameter).

Huge hit sets are slow everywhere downstream: Members storage, the select fold, highlighting and reloading millions of points, and Delete. **Fix:** take `s` from the level with the most points (cheap: node `num_points` per level, already in the hierarchy), or from a sampled median nearest-neighbour distance. One function in `filter_info.rs`. Its test should use a cloud whose deepest level is sparse.

## Finding 2: the cloud is read 3–4 times per run

1. `run_filter` pre-pass: reads and decodes every node only to count eligible points for progress.
2. The filter tiles: every node overlapping a tile plus its margin. Margin overlap means nodes near tile faces are decoded several times.
3. SOR only: pass 2 reads all the tile regions again.
4. The `select` fold, after the filter: reads every node again to fold the hits.

**Fixes, by gain and cost:**
- Drop the pre-pass. Use the sum of `num_points` as the progress total, and let `Finished` close the bar. One read fewer.
- Skip the fold when the spec is a plain `Add(Filter)` replace: the filter hits already are the selection (eligibility was applied by the filter). One read fewer for the common case.
- Cache decoded nodes across tiles and passes (a small LRU keyed by node, sized from the CPU budget). This removes the margin re-reads and SOR's second read.

## Finding 3: parallelism is fixed at 4 threads

CPU sat at 400 % on a 10-core machine, because `FILTER_THREADS = 4` is a fixed safety cap (about 300 MB per tile). **Fix:** derive it from the memory probe, `threads = clamp(cpu_bytes / bytes_per_tile, 1, cores)`, so that big machines use all their cores and small ones stay safe. This also meets the cross-platform rule (never size to the dev Mac). Smaller tiles (`TILE_POINTS` of 1–2 M) give the same memory with more threads and better load balance.

## Finding 4: per-point cost in the inner loops

- The voxel hash uses SipHash. An Fx-style hasher (about 10 lines, no new dependency) measured −47 % for ROR and −14 % for SOR in review.
- `RegionPoint` holds an `Arc<str>` per point (refcount traffic, 48 B). Store a node index (`u32`) per point and keep the names in a side table.
- Small cluster: with a small v, voxels ≈ points, so there are 13 hash lookups per voxel. A sorted-key or dense grid per tile would avoid the hashing.
- SOR: one far outlier makes its whole tile regrow its margin (the `ponytail:` note). Redo only the unresolved points, each with its own small region.

## Finding 5: the debug build exaggerates everything

The smoke run is unoptimised; release is typically 5–20× faster for this kind of loop. Measure in release before tuning: `cargo run --release -p cirrus-app`. Optionally add `[profile.dev.package.cirrus-core] opt-level = 2` so that debug runs stay usable.

## Instrumentation to add first

Without numbers per phase, tuning is guesswork. In `run_filter` and the app job, add `log::info!` lines for:
- the filter kind and parameters, the tile count and the eligible count;
- each phase's duration (count, tiles or SOR pass 1 and 2, select fold);
- the hit count and the peak region size (points).

Then rerun `smoke/run.sh` in release on this cloud.

## Suggested order

1. Instrumentation, and a release measurement on this cloud.
2. Fix the default scale (finding 1). It is a correctness and usability fix too: today's defaults flag most of the cloud.
3. Drop the pre-pass, and skip the fold for a plain filter selection (finding 2, first two bullets).
4. Size the threads from memory (finding 3).
5. Fx hasher and node index per point (finding 4).
6. Node cache and SOR per-point regrowth, only if the numbers still ask for them.

Items 1–3 are small and could go on `feat/filters` before the merge. Items 4–6 are a follow-up plan (round 03, plan 04b) with spec and plan, per AGENTS.md §8.
