# Desktop Viewer Implementation Progress

Tracker for the four Round 02 desktop viewer plans. One row per task. Read the
shared contract in [00-overview.md](00-overview.md) before executing anything.

**Round 02 paused at user request:** Plan 01 and Plan 02 Task 1 verified;
Plan 02 Task 2 is next. See [HANDOFF.md](HANDOFF.md) to resume.
`codex/round02` was merged into `main` on 2026-12-09. Plan 02 Task 2 code is
`b234bb5` plus review fixes; only its manual smoke (two clouds, close during
loads, rebuild a shared cache) remains before it counts as done.

Specification: [Desktop viewer](../../specs/round-02/desktop-viewer-design.md).

Point deletion and edited-cloud export remain Round 03. Round 02 covers viewing,
transforms, visual clipping, inspection, measurements, and scene persistence.

**Execution order:** plan 01 → plan 02 → plan 03 → plan 04.
Each plan consumes the preceding runnable application.

## Overall

```
████████░░░░░░░░░░░░ 37.5%   6/16 tasks
```

| Plan | Progress | Done |
|---|---|---|
| 01 viewer | `████████████████████` | 5/5 |
| 02 workflows | `█████░░░░░░░░░░░░░░░` | 1/4 |
| 03 scene tools | `░░░░░░░░░░░░░░░░░░░░` | 0/4 |
| 04 acceptance and handoff | `░░░░░░░░░░░░░░░░░░░░` | 0/3 |

**How to update this file:** when a task's commit lands, set its status to `done`,
paste the short SHA, and record the commit's own timestamp
(`git log --format='%h %ad' --date=format:'%Y-%m-%d %H:%M' -1`). Timestamps are
local time (America/Cayenne, UTC−03:00). Leave a task `todo` until its required
tests, clippy, review, and task-specific gates pass. Describe ongoing work below
its plan table. Then redraw the bars: every bar is 20 cells wide, filled cells =
`round(done / total * 20)`, using `█` for filled and `░` for empty. Update the
overall bar, its percentage and count, and the row for the plan you touched.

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

`████████████████████` 5/5 · File: [01-viewer.md](01-viewer.md) · depends on: Round 01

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

`█████░░░░░░░░░░░░░░░` 1/4 · File: [02-workflows.md](02-workflows.md) · depends on: plan 01

| # | Task | Status | Commit | Completed |
|---|---|---|---|---|
| 1 | Background opening | done | `2f672a0` | 2026-09-06 11:45 |
| 2 | Safe close and rebuild | review fixed; manual smoke pending | `b234bb5` | — |
| 3 | Cloud/display controls | reviewed; manual smoke pending | — | — |
| 4 | Recovery and shutdown | todo | — | — |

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

`░░░░░░░░░░░░░░░░░░░░` 0/4 · File: [03-tools.md](03-tools.md) · depends on: plan 02

| # | Task | Status | Commit | Completed |
|---|---|---|---|---|
| 1 | Transforms, clips, Undo/Redo | todo | — | — |
| 2 | Picking and inspection | todo | — | — |
| 3 | Measurements | implemented; review pending | `2c919f8` | — |
| 4 | Scene persistence | implemented; review pending | `004a0fe` | — |

## Plan 04 — Acceptance and Windows handoff

`░░░░░░░░░░░░░░░░░░░░` 0/3 · File: [04-acceptance.md](04-acceptance.md) · depends on: plans 01, 02, 03

| # | Task | Status | Commit | Completed |
|---|---|---|---|---|
| 1 | Metrics and repeatable orbit | todo | — | — |
| 2 | Performance/lifecycle evidence | todo | — | — |
| 3 | Windows release handoff | todo | — | — |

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

Next: Plan 02 Task 2, safe close and cache rebuild.
All five Plan 01 tasks and final integration review passed their required gates.

Point the session at the plan file and the task number from the first `todo` row
above. Each task section is self-contained: it lists its files, the code, the
test code, the commands with expected output, and its commit. A task's
checkboxes are historical; this synchronized tracker is the completion record.
Reconcile the ongoing-work notes with commits and verification evidence before
resuming. Only one registered checkout exists, so no second tracker copy requires
synchronization.
