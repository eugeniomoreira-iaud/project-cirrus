# Round 02 progress

**Location:** `codex/round02`, `D:\Git\project-cirrus`; original checkout, no second worktree.
**Stage:** Plan 01 Tasks 1–2 verified and committed; Task 3 in progress.
**Implementation:** 2 / 16 tasks complete (12.5%). `[##------------------]`

Specification: [Desktop viewer](../../specs/round-02/desktop-viewer-design.md).
Execution contract and coverage: [Overview](00-overview.md).

Point deletion and edited-cloud export remain Round 03. Round 02 covers viewing,
transforms, visual clipping, inspection, measurements, and scene persistence.

| Plan | Task | Status | Implementation commit / timestamp | Evidence |
|---|---|---|---|---|
| [01](01-viewer.md) | 1. Native shell and camera | Complete | bc5d549 / 2026-09-05T23:52:03-03:00 | 11 camera tests, Windows backend check, workspace tests/clippy, native launch/resize/close; independent review passed |
| 01 | 2. Fallible reads and budgets | Complete | 3e1645a / 2026-09-06T00:01:31-03:00 | 17 reader tests, 7 budget tests, workspace tests/clippy; independent review passed |
| 01 | 3. Additive streaming | In progress | — | — |
| 01 | 4. GPU splats and viewport | Pending | — | — |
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
`target/round02-task1-build.log`, `target/round02-window.png`, and window stderr log.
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

Next: Plan 01 Task 3, additive LOD selection and bounded background streaming. Update this tracker after
each status change and verified task commit under AGENTS.md section 7. There is
only one registered checkout, so no second tracker copy requires synchronization.
