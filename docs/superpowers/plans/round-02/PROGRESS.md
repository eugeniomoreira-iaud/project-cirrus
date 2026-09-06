# Round 02 progress

**Location:** `codex/round02`, `D:\Git\project-cirrus`; original checkout, no second worktree.
**Stage:** Plan 01 Task 1 in progress; baseline workspace tests pass.
**Implementation:** 0 / 16 tasks complete (0%). `[--------------------]`

Specification: [Desktop viewer](../../specs/round-02/desktop-viewer-design.md).
Execution contract and coverage: [Overview](00-overview.md).

Point deletion and edited-cloud export remain Round 03. Round 02 covers viewing,
transforms, visual clipping, inspection, measurements, and scene persistence.

| Plan | Task | Status | Implementation commit / timestamp | Evidence |
|---|---|---|---|---|
| [01](01-viewer.md) | 1. Native shell and camera | In progress | — | Baseline: cargo test --workspace --locked; target/round02-baseline.log |
| 01 | 2. Fallible reads and budgets | Pending | — | — |
| 01 | 3. Additive streaming | Pending | — | — |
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
task counts, local links, code fences and whitespace. No new application code,
GPU tests, or Round 02 performance results exist yet.

Delegation: lower-tier subagents handle bounded tasks; the primary agent owns
contracts, coordination, integration, review, and acceptance. Routine messages
use caveman; code and documents use precise normal prose.

Next: Plan 01 Task 1, native window and camera math. Update this tracker after
each status change and verified task commit under AGENTS.md section 7. There is
only one registered checkout, so no second tracker copy requires synchronization.
