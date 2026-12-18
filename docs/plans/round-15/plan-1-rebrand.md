# Rebrand to Nebula Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task by task. Steps use checkbox (`- [ ]`) syntax.

**Goal:** Every user-visible, scripted and hosted name says Nebula. Old `.cirrus-scene` and `.cirrus-edits` files, old per-user data and a v0.5.0 install keep working.

**Architecture:** Compatibility code first (tests before the rename, so they prove old files still open), then the mechanical rename in ordered passes, then packaging and CI, docs, hosting and a release check. A final grep against an allowlist is the definition of done.

**Tech Stack:** Rust workspace, Inno Setup, GitHub Actions, mdBook, `git mv`, PowerShell.

**Spec:** `docs/specs/round-15/rebrand-to-nebula.md`. Its decisions are settled (all defaults kept).

## Global Constraints

- Do not start until the spec's gate holds: rounds 13 and 14 merged to `main`, no other branch or worktree open, CI green.
- Work on branch `r15-rebrand` from `main`. Fast-forward `main` and push when the gate passes; no pull request.
- Run cargo through the wrapper and check `new windows during run: 0`:
  `powershell -NoProfile -ExecutionPolicy Bypass -File .shots\handoff\hrun.ps1 C:\Users\eugenio\dev\project-cirrus\.shots\handoff\r15.log cargo '<args>'`
- The gate: `cargo fmt --all --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace`.
- Do not commit unless asked. Where a task says Commit, the owner has approved committing this plan.
- Replacement scripts are throwaway. Run them from the repo root, review `git diff --stat`, and do not commit the script.
- Plans and specs for rounds 02 to 14 stay unchanged (`AGENTS.md` section 6).

## File Map

- Rename: `crates/cirrus-core` to `crates/nebula-core`, `crates/cirrus-render` to `crates/nebula-render`, `crates/cirrus-app` to `crates/nebula-app`, `packaging/windows/cirrus.iss` to `nebula.iss`, `crates/nebula-app/assets/fonts/cirrus-icons.ttf` to `nebula-icons.ttf`, `crates/nebula-core/src/bin/cirrus-convert.rs` to `nebula-convert.rs`.
- Modify: every `Cargo.toml`, `Cargo.lock`, all `.rs` files with `cirrus_*` paths or strings, `packaging/macos/Info.plist`, `.github/workflows/release.yml`, `scripts/*`, `README.md`, `NOTICE`, `CITATION.cff`, `AGENTS.md`, `BENCH.md`, `.gitignore`, `docs/site/**`, `docs/*.md`, `docs/design/**`, `docs/release/*`, `docs/research/*`.
- Create: a compatibility test file `crates/nebula-app/tests/legacy_names.rs` and one small `migrate_data_dir` function in the data-folder module.
- Leave: history docs (see the spec allowlist).

---

### Task 1: Old files and data keep working (before any rename)

**Files:** `crates/cirrus-app/src/scene_file.rs`, `crates/cirrus-app/src/dev_log.rs` (data folder), the open and save code in `crates/cirrus-app/src/app.rs` and `app/parts.rs`, `crates/cirrus-app/tests/scene_roundtrip.rs`.

- [ ] **Step 1: Write failing tests.**
  - Opening `a.cirrus-scene` with a `a.cirrus-edits` beside it loads the edits.
  - Saving that scene writes `a.nebula-scene` and `a.nebula-edits`, with the same edits, and leaves the old two files untouched.
  - Opening `a.nebula-scene` prefers `a.nebula-edits`, and falls back to `a.cirrus-edits` if only that exists.
  - `migrate_data_dir(old, new)` renames `old` to `new` when only `old` exists, does nothing when `new` exists, and keeps `layout.json` and `logs/`.
- [ ] **Step 2: Run and see the new tests fail.** `cargo test -p cirrus-app scene_roundtrip legacy`.
- [ ] **Step 3: Implement.** An extension table (`SCENE_EXT = "nebula-scene"`, `LEGACY_SCENE_EXT = "cirrus-scene"`, same for edits). The reader accepts both. The writer and the file dialog filters use the new one. The sidecar name follows the scene's extension. `migrate_data_dir` runs once at startup before `layout.json` is read.
- [ ] **Step 4: Gate.** Run the gate; all tests pass.
- [ ] **Step 5: Commit.** `feat: read old scene and data names, write new ones`

