# Cirrus desktop viewer

Run the viewer from the repository root:

```powershell
cargo run --release -p cirrus-app
```

Use **Open cloud...** to select LAS, LAZ, E57, PLY, or an octree's
`metadata.json`; **Open .octree folder...** selects a cache directory. Each
input opens as a separate cloud. Opening, conversion, and reader initialization
run in the background. **Cancel opening** cancels the latest opening job.
The **Conversion** controls default to 8 GiB of memory and four threads.
If the destination is not writable, **Choose destination...** retries the
source with a selected output directory.

The mouse controls apply while the pointer is over the viewport. Left drag
orbits, middle drag pans, and the wheel zooms. A drag that starts in the
viewport remains active if the pointer leaves it. **Fit** restores a view of the
whole cloud.

The properties panel controls point size from 1 to 20 physical pixels and
offers uniform, RGB, intensity, and elevation coloring. RGB and intensity are
disabled when the loaded metadata cannot supply useful values. In particular,
an RGB attribute whose recorded minimum and maximum are all zero is explained
and disabled; the viewer falls back to intensity when available, then elevation.

The status bar distinguishes opening, detail loading, ready, closing, and
cloud-specific errors. **Close** waits for renderer workers to release the
octree before removing it from the cloud list.

## Native survey smoke

Verified on Windows on 2026-09-06 with the locked release build, using the
NVIDIA GeForce RTX 4050 Laptop GPU (Vulkan, driver 580.97).

Opening `.pointclouds/theatro-cirrus.octree/metadata.json` through the native
file picker displayed the 289,203,828-point survey with 2,000,000 points visible.
The fitted survey appeared centered at a usable scale. Its all-zero RGB range
disabled RGB with an explanation and selected intensity. Left orbit, middle pan,
wheel zoom, Fit, elevation/uniform coloring, and changing point size from 2 to 3
pixels all changed the view as expected. Detail loading returned to Ready while
the window remained responsive. Close cleared the cloud and viewport.

Opening `.pointclouds/color-grid.octree` through the native folder picker
displayed all 160,000 points with a continuous RGB gradient. Intensity was
disabled with the missing-attribute explanation. The window remained responsive
through resizing to 900x600 and back to 1280x800, then exited with code 0.

Local evidence is in `target/round02-task5-*.png`, the UI stdout/stderr logs, and
the build/test/Clippy logs. Native stderr was empty. These observations establish
the first usable viewer smoke; they do not measure first-point latency, frame-time
percentiles, precise scale accuracy, or the ten-minute lifecycle acceptance.

A follow-up integration smoke verified that hiding and showing the survey,
then panning it fully off-screen and using Fit, restores its 2,000,000 visible
points without additional input. Workers now wake the UI when they publish
selection or loading results. A delayed-selection regression also verifies
notification when read/upload counters are zero and silence while idle.
Evidence: `target/round02-task5-wake-*.png` and `target/round02-wakeup-*.log`.

## Theater source color audit

A direct binary scan of every point in
`.pointclouds/THEATRO JOSE DE ALENCAR REV00 1.1 CROP DEC.las` found zero nonzero
RGB records among 289,203,828 points. This is an uncompressed LAS 1.2 format-2
file: its RGB fields are present but all three channels are zero. Full scans of
both `theatro-cirrus.octree` and `theatro-laz-cirrus.octree` matched. The original
LAS therefore already lacks usable RGB; these Cirrus conversions did not remove
it. A positive control found nonzero RGB in all 160,000 color-grid records and
channel ranges of 0..65535. Audit script/results: `target/theater-rgb-audit.ps1`
and `target/theater-rgb-audit.json`. Source and cache files were opened read-only.
