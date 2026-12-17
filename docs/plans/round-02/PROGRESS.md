# Desktop Viewer Implementation Progress

```
Round 02  🟩🟩🟩🟩🟩⬜⬜⬜⬜⬜  15/28

Plan 01   🟩🟩🟩🟩🟩🟩🟩🟩🟩🟩  5/5
Plan 02   🟩🟩⬜⬜⬜⬜⬜⬜⬜⬜  1/4
Plan 03   ⬜⬜⬜⬜⬜⬜⬜⬜⬜⬜  0/4
Plan 04   ⬜⬜⬜⬜⬜⬜⬜⬜⬜⬜  0/3
Plan 05   🟩🟩⬜⬜⬜⬜⬜⬜⬜⬜  1/4
Plan 06   🟩🟩🟩🟩🟩🟩🟩🟩🟩🟩  8/8
```

Tracker for the four Round 02 desktop viewer plans. One row per task. Read the
shared contract in [00-overview.md](00-overview.md) before executing anything.

**Status 2026-12-09:** every task is implemented and independently reviewed
except Plan 04 Task 2, which needs real-GPU evidence. `codex/round02` was merged
into `main`. Rows marked `smoke pending` passed tests, clippy and code review but
still need the manual GUI check their plan describes. The viewer layout was
redesigned and eye-dome lighting added per
[ui-redesign-design.md](../../specs/obsolete/round-02/ui-redesign-design.md).

Specification: [Desktop viewer](../../specs/round-02/desktop-viewer-design.md).

Point deletion and edited-cloud export remain Round 03. Round 02 covers viewing,
transforms, visual clipping, inspection, measurements, and scene persistence.

**Execution order:** plan 01 → plan 02 → plan 03 → plan 04.
Each plan consumes the preceding runnable application.

## Overall

| Plan | Done | Smoke pending | Open |
|---|---|---|---|
| 01 viewer | 5/5 | 0 | 0 |
| 02 workflows | 1/4 | 3 | 0 |
| 03 scene tools | 0/4 | 4 | 0 |
| 04 acceptance and handoff | 0/3 | 2 | 1 (real-GPU evidence) |
| 05 performance tiers | 1/4 | 3 | 0 (section 8 evidence still owed) |
| 06 uniform density | 8/8 | 0 | 0 |

**How to update this file:** in each task commit set the row's status and short
SHA. A task is `done` only after its tests, clippy, review and its plan's manual
checks pass.

Every task ends with tests passing, clippy clean, and its own commit, so stopping
between tasks always leaves the repo in a working state. Update this tracker
in the task commit before starting the next task.

Planning review reconciled the existing core APIs, graphics dependency versions,
cross-plan interfaces, memory ownership, cancellation, source identity, and
acceptance measurements against the approved spec. Documentation checks cover
task counts, local links, code fences and whitespace. Task 1 provided an empty
native shell; Task 5 now opens and renders existing octrees. No Round 02
large-dataset performance results exist yet.

Delegation: lower-tier subagents handle bounded tasks; the primary agent owns
contracts, coordination, integration, review, and acceptance. Routine messages
use caveman; code and documents use precise normal prose.

---

## Plan 01 — Viewer, streaming, and navigation

5/5 done · File: [01-viewer.md](01-viewer.md) · depends on: Round 01

| # | Task | Status | Commit | Completed |
|---|---|---|---|---|
| 1 | Native shell and camera | done | `bc5d549` | 2026-09-05 23:52 |
| 2 | Fallible reads and budgets | done | `3e1645a` | 2026-09-06 00:01 |
| 3 | Additive streaming | done | `187d799` | 2026-09-06 00:55 |
| 4 | GPU splats and viewport | done | `5857918` | 2026-09-06 10:14 |
| 5 | First usable viewer | done | `116bc94` | 2026-09-06 10:49 |

Task 1 verification: 11 camera tests, a Windows backend check, workspace tests
and clippy, native launch/resize/close, and independent review passed.
Evidence: `target/round02-task1-tests.log`, `target/round02-task1-clippy.log`,
`target/round02-task1-build.log`, `target/round02-task1-window.png`, and its stderr log.
Windows smoke opened the actual Cirrus window, resized twice and closed with
exit code 0. The machine exposes RTX 4050 Laptop and Intel Iris Xe adapters.
Vulkan reported an unavailable optional validation layer; no rendering error
was observed. A shipping-backend regression now prevents the original startup
panic. Numerical regressions cover large-offset pole navigation and finite
extreme fitting. Scratch evidence is local and ignored by Git.

Task 2 verification: 17 reader tests, 7 budget tests, workspace tests and clippy,
and independent review passed. Evidence: `target/round02-task2-tests.log` and
`target/round02-task2-clippy.log`. Corrupt proxy errors are now observable through
`try_children`; the existing `children` API remains available. Shared reservations
retain charges through queued results and release them on cancellation/drop.
Decoded estimates include all supported attributes and allocation overhead.

