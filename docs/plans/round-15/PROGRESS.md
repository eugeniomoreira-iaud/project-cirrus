# Round 15 progress

```
Round 15  🟩🟩🟩🟩🟩🟩🟩🟩🟩🟨  7/8

Plan 1    🟩🟩🟩🟩🟩🟩🟩🟩🟩🟨  7/8
```

Updated 2026-12-18. Hosting done: the repository, remote, Pages and local folder are renamed. v0.6.5 is released and the macOS install is checked on a real Mac; only the Windows upgrade check is left.

## Plan 1: Rebrand to Nebula

Plan: [plan-1-rebrand.md](plan-1-rebrand.md). Spec: [rebrand-to-nebula](../../specs/round-15/rebrand-to-nebula.md).

### ✅ Task 1: Old files and data keep working
- **You get:** old scenes, edits and data folder open under the new code.
- **Checks:** legacy-name tests; gate.
- **Left:** nothing. Commit 56d9562.

### ✅ Task 2: Rename the crates and paths
- **You get:** `nebula-core`, `nebula-render`, `nebula-app`, `nebula-convert`.
- **Checks:** workspace builds; gate.
- **Left:** nothing. Commit 50a6cad.

### ✅ Task 3: Rename the runtime strings
- **You get:** UI, reports, DXF layers, labels, env vars and the data folder say Nebula.
- **Checks:** gate; ignored tests; snapshots reviewed.
- **Left:** nothing. Commit a399ff5.

### ✅ Task 4: Packaging and CI
- **You get:** installer, bundle and release assets named Nebula; upgrade removes old shortcuts and exe.
- **Checks:** workflow parses; first tag run.
- **Left:** nothing; first tag run checks the workflow and installer. Commit f3f3120.

### ✅ Task 5: Repo files and live docs
- **You get:** README, NOTICE, CITATION, AGENTS, docs site and design docs renamed.
- **Checks:** grep; `mdbook build` left to CI (mdBook not installed locally).
- **Left:** nothing; repo URLs stay until Task 7; doc screenshots re-captured in Task 8. Commit b1de337.

### ✅ Task 6: Final sweep
- **You get:** the old name only where the allowlist says.
- **Checks:** `git grep -i cirrus` against the allowlist.
- **Left:** nothing; old name stays only in the allowlist plus repo URLs and history acceptance docs until Task 7. Commit ebbd6ca.

### ✅ Task 7: Hosting
- **You get:** repo, remote, Pages and local folder renamed.
- **Checks:** `gh api repos/eugeniomoreira-iaud/project-cirrus` redirects to `project-nebula`; Pages returns 200 at https://eugeniomoreira-iaud.github.io/project-nebula/.
- **Left:** nothing. Done outside git, so there is no commit. The repository is `project-nebula`, the remote and the local folder `~/Developer/project-nebula`; the Claude project memory folder moved with it. The `07-clip-box-drafts` worktree needed its gitdir pointers rewritten by hand, because `git worktree repair` does not follow a renamed parent folder.

### 🔶 Task 8: Release and real-app check
- **You get:** a release under the new name and a verified upgrade from 0.5.0.
- **Checks:** upgrade check; whole-window screenshot.
- **Left:** the Windows upgrade check from an installed v0.5.0. macOS is done: v0.6.5 released, `nebula-0.6.5-universal-apple-darwin.dmg` installed to `/Applications/Nebula.app` (bundle id `io.github.eugeniomoreira-iaud.nebula`, version 0.6.5), and the real-app check renders the 400 k-point terrain fixture at `.shots/install-check.png` with the Nebula wordmark. The data-folder migration was not exercised: this Mac has `~/Library/Application Support/Nebula` and no `Cirrus` folder, so `migrate_legacy_data_dir` had nothing to move. The old `/Applications/Cirrus.app` is still installed; the macOS build has no uninstall step, so remove it by hand.
