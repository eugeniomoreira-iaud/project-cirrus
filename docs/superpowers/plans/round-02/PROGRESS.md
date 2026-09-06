# Round 02 progress

**Location:** `codex/round02`, `D:\Git\project-cirrus`; original checkout, no second worktree.
**Stage:** Plan 01 Tasks 1–3 verified and committed; Task 4 in progress.
**Implementation:** 3 / 16 tasks complete (18.75%). `[###-----------------]`

Specification: [Desktop viewer](../../specs/round-02/desktop-viewer-design.md).
Execution contract and coverage: [Overview](00-overview.md).

Point deletion and edited-cloud export remain Round 03. Round 02 covers viewing,
transforms, visual clipping, inspection, measurements, and scene persistence.

| Plan | Task | Status | Implementation commit / timestamp | Evidence |
|---|---|---|---|---|
| [01](01-viewer.md) | 1. Native shell and camera | Complete | bc5d549 / 2026-09-05T23:52:03-03:00 | 11 camera tests, Windows backend check, workspace tests/clippy, native launch/resize/close; independent review passed |
| 01 | 2. Fallible reads and budgets | Complete | 3e1645a / 2026-09-06T00:01:31-03:00 | 17 reader tests, 7 budget tests, workspace tests/clippy; independent review passed |
| 01 | 3. Additive streaming | Complete | 187d799 / 2026-09-06T00:55:54-03:00 | 24 focused tests, workspace tests/clippy; independent review and scoped race re-review passed |
| 01 | 4. GPU splats and viewport | In progress | — | — |
| 01 | 5. First usable viewer | Pending | — | — |
| [02](02-workflows.md) | 1. Background opening | Pending | — | — |
| 02 | 2. Safe close and rebuild | Pending | — | — |
| 02 | 3. Cloud/display controls | Pending | — | — |
| 02 | 4. Recovery and shutdown | Pending | — | — |
| [03](03-tools.md) | 1. Transforms, clips, Undo/Redo | Pending | — | — |
| 03 | 2. Picking and inspection | Pending | — | — |
| 03 | 3. Measurements | Pending | — | — |
| 03 | 4. Scene persistence | Pending | — | — |
| [04](04-acceptance.md) | 1. Metrics and repeatable orbit | Pending | — | — |
| 04 | 2. Performance/lifecycle evidence | Pending | — | — |
| 04 | 3. Windows release handoff | Pending | — | — |

Planning review reconciled the existing core APIs, graphics dependency versions,
cross-plan interfaces, memory ownership, cancellation, source identity, and
acceptance measurements against the approved spec. Documentation checks cover
task counts, local links, code fences and whitespace. Task 1 provides an empty
native shell; point-cloud opening/rendering remain pending. No Round 02
large-dataset performance results exist yet.

Task 1 evidence: `target/round02-task1-tests.log`, `target/round02-task1-clippy.log`,
`target/round02-task1-build.log`, `target/round02-task1-window.png`, and its stderr log.
Windows smoke opened the actual Cirrus window, resized twice and closed with
exit code 0. The machine exposes RTX 4050 Laptop and Intel Iris Xe adapters.
Vulkan reported an unavailable optional validation layer; no rendering error
was observed. A shipping-backend regression now prevents the original startup
panic. Numerical regressions cover large-offset pole navigation and finite
extreme fitting. Scratch evidence is local and ignored by Git.

Delegation: lower-tier subagents handle bounded tasks; the primary agent owns
contracts, coordination, integration, review, and acceptance. Routine messages
use caveman; code and documents use precise normal prose.

Task 2 evidence: `target/round02-task2-tests.log` and
`target/round02-task2-clippy.log`. Corrupt proxy errors are now observable through
`try_children`; the existing `children` API remains available. Shared reservations
retain charges through queued results and release them on cancellation/drop.
Decoded estimates include all supported attributes and allocation overhead.

Task 3 evidence: `target/round02-task3-tests.log` and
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

Task 4 is in progress. The implementer reports successful pipeline creation,
64x64-to-32x48 viewport resize, completion-based target release, depth/circle and
color pixel checks, multi-frame uploads, and a stable frame reaching idle on the
NVIDIA GeForce RTX 4050 Laptop GPU, Vulkan, driver 580.97. Regular renderer/app
checks and four ignored adapter tests passed in the implementer's run. A minimum
valid GPU-budget boundary and aggregate staging quota are being checked.
Independent review and the primary agent's final workspace/native-window gates
remain pending. This is preliminary adapter evidence, not Task 4 completion or
performance acceptance.

Next: Plan 01 Task 4, GPU splats, upload accounting, and texture composition. Update this tracker after
each status change and verified task commit under AGENTS.md section 7. There is
only one registered checkout, so no second tracker copy requires synchronization.
