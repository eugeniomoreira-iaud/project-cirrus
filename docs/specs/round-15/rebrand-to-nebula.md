# Rebrand to Nebula: diagnosis and spec

Status: approved 2026-12-18 with every default below. Waits only for the gate. Nothing in this spec has been executed.

## Goal

Every name a user, a script, a CI job or a reader can see says Nebula. The only places that still say Cirrus are the ones that must, so that existing files, installs and links keep working. The brand itself (mark, colours, wordmark) is already done in `docs/design/` (round 15 prelude, uncommitted at the time of writing).

## Gate: when this may start

Run it only when all of these hold. The rename touches about 170 source files, so any branch open at the same time conflicts on every `use cirrus_*` line.

1. Round 13 plan 1 (`r13-export-fields`) and round 14 (`r14-clutter-finder`) are merged to `main` and pushed.
2. No other feature branch or worktree is open. `git branch -a` and `git worktree list` show only `main`.
3. `main` passes the gate and CI is green.
4. The owner has answered the open decisions below.

## Diagnosis (counted on 2026-12-18, 536 tracked files)

| Area | Files | Hits | What it is |
|---|---|---|---|
| `crates/cirrus-core` | 52 | 248 | crate and lib name, `cirrus-convert` binary, LAS `generating_software`, DXF layer names `CIRRUS_POINTS` and `CIRRUS_LINES`, test env var |
| `crates/cirrus-render` | 24 | 162 | crate name, about 60 GPU debug labels ("cirrus point pipeline"), env vars `CIRRUS_VISUAL_*` |
| `crates/cirrus-app` | 91 | 903 | crate name, `CirrusApp`, 795 `use cirrus_*` lines across the workspace, window title, wordmark, About, file filters, report text, temp folders, thread names |
| Persisted formats | | | `.cirrus-scene` (54 uses), `.cirrus-edits` (15), a `.cirrus` test path (5); sidecar name derived from the scene stem |
| Per-user data | | | `%LOCALAPPDATA%\Cirrus`, `~/Library/Application Support/Cirrus`, `~/.local/share/Cirrus`: `layout.json`, `logs/` |
| Packaging | 2 | | `packaging/windows/cirrus.iss` (AppName, dir, shortcuts, exe), `packaging/macos/Info.plist` (bundle name, id `io.github.eugeniomoreira-iaud.cirrus`, executable) |
| CI | 1 | 22 | `release.yml`: `cargo pkgid -p cirrus-app`, asset names `cirrus-<v>-…`, `Cirrus.app`, DMG volume, release title. `ci.yml` and `docs.yml` carry no name |
| Updater | | | `update.rs`: latest-release URL and the `html_url` prefix check both hold the repo name; User-Agent `cirrus` |
| Fonts and scripts | | | `cirrus-icons.ttf` (family "Cirrus Icons"), `scripts/build-icon-font.py`, `scripts/fetch-potree-fixture.*` |
| Repo meta | 8 | | `README.md`, `NOTICE`, `CITATION.cff`, `AGENTS.md`, `BENCH.md`, `Cargo.toml`, `Cargo.lock`, `.gitignore` |
| Live docs | about 40 | | `docs/site` (25 files, mdBook, `site-url = "/project-cirrus/"`), `docs/*.md` (6), `docs/design` (4), `docs/release`, `docs/research`, acceptance notes |
| History docs | 80+ | about 1,800 | `docs/plans/**` and `docs/specs/**` for rounds 02 to 13, `done/` and `obsolete/` included |
| Hosting | | | GitHub repo `eugeniomoreira-iaud/project-cirrus`, Pages site, release asset names, the local folder and git worktrees |
| Tooling outside git | | | Claude memory and session history are keyed on the folder path `C:\Users\eugenio\dev\project-cirrus` |

Already done and not part of this plan: logo, colours, wordmark text in `docs/design/`, `NEBULA_BLUE`, mark assets.

## Compatibility facts that drive the design

