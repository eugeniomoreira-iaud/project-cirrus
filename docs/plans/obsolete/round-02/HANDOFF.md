# Round 02 session handoff

> Historical. Superseded by [PROGRESS.md](../../round-02/PROGRESS.md), which records later work.

Paused on 2026-09-06 at the user's request to conserve credits. Round 02 is
incomplete. Resume at **Plan 02 Task 2**, not Plan 01.

## Checkout and verified progress

- Branch `codex/round02` merged into `main` on 2026-12-09.
- Only one registered checkout exists. There is no second tracker to synchronize.
- Plan 01: all five tasks and final integration review complete.
- Plan 02: Task 1 complete; Tasks 2–4 pending.
- Plans 03 and 04: pending. Overall: **6/16 tasks, 37.5%**.
- Latest implementation: `2f672a0`, 2026-09-06 11:45:52 UTC−03:00,
  `feat: add nonblocking cloud opening workflow`.
- Completion tracker commit: `8bae739`. Later commits may contain only this handoff.
- Task 2 was dispatched, then interrupted before any tracked edits. The working
  tree was clean at the stop check. Do not assume an interrupted agent completed work.

Read `AGENTS.md`, `00-overview.md`, `PROGRESS.md`, and Task 2 in `02-workflows.md`.
Preserve original plan files. Keep progress synchronized and commit tracker
updates after task commits. Reconcile actual Git state before resuming.

## Task 1 implementation and verification

`cirrus-app` now has `Scene`, `CloudState`, `SourceIdentity`, and `OpenManager`.
One persistent worker accepts one active request plus 32 queued requests. Terminal
capacity is one; progress is coalesced; each poll emits at most 16 events.
Source conversion defaults to 8 GiB and four threads. Existing caches open directly;
LAS/LAZ/E57/PLY use the existing converter. Native pickers and filesystem work run
off the UI thread. The app renders multiple clouds.

Every source open takes an exclusive canonical path lease, including force=false
cache validation. Successful opens transfer the lease to the reader without a gap.
`CloudState` owns no `Arc<Octree>`; the temporary reader moves into `ViewerEngine`.
Read leases remain until `RenderEvent::Detached`. General rebuild orchestration,
retry, and shutdown/join behavior are still later tasks.

Cancellation removes live-key membership before setting the token. Worker errors
and buffered failure terminals both check authoritative live membership. Review
found and fixed two races that otherwise reported Failed after cancellation.
Both new deterministic regressions failed before the fix and passed afterward.

Final checks on committed implementation passed:

- `cargo test -p cirrus-app`: 24 tests.
- `cargo test --workspace --locked`.
- `cargo clippy --workspace --all-targets -- -D warnings`.
- App formatting and `git diff --check`.
- Independent task review and scoped cancellation fix review.

Logs: `target/round02-workflows-task1-fix-tests.log` and
`target/round02-workflows-task1-fix-clippy.log`. Task 1 did not add a native smoke;
the required shared-cache native exercise belongs to Task 2.

## Next task and integration cautions

Implement safe shared-cache close/rebuild using Task 2's exact API and tests.
Reuse the existing canonical path gate; expose its pure `paths_overlap` predicate.
Close every cloud sharing the output, invalidate keys, drop pending Ready readers,
and wait for opening workers and every renderer Detached acknowledgment before
force=true conversion. Rebuild uses a fresh generation. Cancellation must prevent
queued conversion from starting. The app drains manager detach requests.

For an existing cache, `CloudState.original_input` is a metadata path or directory,
not necessarily a convertible source. Metadata records original source paths.
Proposed approach for the next session: use the recorded source for a single-source
cache; explain and disable rebuild when the singular API cannot reconstruct all
inputs. Do not silently rebuild a merged cache from just one of its sources.
This approach was dispatched but is not implemented or verified.

Preserve the renderer wake callback and the all-zero RGB intensity fallback.
Keep default renderer limits at 2,000,000 points and 512 MiB each for CPU and GPU.
The `request_pick` facade is deferred to Plan 03 Task 2 before its UI consumer.

Task 2 requires deterministic shared-reader/cancellation/worker tests, Windows
junction/case alias checks, full workspace gates, independent review, and native
open-two/close-during-load/shared-cache-rebuild/navigation checks. Report junction
capability limitations explicitly. Rebuild only scratch fixtures during testing.

Scratch fixture: `target/round02-workflows-fixtures/shared.ply` and `shared.octree`
contain 10,000 colored points. Existing GUI helper:
`target/round02-task5-ui.ps1`. Its input checks window ownership to avoid sending
keys into the chat. Toolbar positions changed in Task 1; capture before clicking.
The release binary predates Task 1: rebuild it before native testing.

## Theater RGB result

The complete original LAS audit found **zero nonzero RGB records in 289,203,828
points**. Both theater cache payloads also contain only zero RGB. Conversion did
not discard usable color. A positive control found nonzero RGB in all 160,000
color-grid points. Details are committed in `docs/desktop-viewer.md` (`a42d51b`).
Read-only audit script/results: `target/theater-rgb-audit.ps1` and `.json`.

## Local review evidence and decisions

Ignored `.superpowers/sdd/02-workflows/` contains task briefs, implementation report,
initial review, scoped fix review, and ledger. Preserve these for local recovery;
committed progress and this handoff remain authoritative if scratch files vanish.
Plan 01 evidence is in its sibling `01-viewer` directory; its reviewer is finished.

Decisions already applied: canonical path conflict checks moved into Task 1 because
conversion needed them before being exposed; the verified zero-RGB fallback was
preserved when moving display state into Scene. Reversing either decision risks
replacing a mapped alias or displaying the theater as black. No large-dataset
performance or ten-minute lifecycle acceptance has been completed; that is Plan 04.
