# cirrus-core Implementation Progress

Tracker for the four `cirrus-core` plans. One row per task. Read the shared
contract in `2026-09-04-cirrus-core-00-overview.md` before executing anything.

**Active implementation:** branch `codex/plan04`, worktree `.worktrees/plan04/`
relative to the repository root. These rows include verified work on that
unmerged branch and are synchronized with the original checkout's tracker.
Plan 04 tasks 1–9 are complete. Task 10 automated work is committed in
`4831c75`: 196 tests passed, 4 ignored, clippy clean, both ignored Potree checks
passed, and benchmarks are recorded. Final integration review and the Potree
viewer check passed. A 2B-point multi-file run stayed under the 19 GiB process
budget; the literal 32 GiB hardware repetition remains.

**Execution order:** plan 01 → (plan 02 ∥ plan 03) → plan 04.
Plans 02 and 03 both depend only on plan 01, so they can run in parallel.

## Overall

```
███████████████████░  97%   30/31 tasks
```

| Plan | Progress | Done |
|---|---|---|
| 01 format and reader | `████████████████████` | 9/9 |
| 02 point sources | `████████████████████` | 7/7 |
| 03 indexer and sampler | `████████████████████` | 5/5 |
| 04 pipeline and CLI | `██████████████████░░` | 9/10 |

**How to update this file:** when a task's commit lands, set its status to `done`,
paste the short SHA, and record the commit's own timestamp
(`git log --format='%h %ad' --date=format:'%Y-%m-%d %H:%M' -1`). Timestamps are
local time. Leave a task `todo` until its tests and clippy are both green. Then
redraw the bars: every bar is 20 cells wide, filled cells =
`round(done / total * 20)`, using `█` for filled and `░` for empty. Update the
overall bar, its percentage and count, and the row for the plan you touched.

Every task ends with tests passing, clippy clean, and its own commit, so stopping
between tasks always leaves the repo in a working state.

---

## Plan 01 — Workspace, format types, reader

`████████████████████` 9/9 · File: `2026-09-04-cirrus-core-01-format-reader.md` · depends on: nothing

| # | Task | Status | Commit | Completed |
|---|---|---|---|---|
| 1 | Toolchain and workspace scaffold | done | `b3d6912` | 2026-09-04 01:30 |
| 2 | `format/node.rs` — node ids, boxes, node snapshot | done | `ad9c159` | 2026-09-04 01:33 |
| 3 | `format/metadata.rs` — metadata.json, fingerprints, quantizer | done | `dfe99f7` | 2026-09-04 01:38 |
| 4 | `format/hierarchy.rs` — records, chunking, `encode_hierarchy` | done | `354536c` | 2026-09-04 01:41 |
| 5 | `format/layout.rs` — byte layout of one point record | done | `781c956` | 2026-09-04 01:46 |
| 6 | `reader/node_data.rs` — deinterleave one node | done | `823b0d8` | 2026-09-04 01:51 |
| 7 | `reader/octree.rs` — open, lazy hierarchy, read, traverse | done | `f0ad696` | 2026-09-04 07:07 |
| 8 | PotreeConverter compatibility fixture (read direction) | done | `3c03091` | 2026-09-04 08:11 |
| 9 | Read benchmarks and `BENCH.md` | done | `102f980` | 2026-09-04 08:30 |

## Plan 02 — Point sources

`████████████████████` 7/7 · File: `2026-09-04-cirrus-core-02-sources.md` · depends on: plan 01

| # | Task | Status | Commit | Completed |
|---|---|---|---|---|
| 1 | Source abstraction — `SourceInfo`, `PointBatch`, `PointSource`, `AttributeSet` | done | `b639f60` | 2026-09-04 10:27 |
| 2 | Shared test fixture writers | done | `f93275a` | 2026-09-04 10:34 |
| 3 | `LasSource` — LAS/LAZ reader and Extra Bytes VLR parser | done | `d3ca380` | 2026-09-04 11:34 |
| 4 | `E57Source` — per-scan pose, posed bounds union | done | `d6d58ba` | 2026-09-04 11:41 |
| 5 | `PlySource` — own PLY reader, binary and ASCII paths | done | `ad645ef` | 2026-09-04 12:12 |
| 6 | `open_source` extension dispatch | done | `931a3ec` | 2026-09-04 14:00 |
| 7 | Cross-format attribute intersection with a captured warning | done | `6d601f1` | 2026-09-04 14:33 |

## Plan 03 — Chunk indexer and sampler

`████████████████████` 5/5 · File: `2026-09-04-cirrus-core-03-indexer.md` · depends on: plan 01

| # | Task | Status | Commit | Completed |
|---|---|---|---|---|
| 1 | Occupancy grid | done | `62584c1` | 2026-09-04 14:43 |
| 2 | `ChunkNode` and top-down split | done | `9ef6d18` | 2026-09-04 19:55 |
| 3 | Bottom-up sampling and `index_chunk` | done | `d6abc08` | 2026-09-04 20:12 |
| 4 | Property-based invariants | done | `64ffd2c` | 2026-09-04 20:31 |
| 5 | Wire-up and quality gate | done | `955f1bb` | 2026-09-04 20:36 |

Plan 03 verification: all 98 regular tests pass, clippy is clean, the ignored
million-point release sweep passes, and the external Potree reader fixture
passes. The property test also detects deliberately duplicated lifted records.
Task documents remain unchanged; this tracker is the completion record.

## Plan 04 — Converter pipeline and CLI

