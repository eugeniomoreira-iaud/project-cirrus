# Round 02 Desktop Viewer Acceptance

Status: **evidence pending**. No run below has been performed on real GPU
hardware yet. Nothing in this document is a passing verdict until the pending
fields are filled from an actual report.

## What the orbit measures

`cirrus-app --open <octree> --acceptance-report <file.json>` opens an existing
octree, resizes the window until the central viewport is 1920 x 1080 physical
pixels, waits for the first nonempty draw of that cloud and for loading to
settle (or a 120 s timeout, recorded as `wait_timed_out`), then orbits the
scene camera one full turn per 60 s for `--orbit-seconds` (default 60) of
monotonic wall time. Navigating the viewport while recording cancels it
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

The report passes only if all of these hold: at least one valid frame sample,
p95 frame interval <= 33.3 ms, `--orbit-seconds` >= 60 and at least 60 s
recorded, a hardware (non-CPU) adapter, a 1920 x 1080 viewport for the whole
orbit, a first coarse draw <= 2000 ms, and no sample above the point, CPU-cache
or GPU-cache budget. `failures` lists every unmet condition.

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
