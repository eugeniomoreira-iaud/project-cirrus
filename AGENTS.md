# AGENTS.md

Behavioral guidelines for Codex agents working in this repository. These guidelines favor caution over speed; use judgment for trivial tasks.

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

Keep routine updates concise. Use normal, precise language for code, commit messages, pull requests, security warnings, and irreversible-action confirmations.

- Use the `caveman` skill in `ultra` mode when available for routine communication.
- The primary agent owns planning, coordination, review, and user communication.
- Delegate only when the user or an applicable instruction explicitly permits it and the work splits into independent, well-scoped tasks.
- Prefer the `cavecrew` skill for compressed code location, small edits, or diff review when applicable.
- Give subagents self-contained prompts containing the goal, relevant files, success criteria, and expected output.
- Keep work inline when it is trivial, ambiguous, tightly coupled, or depends on full conversation context.

These guidelines are succeeding when diffs stay focused, implementations remain simple, verification is explicit, and ambiguity is resolved before it causes rework.

## 6. Plan Translation Keys

The files under `docs/superpowers/plans/round-*/` were authored for Claude Code. Keep those plans unchanged and apply these translations when executing them with Codex:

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

## 7. Mandatory Progress Synchronization

Each `docs/superpowers/plans/round-*/PROGRESS.md` records implementation progress for its round, including verified work on unmerged branches.

- Keep the original checkout's tracker and the active implementation worktree's tracker identical. A link to another tracker does not satisfy this rule.
- Synchronize both copies at session start, after every task commit or status change, before starting the next task, and before a handoff or final response.
- Reconcile progress against commits and verification evidence. Record each completed task's SHA and commit timestamp, update all counts and bars, and identify the active branch/worktree and next task. Distinguish pending review or acceptance checks from completed work.
- Do not reset verified progress merely because the original checkout has not merged the implementation branch. State the implementation location explicitly instead.
- Verify synchronization with a byte comparison or matching file hashes. Do not continue to the next task while the trackers differ.
- Commit tracker updates on the implementation branch. Keep these instructions synchronized in the original checkout and active worktree; preserve unrelated local edits.