### Task 2: Rename the crates and paths

**Files:** all crates, workspace `Cargo.toml`, `Cargo.lock`.

- [ ] **Step 1: Move the folders.** `git mv crates/cirrus-core crates/nebula-core`, the same for `render` and `app`, and `git mv crates/nebula-core/src/bin/cirrus-convert.rs crates/nebula-core/src/bin/nebula-convert.rs`.
- [ ] **Step 2: Replace in order** across `crates/**`, `Cargo.toml`, `scripts/**`, `.github/**`, `packaging/**`, `*.md` outside the history docs:
  1. `cirrus_core` → `nebula_core`, `cirrus_render` → `nebula_render`, `cirrus_app` → `nebula_app`
  2. `cirrus-core` → `nebula-core`, `cirrus-render` → `nebula-render`, `cirrus-app` → `nebula-app`, `cirrus-convert` → `nebula-convert`
  3. `CirrusApp` → `NebulaApp`
- [ ] **Step 3: Regenerate the lock file.** `cargo update -w` is not needed; run `cargo build --workspace` and let it rewrite `Cargo.lock`. Check `git diff Cargo.lock` shows only the three package names and the `cirrus-convert` bin.
- [ ] **Step 4: Fix the compatibility code** so it still names the old extensions and data folder (Task 1 constants), not the replaced text.
- [ ] **Step 5: Build and gate.** `cargo build --workspace`, then the gate.
- [ ] **Step 6: Commit.** `refactor: rename crates to nebula-core, nebula-render, nebula-app`

### Task 3: Rename the runtime strings

**Files:** everything under `crates/nebula-*` that Task 2 did not change. Start from `git grep -n -i cirrus -- crates`.

- [ ] **Step 1: List the groups** and change each deliberately, not by blind replace:
  - UI: window title, macOS menu items (`Nebula`, `About Nebula`, `Quit Nebula`, `Hide Nebula`), welcome and close dialogs, startup error, update messages, scene-version error.
  - The wordmark in `panels.rs`: "nebula" lower case, Roboto Slab Bold 18, as in `docs/design/design-system.md` section 14. This closes divergence D-157 for the wordmark.
  - File filters and default names: "Nebula octree", "Nebula scene".
  - Generated text: report text "Written by Nebula", LAS and E57 `generating_software`, GeoTIFF and DXF software tags.
  - DXF layers `NEBULA_POINTS`, `NEBULA_LINES`, `NEBULA_CONTOURS`, `NEBULA_CONTOURS_INDEX` (spec decision 5).
  - Temp folders `nebula-fields`, `nebula-history-test.csv`; thread names; GPU debug labels ("nebula point pipeline" and the rest).
  - Env vars `NEBULA_VISUAL_OCTREE`, `NEBULA_VISUAL_OUT`, `NEBULA_TEST_REPEATED_PROXY_CACHE`.
  - Data folder name `Nebula` in `dev_log.rs`, with the Task 1 migration.
  - Font: `nebula-icons.ttf`, family "Nebula Icons", `scripts/build-icon-font.py` paths.
  - Updater: the repo URL constant and the prefix check come from one constant; set it in Task 7 after the repo rename. User-Agent `nebula`.
- [ ] **Step 2: Update tests** that assert on these strings. Re-record UI snapshots that show the wordmark or About: `cargo test -p nebula-app --test ui_snapshots -- --ignored` with the update flag the repo uses, then review every changed PNG by eye.
- [ ] **Step 3: Gate and ignored tests.** The gate, then `cargo test --workspace -- --ignored`.
- [ ] **Step 4: Commit.** `feat: name the app Nebula in every string and label`

### Task 4: Packaging and CI

**Files:** `packaging/windows/nebula.iss`, `packaging/macos/Info.plist`, `.github/workflows/release.yml`.