Task 3 verification: 24 focused tests, workspace tests and clippy, independent
review, and scoped race re-review passed. Evidence: `target/round02-task3-tests.log` and
`target/round02-task3-clippy.log`. The focused suite contains 6 selection tests,
14 real-octree streaming tests, and 4 worker/engine unit tests. Coverage includes
additive ancestors, partial draws, deterministic priority, budget admission and
eviction, generation rejection, shared-reader detach, 65 lossless close events,
corrupt hierarchy recovery on a new lifetime, and a 4,681-node traversal across
bounded iterations. Reads follow the point-budget demand frontier. Decoded and
GPU residency remain distinct; GPU construction and drawing are Task 4.

Review resolved unnecessary whole-cloud reads, lost or unbounded close events,
stale view demand, priority ordering, and late selection publication after GPU
eviction. Ordinary camera updates and completed uploads retain valid prior draws;
per-cloud revision cutoffs suppress stale output after residency removal. These
tests use generated small octrees; they are not large-dataset GPU acceptance.

Task 4 verification: workspace tests, all-target Clippy, and all five ignored
adapter tests passed again on resume. Commit `5857918` includes bounded GPU
completion cleanup, production retirement accounting, partial/full upload pixel
checks, and the documented color convention. Scoped fix-round-2 review approved
spec compliance and task quality. Adapter: NVIDIA GeForce RTX 4050 Laptop GPU,
Vulkan, driver 580.97. Prior native launch/resize/close and composed viewport
smoke passed. Evidence: `target/round02-task4-resume-{tests,clippy,adapter}.log`,
prior `target/round02-task4-{build,adapter}.log`, and window PNG/stderr.
Completion drains release at most eight resources and approximately 8 MiB per
frame, permitting one larger indivisible resource to guarantee progress.
These checks are not large-dataset performance acceptance.

Task 5 verification: 15 app tests, workspace tests, all-target Clippy, locked
release build, and independent spec/quality review passed. Native smoke opened
the 289,203,828-point survey through the file picker and rendered 2,000,000
points with intensity fallback for zero RGB. Orbit, pan, zoom, Fit, point size,
elevation/uniform colors, and Close behaved as expected without a nonresponding
window. Folder opening rendered the 160,000-point RGB gradient with intensity
disabled. Resize to 900x600 and back to 1280x800 passed; app exited with code 0.
Native stderr was empty. Observations: `docs/desktop-viewer.md`. Evidence:
`target/round02-task5-{tests,clippy,build}.log` and native PNG/stdout/stderr files.
This is a functional smoke, not Plan 04 performance/lifecycle acceptance.
Plan 01 integration review is approved after fix `1152701` (2026-09-06 11:04).
Worker notifications now wake the UI for published hierarchy/selection and load
results. The delayed-selection/idle-silence regression, fresh workspace tests,
Clippy, all five GPU tests, release build, and native hide/show/off-screen Fit
smoke passed. Evidence: `target/round02-wakeup-*.log` and
`target/round02-task5-wake-*.png`; native exit code 0. The unused `request_pick`
facade remains deferred to the real picking work in Plan 03 Task 2, before any
UI consumer. Only the original checkout exists.
## Plan 02 — Opening workflows and cloud controls

1/4 done, 3 smoke pending · File: [02-workflows.md](02-workflows.md) · depends on: plan 01

| # | Task | Status | Commit | Completed |
|---|---|---|---|---|
| 1 | Background opening | done | `2f672a0` | 2026-09-06 11:45 |
| 2 | Safe close and rebuild | smoke pending | `b234bb5`, `6598705` | — |
| 3 | Cloud/display controls | smoke pending | `89133f0` | — |
| 4 | Recovery and shutdown | smoke pending | `9ec26e5`, `9b78cd9` | — |

Task 1 verification: 24 app tests, fresh workspace tests, all-target Clippy,
formatting, and independent spec/quality review passed. Scene records now support
multiple clouds through a bounded opening/conversion manager. Filesystem and
canonical path checks run on workers; every source cache reuse/conversion takes
an exclusive path lease. Survey intensity fallback and renderer wake callbacks
remain intact. Deterministic regressions cover cancellation before error terminal
creation and after a failure is buffered; scoped re-review approved both fixes.
Evidence: `target/round02-workflows-task1-fix-{tests,clippy}.log` and the local
Task 1 reports. Native shared-cache lifecycle checks belong to Task 2.

Next: Task 2, shared-cache close/rebuild orchestration and mapped-reader safety.
Its implementer was interrupted at the user's credit-limit stop request before
any tracked edits. Task 2 is not implemented or verified.

