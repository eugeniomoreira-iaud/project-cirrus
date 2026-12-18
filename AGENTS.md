# AGENTS.md

Single source of agent rules for this repository (Codex reads it directly; Claude Code imports it from `CLAUDE.md`). These guidelines favor caution over speed; use judgment for trivial tasks.

## 1. Think Before Coding

Do not assume or hide confusion. Surface assumptions and tradeoffs.

Before implementing:

- State material assumptions explicitly. Ask when uncertainty would materially change the result.
- If multiple interpretations are plausible, explain them instead of silently choosing one.
- Prefer the simplest approach that meets the request, and push back when warranted.
- If a critical requirement is unclear, name the ambiguity and ask before proceeding.

## 2. Simplicity First

Write the minimum code needed to solve the requested problem.

- Do not add unrequested features.
- Do not introduce abstractions for a single use.
- Do not add speculative flexibility or configuration.
- Do not handle scenarios that the surrounding system makes impossible.
- If an implementation is substantially larger than necessary, simplify it.

Ask: “Would a senior engineer consider this overcomplicated?” If so, simplify.

## 3. Surgical Changes

Touch only what the task requires and clean up only consequences of your own changes.

When editing existing code:

- Do not reformat, refactor, or improve unrelated code.
- Match the repository's existing style.
- Mention unrelated dead code or problems instead of changing them.
- Remove imports, variables, functions, and files made obsolete by your changes.
- Preserve pre-existing dead code unless removal is requested.

Every changed line should trace directly to the user's request.

## 4. Goal-Driven Execution

Turn requests into verifiable outcomes and continue until they are verified.

Examples:

- “Add validation” → test invalid inputs, then make those tests pass.
- “Fix the bug” → reproduce it with a test, then make the test pass.
- “Refactor X” → establish passing checks before and after the change.

For multi-step work, state a brief plan with a verification check for each step. Before claiming completion, run the relevant tests, linters, builds, or focused checks and report the evidence.

## 5. Communication and Delegation

Defaults: caveman `ultra` and ponytail `ultra`. Claude Code gets them from
`.claude/settings.json`; other agents apply the `caveman` and `ponytail` skills
at `ultra` when available. Code, docs, commits, PRs, security warnings, and
irreversible-action confirmations stay in normal prose.

- The primary agent owns planning, coordination, review, final verification, and user communication.
- Delegate independent, well-scoped work (locating code, 1-2 file edits, diff review, mechanical refactors) to a cheaper model, and name the model explicitly.
- Subagents inherit none of these rules. Every dispatch prompt states: goal, files, success criteria, output format, and "caveman ultra, ponytail ultra, report result not journey".
- Keep work inline when it is trivial, ambiguous, tightly coupled, or needs full conversation context.

## 6. Plan Translation Keys

The files under `docs/plans/` (all rounds, `done/` included) were authored for Claude Code. Keep those plans unchanged and apply these translations when executing them with Codex:

| Plan wording | Codex interpretation |
| --- | --- |
| `superpowers:<skill-name>` | Use the available Codex skill named `<skill-name>`; for example, `superpowers:subagent-driven-development` means the `subagent-driven-development` skill and `superpowers:executing-plans` means the `executing-plans` skill. Read the selected skill's `SKILL.md` and follow its Codex-specific instructions. |
| “Subagent-Driven” or “a fresh subagent per task” | Use the `subagent-driven-development` skill and Codex collaboration tools when delegation is available and permitted. The primary agent remains responsible for review, verification, and user communication. |
| “Inline Execution” | Use the `executing-plans` skill in the current Codex session, including its checkpoints. |
| Claude Code's `Agent`/`Task` tool or agent handle terminology | Use Codex's available collaboration tools (`spawn_agent`, `followup_task`, `send_message`, `wait_agent`, and `interrupt_agent`) according to the active skill and current tool availability. Do not invent unavailable agent types or model names. |
| `Co-Authored-By: Claude ...` | Omit this trailer. Codex must not claim that Claude co-authored commits it creates. Preserve the plan's Conventional Commit subject. |
| `Claude-Session: https://claude.ai/...` | Omit this trailer. Do not replace it with a fabricated Codex session URL or identifier. |
| PowerShell `` `n `` or Bash `$'...\n...'` used to join the two Claude trailers | Ignore this provider-specific quoting because both Claude trailers are omitted. Use the remaining commit command with only its subject unless the user requests other trailers. |

All technical requirements, task ordering, checkboxes, verification commands, expected outputs, and progress-tracker rules in the plans retain their literal meaning unless another repository instruction explicitly overrides them.

## 7. Project Facts

- Workspace: `crates/nebula-core` (format, reader, converter, `nebula-convert` CLI behind the default `cli` feature), `crates/nebula-render` (wgpu streaming renderer), `crates/nebula-app` (egui app).
- Library consumers depend on `nebula-core` with `default-features = false`.
- Gate, also run by CI (`.github/workflows/ci.yml`):
  `cargo fmt --all --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace`
- Real-app check: `cargo run -p nebula-app -- --open <octree> [--open <octree>] --screenshot .shots/x.png [--screenshot-after 8]` saves the GPU-rendered window (1600x1000) and exits. If no frame reaches the screen within 60 s it exits 2 (seen in a disconnected remote-desktop session); it likely needs a connected desktop session. `.shots/` is ignored.
- GPU and fixture tests are `#[ignore]`d. Run them locally with `cargo test --workspace -- --ignored` when touching rendering or format code.

## 8. Specs, Plans, and Progress

- Specs go in `docs/specs/round-NN/`, plans in `docs/plans/round-NN/`, not `docs/superpowers/`.
- A spec and plan are required only for 4+ files, a new subsystem or dependency, ambiguous requirements, or multi-session work. Small fixes, dependency bumps, and doc edits go straight to code plus the gate.
- Write one plan at a time. Write the next plan after the current one is implemented and verified.
- Update the round's `PROGRESS.md` (status, short SHA) in the same commit as the task. Git history holds everything else.
- Active rounds stay at `docs/specs/round-NN/` and `docs/plans/round-NN/`. When every task of a round is done, move both folders to `docs/specs/done/` and `docs/plans/done/`. A wholly superseded or historical document goes to `obsolete/round-NN/` under the same parent. Fix the links after any move.

### Progress file format

The user reads these in a narrow pane (about 550 px). Every `PROGRESS.md` and the progress section of `docs/plans/README.md` follow this, and so do progress reports in chat.

- Start with a code block of bars: ten squares per bar, label first, then `done/total`. One bar for the round, one per plan, and one overall in the index.
- `🟩` finished, `🟨` under way, `⬜` not started. A task is finished once it passes review.
- Below the bars, list each plan's tasks as `### ✅|🔶|⬜ Task N: name` with short bullets (**You get**, **Checks**, **Left**) and a step checklist. No wide tables, no lines that need horizontal scrolling.
- A plan not written yet lists its scope from the spec, marked as not a task list.

```
Round 12  🟩🟩🟩🟩🟩⬜⬜⬜⬜⬜  2/4

Plan 1    🟩🟩🟩🟩🟩🟩🟩🟩🟩🟩  2/2
Plan 2    ⬜⬜⬜⬜⬜⬜⬜⬜⬜⬜  not written
```