- [ ] **Step 1: Windows installer.** `git mv` to `nebula.iss`. Set `AppName=Nebula`, `AppPublisher=Project Nebula`, `DefaultDirName={autopf}\Nebula`, `UninstallDisplayIcon={app}\nebula-app.exe`, icons and Run entries to `nebula-app.exe`. Keep `AppId` unchanged so it upgrades in place. Add `[InstallDelete]` for `{app}\cirrus-app.exe`, `{autoprograms}\Cirrus.lnk` and `{autodesktop}\Cirrus.lnk`.
- [ ] **Step 2: macOS.** `Info.plist`: `CFBundleName`, `CFBundleDisplayName` Nebula, id `io.github.eugeniomoreira-iaud.nebula`, executable `nebula-app`.
- [ ] **Step 3: Release workflow.** `-p nebula-app`, `nebula-app.exe`, asset names `nebula-$VERSION-x86_64-pc-windows-msvc.zip`, `…-setup`, `nebula-$VERSION-universal-apple-darwin.dmg`, `Nebula.app`, volume name, release title "Nebula $GITHUB_REF_NAME".
- [ ] **Step 4: Icons.** Confirm the installer and bundle use the new mark assets (`nebula.ico`, `icon-256.png`). If the macOS bundle has no `.icns` today, note it and leave it.
- [ ] **Step 5: Verify** `release.yml` parses (`gh workflow view` after push, or a YAML lint) and `iscc` accepts the script if Inno Setup is installed locally; otherwise the first tag run is the check.
- [ ] **Step 6: Commit.** `build: package the app as Nebula`

### Task 5: Repo files and live docs

**Files:** `README.md`, `NOTICE`, `CITATION.cff`, `AGENTS.md`, `BENCH.md`, `.gitignore`, `docs/site/**`, `docs/README.md`, `docs/*.md`, `docs/design/**`, `docs/release/*`, `docs/research/*`, `docs/round-08-acceptance`, `docs/round-09-acceptance`.