`██████████████████░░` 9/10 · File: `2026-09-04-cirrus-core-04-pipeline-cli.md` · depends on: plans 01, 02, 03

Implementation handoff from Plan 03 final review:

- Memory accounting must include record stride and actual temporary buffers.
  The planned fixed 32 bytes per point is smaller than even a split of standard
  20-byte records (approximately 41 bytes per point, excluding tree overhead).
- A custom spacing option must affect actual sampling consistently with
  metadata. The current 128³ grid samples at node edge / 128 regardless of a
  metadata-only override.
- Source header counts are estimates for pipeline progress. In particular, E57
  reports scan records while its reader emits valid Cartesian points; final
  metadata must count the points actually streamed.

| # | Task | Status | Commit | Completed |
|---|---|---|---|---|
| 1 | Progress reporting and cancellation | done | `1b091bf` | 2026-09-05 08:51 |
| 2 | Pass 1 — bounds, scale and spacing | done | `92a5066` | 2026-09-05 09:00 |
| 3 | Pass 2 — chunking sources into a grid of temp files | done | `ed05502` | 2026-09-05 10:04 |
| 4 | Serial `octree.bin` writer thread | done | `5561146` | 2026-09-05 10:36 |
| 5 | Pass 3 — memory-gated parallel chunk indexing | done | `1c26700` | 2026-09-05 11:26 |
| 6 | Pass 4 — upper tree, hierarchy and finalize | done | `842765a` | 2026-09-05 11:36 |
| 7 | `convert()` orchestration and integration tests | done | `b337853` | 2026-09-05 12:25 |
| 8 | Cache policy | done | `85f4809` | 2026-09-05 12:59 |
| 9 | `cirrus-convert` CLI | done | `454559c` | 2026-09-05 13:33 |
| 10 | Convert benchmark, Potree compatibility docs, done criteria | todo | | |

Latest verification (task 7): 182 tests passed, 2 ignored; clippy clean.
Independent task review passed. Memory accounting covers record stride,
temporary buffers, retained capacities, writer buffers, and cell metadata.
The 200,000-point test verifies exact record preservation across written
descendants and retained roots. Process RSS includes additional runtime and
allocator overhead outside this conservative allocation model.
The upper tree preserves empty chunk roots needed for grafting, moves records
through acknowledged writes, resolves hierarchy ranges, and publishes last.
End-to-end tests cover five source formats, exact record multisets, configurable
spacing, bounded memory, local thread pools, cancellation, forced replacement,
and canonical output/partial containment. Independent review passed.

Task 8 cache validation now expands every hierarchy proxy, rejects repeated
proxy ranges, and validates all node byte ranges before reuse. Focused cache
tests: 10 passed, 1 ignored worker. Full suite: 192 passed, 3 ignored; clippy
clean. Independent final review passed.

Task 9 adds the `cirrus-convert` CLI, binary size parsing, pass progress bars,
documented Ctrl-C behavior, and process smoke tests including `--force` and
usage-error exits. Full suite: 196 passed, 3 ignored; clippy clean. Independent
review passed.

Task 10 automated evidence is in `4831c75`. The 10M PLY benchmark measured
3.8534 Melem/s; reader targets pass; both Potree compatibility directions pass.
A 289,203,828-point LAS converted in 56.201 s at 5.146 M points/s with sampled
peak RSS of 1.273 GiB, and a full reader pass decoded the same point total.
Independent task and Plan 04 integration reviews passed. Potree 1.8 revision
`5636cd4` rendered the 289,203,828-point output at the expected scale and loaded
39 hierarchy nodes without errors. A 160,000-point RGB fixture rendered its
full color gradient through the `rgba` path. Eight 250,000,000-point PLY files
converted in 179.760 s at 11.1260 M points/s with 2.030 GiB sampled peak RSS
under `--memory 19G`; a full reader pass decoded all 2,000,000,000 points across
672,841 nodes. The actual 2B result opened in 6.029 ms on its first measured
release run, under the 50 ms target. The host has 47.64 GiB RAM, so the
specified repetition on a literal 32 GiB machine remains open and Task 10 stays
`todo`. Fresh Criterion means are 154.52 µs for `read_node_50k` and 79.783 µs
for `open_single_node`; both reader targets pass. The 289,203,828-point survey
recompressed as LAZ converted at 2.7008 M points/s, passing the 1.5 M points/s
LAZ target, and a full reader pass recovered every point.

The laptop has one 32 GiB and one 16 GiB memory module. The remaining hardware
gate can be exercised by a separate one-time Windows boot with 16,384 MiB
removed from OS availability, using Microsoft's documented low-memory test
method. Preparation and cleanup scripts are available under the ignored
`.pointclouds/` directory. Creating the boot entry requires administrator
approval and a restart; the normal boot entry remains unchanged and default.

---

## Milestones

| After | You can |
|---|---|
| Plan 01 task 7 | Open any Potree 2.0 octree and read its points |
| Plan 01 task 9 | Reader is benchmarked against the under-50-ms open target |
| Plan 02 | Read LAS, LAZ, E57 and PLY into a common point batch |
| Plan 03 | Build and sample an octree for one chunk in memory |
| Plan 04 task 7 | Convert a real file end to end and reopen the result |
| Plan 04 task 10 | Definition of done in spec section 7 is met |

## Resuming in a fresh session

Point the session at the plan file and the task number from the first `todo` row
above. Each task section is self-contained: it lists its files, the code, the
test code, the commands with expected output, and its commit. A task's
checkboxes are historical; this synchronized tracker is the completion record.
