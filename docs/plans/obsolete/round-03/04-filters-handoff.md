# Handoff — plan 04 (noise filters), owner smoke check

> Historical. `feat/filters` was merged into `main` in `1cd85ed`.


> Committed copy for work on another machine. The `.superpowers/` ledger, task reports and smoke logs are gitignored and stay on the Mac. Companion notes: [performance](../../done/round-03/04-filters-performance-notes.md), [citations](../../done/round-03/04-filters-citations.md). On Windows, start the app with `cargo run -p cirrus-app` (add `--release` for timing).
Written 2026-12-11. Read this first, then `progress.md` in this folder.

## State

- Branch `feat/filters`, HEAD `5b7ab5b`. Not merged into `main` (`69728d6`), nothing pushed. Sole developer: no pull requests.
- Plan: `docs/plans/done/round-03/04-filters.md`. All six tasks implemented, reviewed per task, then reviewed as a whole branch ("ready for owner smoke").
- `docs/plans/done/round-03/PROGRESS.md`: plan 04 rows 1–5 done; row 6 says `smoke pending`.
- Gate passes: `cargo fmt --all --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace`. Ignored tests also pass, except the two `potree_compat` tests, which need an external fixture that is not present (pre-existing).

## Commits on the branch

| SHA | What |
| --- | --- |
| eabaa93 | plan 04 doc |
| 309e95a | T1 filter selection shape (`LayerKind::Filter`, `FilterHits` in `select`) |
| 0f78d55 | T2 tiles and regions (`edits/tiles.rs`) |
| 121b4ab, 9245aba | T3 ROR + SOR (`run_filter`), then hardening (param validation, per-tile hit grouping, k-select) |
| 21fa71a, d7fada4 | T4 small-cluster removal (union-find; hit iff region count < M) |
| 11c0e4c, 999ae31 | T5 filter jobs in the app, result cache, shared core `eligible()` |
| e9b6809, 76b7bab | T6 records (`edits/filter_info.rs`), dialog (`app/filter_dialog.rs`), Filters and Help menus |
| 5b7ab5b | cap concurrent filter tiles at 4 (`FILTER_THREADS`), peak about 1.2 GB |

The PROGRESS-row commits (`docs: record plan 04 task N commit`) sit between them.

## Smoke check in progress

Started 2026-12-11 09:12 by `.superpowers/sdd/04-filters/smoke/run.sh` (debug build). It records:
- `smoke/app-<timestamp>.log`: the app's stdout and stderr, with `RUST_LOG=cirrus_*=debug` and `RUST_BACKTRACE=1`. The last line is `exit <code>`.
- `smoke/mem-<timestamp>.csv`: resident memory (MB), CPU % and thread count every 2 s.

Rerun it from the repo root with `.superpowers/sdd/04-filters/smoke/run.sh` (a new timestamped pair each time). It is a debug build, so filters run several times slower than in release.

What the owner checks (plan task 6, step 5):
1. Run each filter on a real scan; the hits highlight as the pending selection.
2. Alt+Run with Radius outlier removes part of a Statistical outlier selection.
3. Delete gives a `Deleted — Statistical outlier #N` row.
4. Help → Filters… lists all three filters with their citations.
5. Toggling a class while a filter selection is pending recomputes the filter.
6. Watch memory during Statistical outlier on a large scan (see the first risk below).

## Next steps

1. Read the newest `smoke/app-*.log` (panics, `Failed` events, errors) and `smoke/mem-*.csv` (peak RSS, and whether it rises during a filter run). Ask the owner what passed or failed.
2. If the smoke check passes: set PROGRESS plan 04 row 6 to done, commit, then merge `feat/filters` into `main` (no fast-forward, as plan 03 was merged). Do not push unless asked.
3. If it fails: debug with `superpowers:systematic-debugging`; fixes go on `feat/filters` with the gate.
4. Then write plan 05 (LAS export), one plan at a time (AGENTS.md §8). The `filter_info` records feed its processing report.

## Performance (read `performance-notes.md`)

The owner found some filters heavy in the smoke run. Main finding: the default `s` (spacing at the deepest level, 0.35 mm) is about 15× smaller than the real point spacing (median 5.3 mm) on the 30.7 M-point test cloud, so ROR and small-cluster defaults flag most of the cloud. Other costs: 3–4 full reads per run, a fixed 4-thread cap, and SipHash. The suggested order is at the end of the notes.

## Known risks and leftovers (owner's call)

- **SOR tile regrowth:** one far outlier makes its whole tile double the margin until it is reached, possibly up to most of the cloud. With 4 tiles at once this can still use a lot of memory. Upgrade path (`ponytail:` note in `filter.rs`): redo only the unresolved points.
- **Extra read:** `run_filter` reads the whole cloud once just to count eligible points for progress. For large clouds the status sits at 0 % meanwhile.
- **Lasso refinement:** Shift/Alt lasso on a filter selection skips the loaded-node pass, so there is no instant feedback, even when the filter hits are cached.
- **Status text:** the status shows `Filtering — p %` even when the filter came from the cache.
- **Run label:** the Run button reads `▶ Run`; the plan's copy says `Run`.
- **Determinism:** SOR μ and σ are summed in tile order, so a point exactly on the threshold could flip with a different tile size (theoretical).
- **Duplicated matching:** "is this a filter op" is matched in three places (core `select.rs`, app `edits.rs` `filter_specs`, `scene.rs`).
- **Citation swap:** the TU München thesis page sits behind a bot check, so the thesis citation was replaced by Rusu, *KI – Künstliche Intelligenz* 24(4), 2010 (verified). See `citations-verified.md`.
- **From plan 03b:** the Windows (DXGI), Linux (Vulkan) and Intel-Mac (Metal) video-memory probes have never run on real hardware.