- [ ] **Step 1: Meta files.** Titles, descriptions, install file names, data folder paths, `xattr` line for `/Applications/Nebula.app`, repository URLs (after Task 7 fixes the name; use the final URL now if the owner chose it).
- [ ] **Step 2: `AGENTS.md` section 7** crate names and commands; add nothing else.
- [ ] **Step 3: Docs site.** `docs/site/book.toml` title "Nebula User Guide", `site-url`, `git-repository-url`; replace the name in the 25 chapter files; check screenshots that show the old wordmark and list them for re-capture in Task 8.
- [ ] **Step 3b: Brand page.** New `docs/site/src/brand.md` plus a `SUMMARY.md` line (after the introduction): why the name Nebula, the mark, `NEBULA_BLUE` and the palette, type, wordmark, clear space and minimum size, do and don't, and the logo files. Copy the SVG and PNG logo files into `docs/site/src/images/brand/` and show them. Write it for users, not developers: take the facts from `docs/design/design-system.md`, `docs/design/brand/` (`make_brand.py` values) and the design artifact "Nebula: UX and visual identity" (https://claude.ai/artifact/V8xvVqCsJkjz4STo2KJnUu; its brand board, `project/Nebula.dc.html`, was read on 2026-12-18 and its facts are below; the artifact may not open for the implementer, so use the facts below). Do not copy the design-system's implementation rules (egui tokens, divergences).
  - **Brand facts (from the board "08 Brand: cloud mark and wordmark", owner's own design):**
    - Name: Nebula, Latin for mist or cloud. The mark is a point cloud of a cloud: dots with a density gradient, two lobes and a bright waist.
    - Construction: one cloud on a rounded tile (100 units, radius 22) in `#163C8C`. White dots only; depth comes from dot opacity, not a second colour. Two soft lobes on one diagonal axis at -45 degrees, the direction of the old cloud sector; they meet at a bright waist, like the bipolar planetary nebulae NGC 6302 and M2-9. Dot size and opacity follow local density (dense gas large and opaque, thin gas small and faint; the edge dissolves into loose dots). One star on the waist, a smaller one at each lobe tip: the only fixed dots. Each size has its own cut; the master is never scaled down.
    - Optical sizes: 128 px (420 dots), 64 (330), 32 (110), 16 (34). At 32 px and below the lobes and waist are lost; the 16 px cut needs a hand-tuned version before it ships as favicon or tray icon.
    - Wordmark: lower case "nebula", Roboto Slab Bold, tracking -0.01 em, one colour (Ink `#14161A` on light, white on dark). Lockups: mark 64 px beside the wordmark 44 px; stacked mark 96 px over the wordmark 36 px.
    - Colour: Nebula blue `#163C8C` (tile, `NEBULA_BLUE`); Point blue `#2F6FED` (app accent, unchanged); Gas white `#FFFFFF` at 100, 65 and 38 % opacity; Ink `#14161A`.
    - Open items to state honestly on the page: hand-tuned 24 and 16 px cuts; clear space (interim rule: tile radius / 4, untested on this mark). Do NOT publish the trademark notes (INPI holders) on the user site; they stay in the spec.
    - Logo images: `docs/design/brand/nebula-{16,24,32,48,64,128,512}.svg` and `nebula.ico`.
- [ ] **Step 4: Design docs.** Remove the remaining old-name mentions: data folder line in section 17, paths to `crates/nebula-app/...`, close divergence D-157 with this round's commit.
- [ ] **Step 5: History note.** Add one line at the top of `docs/plans/README.md`: rounds 02 to 14 were written under the earlier name, so their crate paths read `cirrus-*`.
- [ ] **Step 6: Build the docs.** `mdbook build docs/site` succeeds if mdBook is installed; otherwise CI checks it.
- [ ] **Step 7: Commit.** `docs: rename the project to Nebula`

### Task 6: Final sweep

- [ ] **Step 1: Grep.** `git grep -n -i cirrus` and compare with the spec's allowlist. Every remaining line is in a history doc, in the compatibility code or tests, in a closed divergence row, or in release notes that explain the rename.
- [ ] **Step 2: Grep paths.** `git ls-files | Select-String -Pattern cirrus` returns only history docs and test fixtures with old names on purpose.
- [ ] **Step 3: Gate and ignored tests.** Run both; report counts.
- [ ] **Step 4: Fix what the grep found.** Commit `chore: remove leftover old names`.

### Task 7: Hosting (owner actions plus local follow-up)

These steps change things outside git. Do not do them without the owner's yes in chat.

- [x] **Step 1: Check the name.** The chosen repo name is free under `eugeniomoreira-iaud`. GitHub Pages path will be `/<repo>/`.
- [x] **Step 2: Merge and push first.** Fast-forward `main` with Tasks 1 to 6 and push, so history is under the old URL and the redirect carries it.
- [x] **Step 3: Rename the repo** in GitHub settings. Confirm the old URL redirects (`gh repo view` on the old name).
- [x] **Step 4: Update the remote.** `git remote set-url origin https://github.com/eugeniomoreira-iaud/<repo>.git`; `git fetch`.
- [x] **Step 5: Update the repo URLs** in `update.rs` (one constant), `README.md`, `NOTICE`, `CITATION.cff`, `docs/site/book.toml`, then the gate. Commit `chore: point links at the renamed repository`.
- [x] **Step 6: Pages.** Push a docs change if needed so `docs.yml` rebuilds; open the new Pages URL.
- [x] **Step 7: Local folder.** Close other sessions. Rename `C:\Users\eugenio\dev\project-cirrus` to match the repo. Move the Claude project memory folder `C:\Users\eugenio\.claude\projects\C--Users-eugenio-dev-project-cirrus` to the new path's key, or the memory and session history stop loading. Recreate or remove stale worktrees (`git worktree prune`).

### Task 8: Release and real-app check

- [ ] **Step 1: Bump** the workspace version to 0.6.0 (spec decision 6), `CITATION.cff` too, and refresh `Cargo.lock`.
- [ ] **Step 2: Tag `v0.6.0`.** Watch `release.yml`. Assets: `nebula-0.6.0-x86_64-pc-windows-msvc-setup.exe`, the `.zip`, `nebula-0.6.0-universal-apple-darwin.dmg`.
- [ ] **Step 3: Upgrade check on a machine with Cirrus 0.5.0 installed.** Silent install of the new setup. Expect: one uninstall entry (Nebula), old Start Menu and desktop shortcuts gone, `cirrus-app.exe` gone, `%LOCALAPPDATA%\Nebula` holds the old layout and logs, the old `.cirrus-scene` opens with its edits, saving writes the new names.
- [ ] **Step 4: Real-app check.** `cargo run -p nebula-app -- --open <octree> --screenshot .shots/x.png --screenshot-after 8` (needs a connected desktop). Whole-window screenshot in the report: title bar shows the mark and "nebula", About says Nebula, taskbar icon is the new mark.
- [ ] **Step 5: macOS.** Open the dmg on a Mac if one is available; otherwise say it was not checked.
- [ ] **Step 6: Release notes** state: new name; old scene files still open; DXF layer names changed; macOS shows a new app identity; old installs see "update available" without a link.
- [ ] **Step 7: Re-capture** documentation screenshots listed in Task 5 step 3.