## Plan 03 — Scene tools and persistence

0/4 done, 4 smoke pending · File: [03-tools.md](03-tools.md) · depends on: plan 02

| # | Task | Status | Commit | Completed |
|---|---|---|---|---|
| 1 | Transforms, clips, Undo/Redo | smoke pending | `0544868`, `2b48042` | — |
| 2 | Picking and inspection | smoke pending; GPU tests ran on WARP only | `e5543ae` | — |
| 3 | Measurements | smoke pending (1-unit fixture check) | `2c919f8`, `c9f7c93` | — |
| 4 | Scene persistence | smoke pending | `004a0fe`, `2d890cb` | — |

## Plan 04 — Acceptance and Windows handoff

0/3 done, 2 smoke pending, 1 open · File: [04-acceptance.md](04-acceptance.md) · depends on: plans 01, 02, 03

| # | Task | Status | Commit | Completed |
|---|---|---|---|---|
| 1 | Metrics and repeatable orbit | smoke pending | `05040ab`, `8e41da0` | — |
| 2 | Performance/lifecycle evidence | open: needs real-GPU runs (see round-02-acceptance.md) | — | — |
| 3 | Windows release handoff | smoke pending (launch from Explorer) | `a29eceb` | — |

## Plan 05 — Performance tiers and developer log

1/4 done, 3 smoke pending, section 8 evidence owed · File: [05-performance.md](05-performance.md) · spec: [performance-tiers-design.md](../../specs/round-02/performance-tiers-design.md)

| # | Task | Status | Commit | Completed |
|---|---|---|---|---|
| 1 | Draw cap in the engine | smoke pending (orbit on WARP) | `a009829` | — |
| 2 | Tiers, motion cap, Performance setting | smoke pending (combo, deferred rebuild) | `a009829` | — |
| 3 | Developer log | smoke pending (interactive session) | `a009829` | — |
| 4 | macOS CI | done (run 48657103255 green on macos-latest) | `220211e` | 2026-12-10 |

Verification 2026-12-10: gate (fmt, clippy, workspace tests) and every ignored
`cirrus-render` adapter test passed on WARP, including the new draw-cap
residency test. A 25 s run on the TJA drone octree with `--dev-log` detected
Low ("Microsoft Basic Render Driver", Cpu), drew 250,000 points, and logged
startup, cloud_ready and frame records. The log already shows the section 8
stall: `pending_uploads` stayed at 12 at rest with the cap at full. Not yet
done: interactive orbit check, section 8 evidence runs.

Follow-ups from the first WARP test (spec sections 12 and 13): user point
budget, adaptive moving cap, adaptive point size, coarse-first and
frame-scaled uploads. Gate and all ignored `cirrus-render` adapter tests
passed. A 20 s High-tier run on the drone octree loaded 2,000,000 points in
about 6 s with pending uploads draining to 0.

## Plan 06 — Uniform on-screen density

File: [06-uniform-density.md](06-uniform-density.md) · spec: [uniform-density-design.md](../../specs/round-02/uniform-density-design.md)

| # | Task | Status | Commit | Completed |
|---|---|---|---|---|
| 1 | Whole nodes, nearest-point distance, Apple Silicon tier | done | `5c914f9` | 2026-12-10 |
| 2 | Smooth blend at the budget cut | done | `5c914f9` | 2026-12-10 |
| 3 | Even subsets in the packer | done | `5c914f9` | 2026-12-10 |
| 4 | Splat size for partial nodes | done | `5c914f9` | 2026-12-10 |
| 5 | Steady motion draw cap | done | `5c914f9` | 2026-12-10 |
| 6 | Uploads at a full GPU budget | done | `5c914f9` | 2026-12-10 |
| 7 | Evictions keep the cloud drawn | done | `5c914f9` | 2026-12-10 |
| 8 | Upload only the drawn share | done | `5c914f9` | 2026-12-10 |

---

## Milestones

| After | You can |
|---|---|
| Plan 01 task 1 | Launch the native desktop shell |
| Plan 01 task 5 | Open, view, and navigate an existing octree |
| Plan 02 | Convert sources and manage multiple clouds |
| Plan 03 | Transform, clip, inspect, measure, and save scenes |
| Plan 04 | Use the verified Windows release with recorded performance evidence |

## Resuming in a fresh session

Plans 02 to 06 are implemented; the remaining smoke checks and evidence are in the tables above.
All five Plan 01 tasks and final integration review passed their required gates.

Point the session at the plan file and the task number from the first `todo` row
above. Each task section is self-contained: it lists its files, the code, the
test code, the commands with expected output, and its commit. A task's
checkboxes are historical; this synchronized tracker is the completion record.
Reconcile the ongoing-work notes with commits and verification evidence before
resuming. Only one registered checkout exists, so no second tracker copy requires
synchronization.
