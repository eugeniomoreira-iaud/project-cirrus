# Round 02 Desktop Viewer Acceptance

Status: **evidence pending**. No run below has been performed on real GPU
hardware yet. Nothing in this document is a passing verdict until the pending
fields are filled from an actual report.

## What the orbit measures

`cirrus-app --open <octree> --acceptance-report <file.json>` opens an existing
octree, resizes the window until the central viewport is 1920 x 1080 physical
pixels, waits for the first nonempty draw of that cloud and for loading to
settle (no pending loads; upload backlog and visible points unchanged for
1 s), or for a 120 s timeout recorded as `wait_timed_out`. It then orbits the
scene camera one full turn per 60 s for `--orbit-seconds` of monotonic wall
time (default 60; needs `--acceptance-report`, which needs `--open`). Navigating the viewport while recording cancels it
without writing a report. The report is written by a background thread; the
status bar shows `Recording acceptance orbit` and then
`Acceptance report saved: <path>`.

Report fields:

- `frame_interval_ms`: begin-to-begin event-loop cadence, including scheduler
  and presentation waits. It is not a hardware scanout measurement.
- `cpu_work_ms`: app update work for the frame only, not presentation.
- `gpu_ms`: not measured; always `null`.
- `first_coarse_ms`: from accepting the `--open` path until the GPU queue
  finished the work submitted with the first nonempty draw of that cloud. This
  is a conservative proxy for the first rendered image, not reader-open time.
- `visible_points`, `cpu_cache_bytes`, `gpu_cache_bytes`, `retired_gpu_bytes`:
  renderer counters per frame. `point_budget` and the cache limits are the
  configured `RenderLimits`.
- `rss`: process resident set sampled once a second by a worker thread.
- `octree_file_bytes_logical`: the octree directory's file sizes. These are
  logical bytes, not resident mapped pages. Hierarchy overhead is not reported
  separately.
- `adapter`, `hardware_adapter`, `total_memory_bytes`, `viewport`,
  `viewport_constant`: the environment the run actually used.

The report passes only if all of these hold (`failures` lists every unmet one):

- Valid frame samples (finite, non-negative) with p95 frame interval <= 33.3 ms.
- `--orbit-seconds` >= 60 and at least 60 s recorded.
- A discrete or integrated GPU adapter; CPU (WARP), virtual and other adapters
  fail.
- A 1920 x 1080 central viewport for the whole orbit.
- First coarse draw recorded and <= 2000 ms.
- The wait for first draw, stable loading and viewport did not time out.
- Configured limits equal the spec: 2,000,000 points, 512 MiB CPU cache,
  512 MiB GPU cache.
- No sample above the spec budgets; the GPU charge is `gpu_cache_bytes +
  retired_gpu_bytes`.
- Every recorded frame has `visible_points > 0`.
- Octree logical size is known and nonzero (recursive file-size sum).

Thresholds chosen by Claude, not taken from the spec: summed frame intervals
within 5% of recorded seconds; at least 600 samples (10 fps over 60 s); no
frame interval above 250 ms (stall cap).

The report path is deleted when acceptance mode starts and the new report is
written to `<path>.tmp` and renamed into place, so a stale or partial report
never reads as this run's result.

## Running it

Use a display large enough for a 1920 x 1080 viewport plus the side panels,
title bar and status bar (for example 2560 x 1440 at 100% scaling). Do not
maximize the window; the app resizes it itself. Plug in the laptop and select
the power plan you want recorded. Run from the repository root in PowerShell:

```powershell
cargo build --release -p cirrus-app --locked
New-Item -ItemType Directory -Force target\acceptance | Out-Null
git rev-parse HEAD | Out-File target\acceptance\environment.txt
rustc -Vv | Out-File -Append target\acceptance\environment.txt
powercfg /getactivescheme | Out-File -Append target\acceptance\environment.txt
Get-CimInstance Win32_VideoController |
    Format-List Name, DriverVersion, CurrentHorizontalResolution, CurrentVerticalResolution |
    Out-File -Append target\acceptance\environment.txt
Get-CimInstance Win32_ComputerSystem |
    Format-List TotalPhysicalMemory | Out-File -Append target\acceptance\environment.txt
```

Smoke run on the drone octree (warm-up run first, then the measured run):

```powershell
.\target\release\cirrus-app.exe --open C:\Users\eugenio.moreira\cirrus-data\tja-drone.octree --acceptance-report target\acceptance\drone-warmup.json
.\target\release\cirrus-app.exe --open C:\Users\eugenio.moreira\cirrus-data\tja-drone.octree --acceptance-report target\acceptance\drone-orbit.json
```

Exact 2B octree (replace the path with the real octree directory):

```powershell
$octree = 'D:\path\to\survey-2b.octree'
.\target\release\cirrus-app.exe --open $octree --acceptance-report target\acceptance\2b-warmup.json
.\target\release\cirrus-app.exe --open $octree --acceptance-report target\acceptance\2b-orbit.json
```

Each run ends with `Acceptance report saved` in the status bar; close the
window afterwards. Summarize a report with:

```powershell
Get-Content target\acceptance\2b-orbit.json -Raw | ConvertFrom-Json |
    Format-List passed, failures, adapter, viewport, first_coarse_ms, wait_timed_out,
        recorded_secs, p95_frame_interval_ms, max_frame_interval_ms,
        octree_file_bytes_logical, total_memory_bytes
```

While the orbit runs, confirm by eye that the cloud's pixels are visible in the
viewport; the report cannot prove that.

## Release build record

Status: **build recorded, launch evidence pending**. The executable was built
but nobody has launched it or run the manual checks (Open, drag and drop,
conversion, view controls, measurements, Save scene and reopen).

| Item | Value |
| --- | --- |
| Command | `cargo build --locked --release -p cirrus-app` |
| Executable | `target\release\cirrus-app.exe` (not committed) |
| SHA256 | `1237640E35A5F800E266222BC6C0C61F5C425025B6DF10A1025B577E92A80C3E` |
| Size | 16,178,176 bytes |
| Base commit | `dbb76a80ed4765a1c2fe8c54040fe4a4a1df967a` plus the uncommitted `windows_subsystem` change in `crates/cirrus-app/src/main.rs`, which the handoff commit adds |
| rustc | `rustc 1.100.1 (20ddd0171 2026-11-25)` |
| Subsystem | Windows GUI (PE header value 2); no console window |

Startup errors in the release build show a native error dialog because there
is no console. Instructions for users are in [desktop-viewer.md](desktop-viewer.md).

## Evidence

| Item | Drone octree | 2B octree |
| --- | --- | --- |
| Commit / rustc | PENDING | PENDING |
| GPU / driver / backend | PENDING | PENDING |
| Power plan / RAM | PENDING | PENDING |
| Viewport (physical) | PENDING | PENDING |
| Cache limits / point budget | PENDING | PENDING |
| First coarse draw (ms, warm) | PENDING | PENDING |
| Recorded seconds / samples | PENDING | PENDING |
| p95 / max frame interval (ms) | PENDING | PENDING |
| Peak visible points | PENDING | PENDING |
| Peak CPU / GPU cache (MiB) | PENDING | PENDING |
| RSS range (MiB) | PENDING | PENDING |
| Octree logical bytes | PENDING | PENDING |
| Stalls (frames > 33.3 ms) | PENDING | PENDING |
| Visible pixels confirmed by eye | PENDING | PENDING |
| Report `passed` / `failures` | PENDING | PENDING |

Verdict: **PENDING**. A missing GPU, missing octree, empty sample set or
shortened orbit is a failure, never a pass.
