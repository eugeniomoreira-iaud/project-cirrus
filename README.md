# Project Nebula

Fast, out-of-core point cloud viewer and toolkit. Built for multi-billion-point
scans on a laptop.

Nebula is a CloudCompare alternative with a different foundation: clouds live on
disk as a multi-resolution octree and stream to the GPU on demand, so the
dataset never has to fit in RAM or VRAM. Rust core, egui + wgpu interface.

## Goals

1. **Render** billions of points smoothly on an RTX-class laptop.
2. **Open** huge files in milliseconds after a one-time conversion.
3. **Process** with every core and the GPU: subsample, normals, distances, registration.

Documentation: <https://eugeniomoreira-iaud.github.io/project-nebula/>

Domain focus: terrestrial laser scanning and photogrammetry for heritage
documentation (HBIM), but nothing in the core is heritage-specific.

## Status

Round 01 (`nebula-core`: format, reader, converter, `nebula-convert` CLI) is
complete. Round 02 (desktop viewer: `nebula-render`, `nebula-app`) is near
complete: the viewer opens, converts and renders clouds with navigation, a view
cube, eye-dome lighting, transform, clip, inspect and measure tools, undo/redo,
and scene save/open. Acceptance evidence on real GPU hardware is pending; see
[`docs/round-02-acceptance.md`](docs/round-02-acceptance.md). Progress:
[`docs/plans/round-02/PROGRESS.md`](docs/plans/round-02/PROGRESS.md). Usage:
[`docs/desktop-viewer.md`](docs/desktop-viewer.md).

Rounds 03 to 05 add the editing and registration workflows for v0.2.0. Round 03
adds point classes and non-destructive edits (lasso, plane and filter selections
that move points into named deleted layers), LAS/LAZ export of the edited clouds
and a processing report. Round 04 brings the interface to the design system
([`docs/design/design-system.md`](docs/design/design-system.md)). Round 05 adds
registration: Align by pairs aligns one cloud to another from picked point
pairs, and Fine align (ICP) refines the result with a multi-level ICP on the shared part,
and lets you review the result (with charts and a residual colour map) before
you apply it as one undo step. A registration report records the pairs, the
refinement and the charts. Registration is tested on synthetic scenes;
acceptance on a 2B+ point project and on real GPU hardware is still pending. Progress: [`docs/plans/done/round-05/PROGRESS.md`](docs/plans/done/round-05/PROGRESS.md).

Rounds 06 to 09 are complete: grouped tools and dockable panels, orthophoto
export and georeferencing (06); render looks, saved views and camera paths (07);
analysis, with cloud-to-cloud and M3C2 distances and plane fitting (08);
classification, with ground, height above ground, vegetation, contours and plane
segmentation (09). Owner checks on real hardware and 2B+ point projects are
still pending.

Round 10 makes Fine align automatic: by default it picks its own
start distance and sample size, in passes. Progress:
[`docs/plans/done/round-10/PROGRESS.md`](docs/plans/done/round-10/PROGRESS.md).

Round 11 adds geometric features for v0.4.0: Analyse > Geometric features
computes planarity, linearity, verticality, roughness, dip, dip direction and
nine more per-point features over a radius and keeps each as a scalar field.
Scalar fields gain colour ramps and Hide outside range. Progress:
[`docs/plans/done/round-11/PROGRESS.md`](docs/plans/done/round-11/PROGRESS.md).

Round 12 adds Split, Clone and Merge for v0.5.0: Split by class, by scalar
range and by source turn a cloud into parts; Merge writes two or more clouds
into one new cache that keeps every field and a Source field. Progress:
[`docs/plans/round-12/PROGRESS.md`](docs/plans/round-12/PROGRESS.md).

Known limits in v0.5.0: the macOS checks
([checklist](docs/release/v0.3.0-mac-checklist.md), sections 2 to 5) are not
done; vegetation classification runs below its speed target, and ground
classification does on clouds near 1 M points; Merge and Split by source were tested headless only, not yet by hand in the app; installers are not code-signed.

## Architecture

Cargo workspace:

| Crate | Purpose |
|---|---|
| `nebula-core` | On-disk octree format (Potree 2.0 compatible), memory-mapped reader, converter from LAS/LAZ, E57, PLY |
| `nebula-render` | wgpu renderer: LOD traversal, node streaming cache, eye-dome lighting, color modes |
| `nebula-app` | egui application: multi-cloud scene, navigation, segment, clip, measure, transform |

Specs live in `docs/specs/`, implementation plans in `docs/plans/`; finished rounds are under `done/`, superseded documents under `obsolete/`.
Agent rules: [`AGENTS.md`](AGENTS.md).

## Why not CloudCompare

CloudCompare loads whole clouds into RAM and VRAM, renders through OpenGL point
sprites without level of detail, and runs most operations on one thread. That
caps practical datasets around a few hundred million points on a workstation.
Nebula starts from the opposite assumption: the cloud is bigger than memory.

## Formats

Input: LAS/LAZ, E57, PLY (binary and ASCII). Attributes: position, RGB,
intensity, optional normals, arbitrary extra scalars.

Native storage: Potree 2.0 octree directory (`metadata.json`, `hierarchy.bin`,
`octree.bin`). Output opens directly in the Potree web viewer.

## Building

The core library declares Rust 1.85. The desktop crates and their direct graphics
dependencies declare Rust 1.88. The current workspace lockfile is tested with
Rust 1.100.1, pinned in `rust-toolchain.toml`; this does not establish a
workspace-wide minimum supported version.

```
cargo build --locked --release
```

The viewer executable is `target/release/nebula-app.exe` (Windows release builds
open no console window). Run it by double-clicking it, or with:

```
cargo run --release -p nebula-app
```

## Installing a test build

Download an installer from the repository's GitHub Releases page:

- Windows: `nebula-<version>-x86_64-pc-windows-msvc-setup.exe` installs for the
  current user without administrator rights. The `.zip` holds a portable
  `nebula-app.exe`.
- macOS (Apple Silicon and Intel): open `nebula-<version>-universal-apple-darwin.dmg`
  and drag Nebula into Applications.

Builds are not code-signed, so the operating system warns on first launch:

- Windows SmartScreen ("Windows protected your PC"): click **More info**, then
  **Run anyway**.
- macOS Gatekeeper ("cannot be opened" or "unidentified developer"): right-click
  Nebula in Applications and choose **Open**. On macOS 15 and later, try to open
  it once, then go to System Settings > Privacy & Security and click
  **Open Anyway**. Alternatively, in Terminal:

  ```
  xattr -dr com.apple.quarantine /Applications/Nebula.app
  ```

### Debug mode

Turn on **Debug mode** in the status bar to record a usage log (events and
per-frame timings, JSON Lines) for each session. The setting persists across
restarts. Each log starts with the app version, operating system, CPU, memory
and graphics adapter. The folder button next to the switch opens the log
folder: `%LOCALAPPDATA%\Nebula\logs` on Windows,
`~/Library/Application Support/Nebula/logs` on macOS. Send the `.jsonl` files
from there. Developers can still pass `--dev-log <file>` instead.

## Releasing

1. Set `version` in the root `Cargo.toml` (`[workspace.package]`) and commit on
   `main`.
2. Tag and push the same version:

   ```
   git tag v0.1.0
   git push origin v0.1.0
   ```

`.github/workflows/release.yml` checks the tag against the crate version, builds
the Windows installer and portable zip and the universal macOS `.dmg`, and
publishes them to a GitHub Release named after the tag.

## License

[Apache License 2.0](LICENSE). You may use, change and sell the code. If you
redistribute it, or a modified version, keep the attribution in [NOTICE](NOTICE).
If you use it in research or published work, please cite it (see
[CITATION.cff](CITATION.cff)); the citation is a request, not a licence term.

## Third-party fonts

The app bundles Inter and JetBrains Mono (SIL Open Font License 1.1) and Roboto Slab (Apache License 2.0). Font files and their licence texts live in `crates/nebula-app/assets/fonts/`. Fonts are static instances of the upstream variable fonts; Inter's private-use character mappings are removed.