1. Installed v0.5.0 builds check `api.github.com/repos/eugeniomoreira-iaud/project-cirrus/releases/latest`. GitHub redirects a renamed repo for the API, and `curl -L` follows it. But the app then requires the release `html_url` to start with the old repo URL, so the new releases will show "update available" without a link. Acceptable; note it in the release notes.
2. The Windows installer keeps `AppId`, so Nebula installs over Cirrus as an upgrade and the uninstall entry stays single. Inno Setup reuses the previous install folder, so the folder keeps its old name unless the installer moves it. Old shortcuts and `cirrus-app.exe` are not removed by an upgrade unless `[InstallDelete]` says so.
3. A new macOS bundle id makes macOS treat Nebula as a different app (new preferences, new Gatekeeper prompt). It is the cost of a clean name. Keep the id only if the owner prefers continuity.
4. Users hold `.cirrus-scene` and `.cirrus-edits` files. The reader must open them forever. The writer should produce the new names. A scene saved under the new extension needs its edits sidecar moved too, or the edits are lost.
5. The octree cache format has no product name in it, so caches stay valid. Confirm with a test that opens a cache built by v0.5.0.
6. Round 04 to 13 plans were written for Claude Code and `AGENTS.md` section 6 says to keep them unchanged. History docs therefore keep the old name.

## Decisions (owner kept every default on 2026-12-18)

1. **Repo name `project-nebula`** (keeps today's `project-` pattern), or `nebula`, or another. Check the name is free before renaming. Also decide whether the Pages URL change is fine.
2. **Crate and binary names `nebula-core`, `nebula-render`, `nebula-app`, `nebula-convert`.** The names were free on crates.io on 2026-12-17. Recheck on the day. Nothing is published to crates.io today.
3. **File extensions `.nebula-scene` and `.nebula-edits`, with the old ones read forever and never written.**
4. **History docs unchanged**, with one note at the top of `docs/plans/README.md` that rounds 02 to 14 use the earlier name and its crate paths. The alternative is a full rewrite of about 1,800 hits, which breaks the "plans stay unchanged" rule in `AGENTS.md`.
5. **DXF layers renamed to `NEBULA_POINTS` and `NEBULA_LINES`** (and `NEBULA_CONTOURS`, `NEBULA_CONTOURS_INDEX`), with a release note. CAD templates that key on the old layer names need updating.
6. **Version 0.6.0** for the rename release (the next minor after the features that land first), not a patch.
7. **Keep the macOS bundle id change** (`io.github.eugeniomoreira-iaud.nebula`).
8. **Rename the local folder** to match the repo, and move the Claude project memory with it (see task 8). Or keep the old local folder name and accept the mismatch.
9. **A Brand page on the docs site** (owner, 2026-12-18). The brand explanation and details (why the name, the mark, colours, type, wordmark, logo files, usage rules) go to `docs/site/src/brand.md`, linked from `SUMMARY.md`, not only to `docs/design/`. Sources: the design artifact "Nebula: UX and visual identity" (https://claude.ai/artifact/V8xvVqCsJkjz4STo2KJnUu), `docs/design/design-system.md` and `docs/design/brand/`.

## Design

- Compatibility code is small and lives in one place each: an extension table in the scene file module (new first, old accepted), a one-time `migrate_data_dir()` at startup, and `InstallDelete` lines in the installer.
- Everything else is a mechanical, ordered text replacement, checked by a grep allowlist at the end. The allowlist is the definition of done.
- The rename runs on its own branch `r15-rebrand` from `main`, in one sitting. No other plan runs while it does.

## Allowlist: where the old name may remain after the rename

- `docs/plans/**` and `docs/specs/**` for rounds 02 to 14, plus `done/` and `obsolete/`.
- The compatibility code and its tests: old extension constants, old data folder name, old env var fallbacks (none planned).
- `docs/design/divergences.md` closed rows, and the one history note in `docs/plans/README.md`.
- `CHANGELOG`-style release notes that explain the rename.
- `.git` history, tags `v0.1.0` to `v0.5.0` and their release assets.
- The GitHub redirect from the old repo URL (outside git).
