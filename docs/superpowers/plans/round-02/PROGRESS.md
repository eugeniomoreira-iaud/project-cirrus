# Desktop Viewer Implementation Progress

Tracker for the four Round 02 desktop viewer plans. One row per task. Read the
shared contract in [00-overview.md](00-overview.md) before executing anything.

**Round 02 in progress:** Plan 01 Tasks 1–3 verified and committed; Task 4 in progress.
The implementation is on `codex/round02` in the original checkout,
`D:\Git\project-cirrus`. There is no second worktree or tracker copy.

Specification: [Desktop viewer](../../specs/round-02/desktop-viewer-design.md).

Point deletion and edited-cloud export remain Round 03. Round 02 covers viewing,
transforms, visual clipping, inspection, measurements, and scene persistence.

**Execution order:** plan 01 → plan 02 → plan 03 → plan 04.
Each plan consumes the preceding runnable application.

## Overall

```
████░░░░░░░░░░░░░░░░ 18.75%   3/16 tasks
```

| Plan | Progress | Done |
|---|---|---|
| 01 viewer | `████████████░░░░░░░░` | 3/5 |
| 02 workflows | `░░░░░░░░░░░░░░░░░░░░` | 0/4 |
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
between tasks always leaves the repo in a working state. Synchronize and commit
tracker updates under AGENTS.md section 7 before starting the next task.

Planning review reconciled the existing core APIs, graphics dependency versions,
cross-plan interfaces, memory ownership, cancellation, source identity, and
acceptance measurements against the approved spec. Documentation checks cover
task counts, local links, code fences and whitespace. Task 1 provides an empty
native shell; point-cloud opening/rendering remain pending. No Round 02
large-dataset performance results exist yet.

Delegation: lower-tier subagents handle bounded tasks; the primary agent owns
contracts, coordination, integration, review, and acceptance. Routine messages
use caveman; code and documents use precise normal prose.

---

## Plan 01 — Viewer, streaming, and navigation

`████████████░░░░░░░░` 3/5 · File: [01-viewer.md](01-viewer.md) · depends on: Round 01

| # | Task | Status | Commit | Completed |
|---|---|---|---|---|
| 1 | Native shell and camera | done | `bc5d549` | 2026-09-05 23:52 |
| 2 | Fallible reads and budgets | done | `3e1645a` | 2026-09-06 00:01 |
| 3 | Additive streaming | done | `187d799` | 2026-09-06 00:55 |
| 4 | GPU splats and viewport | todo | — | — |
| 5 | First usable viewer | todo | — | — |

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

Task 4 is in its first review fix round. The primary agent's initial
workspace tests, all-target clippy, app build, and four ignored adapter tests
passed. Adapter: NVIDIA GeForce RTX 4050 Laptop GPU, Vulkan, driver 580.97.
Coverage includes pipeline creation, 64x64-to-32x48 resize, completion-based
target release, depth/circle and color pixels, multi-frame uploads, and a minimum
valid GPU budget reaching idle. Point and uniform staging share the frame quota.
Native smoke opened the actual window, resized twice, captured the composed
viewport, and closed with exit code 0. The optional Vulkan validation layer is
unavailable; no rendering error was observed. Evidence:
`target/round02-task4-{tests,clippy,adapter,build}.log` and
`target/round02-task4-window.png` with its stderr log. Independent review found
unbounded synchronous completion cleanup and two tests that did not exercise
production eviction/partial-render behavior. Those findings are being fixed;
covering tests and scoped re-review remain pending. These checks are not
large-dataset performance acceptance.

## Plan 02 — Opening workflows and cloud controls

`░░░░░░░░░░░░░░░░░░░░` 0/4 · File: [02-workflows.md](02-workflows.md) · depends on: plan 01

| # | Task | Status | Commit | Completed |
|---|---|---|---|---|
| 1 | Background opening | todo | — | — |
| 2 | Safe close and rebuild | todo | — | — |
| 3 | Cloud/display controls | todo | — | — |
| 4 | Recovery and shutdown | todo | — | — |

## Plan 03 — Scene tools and persistence

`░░░░░░░░░░░░░░░░░░░░` 0/4 · File: [03-tools.md](03-tools.md) · depends on: plan 02

| # | Task | Status | Commit | Completed |
|---|---|---|---|---|
| 1 | Transforms, clips, Undo/Redo | todo | — | — |
| 2 | Picking and inspection | todo | — | — |
| 3 | Measurements | todo | — | — |
| 4 | Scene persistence | todo | — | — |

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

Next: Plan 01 Task 4, GPU splats, upload accounting, and texture composition.
Initial automated/native gates passed; review fixes and scoped re-review remain pending.

Point the session at the plan file and the task number from the first `todo` row
above. Each task section is self-contained: it lists its files, the code, the
test code, the commands with expected output, and its commit. A task's
checkboxes are historical; this synchronized tracker is the completion record.
Reconcile the ongoing-work notes with commits and verification evidence before
resuming. Only one registered checkout exists, so no second tracker copy requires
synchronization.
