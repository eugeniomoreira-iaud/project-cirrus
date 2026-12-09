# Project Cirrus

Fast, out-of-core point cloud viewer and toolkit. Built for multi-billion-point
scans on a laptop.

Cirrus is a CloudCompare alternative with a different foundation: clouds live on
disk as a multi-resolution octree and stream to the GPU on demand, so the
dataset never has to fit in RAM or VRAM. Rust core, egui + wgpu interface.

## Goals

1. **Render** billions of points smoothly on an RTX-class laptop.
2. **Open** huge files in milliseconds after a one-time conversion.
3. **Process** with every core and the GPU: subsample, normals, distances, registration.

Domain focus: terrestrial laser scanning and photogrammetry for heritage
documentation (HBIM), but nothing in the core is heritage-specific.

## Status

Round 01 (`cirrus-core`: format, reader, converter, `cirrus-convert` CLI) is
complete. Round 02 (desktop viewer: `cirrus-render`, `cirrus-app`) is near
complete: the viewer opens, converts and renders clouds with navigation, a view
cube, eye-dome lighting, transform, clip, inspect and measure tools, undo/redo,
and scene save/open. Acceptance evidence on real GPU hardware is pending; see
[`docs/round-02-acceptance.md`](docs/round-02-acceptance.md). Point deletion and
export are Round 03. Progress:
[`docs/plans/round-02/PROGRESS.md`](docs/plans/round-02/PROGRESS.md). Usage:
[`docs/desktop-viewer.md`](docs/desktop-viewer.md).

## Architecture

Cargo workspace:

| Crate | Purpose |
|---|---|
| `cirrus-core` | On-disk octree format (Potree 2.0 compatible), memory-mapped reader, converter from LAS/LAZ, E57, PLY |
| `cirrus-render` | wgpu renderer: LOD traversal, node streaming cache, eye-dome lighting, color modes |
| `cirrus-app` | egui application: multi-cloud scene, navigation, segment, clip, measure, transform |

Specs live in `docs/specs/round-*/`, implementation plans in `docs/plans/round-*/`.
Agent rules: [`AGENTS.md`](AGENTS.md).

## Why not CloudCompare

CloudCompare loads whole clouds into RAM and VRAM, renders through OpenGL point
sprites without level of detail, and runs most operations on one thread. That
caps practical datasets around a few hundred million points on a workstation.
Cirrus starts from the opposite assumption: the cloud is bigger than memory.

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

The viewer executable is `target/release/cirrus-app.exe` (Windows release builds
open no console window). Run it by double-clicking it, or with:

```
cargo run --release -p cirrus-app
```

## License

To be decided before first release.
