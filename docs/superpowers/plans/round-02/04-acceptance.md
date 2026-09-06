# Desktop Viewer Acceptance Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Prove the viewer works on the user's real survey and exact 2B octree, then deliver a runnable Windows executable and usage instructions.

**Architecture:** Add a small diagnostics mode to the existing app. Capture raw frame intervals and resource counters, replay a fixed camera orbit, and separate automated acceptance from manual interaction evidence.

**Tech Stack:** Plans 01–03 dependencies, std::time::Instant, serde JSON, existing sysinfo, Windows PowerShell.

**Spec:** `docs/superpowers/specs/round-02/desktop-viewer-design.md`

## Global Constraints

- Plans 01–03 must be complete and runnable. `00-overview.md` supplies shared contracts.
- Warm existing octree first coarse draw <= 2 seconds; conversion excluded.
- Physical viewport 1920 x 1080, 2,000,000 point budget, 60-second orbit after loading, p95 frame interval <= 33.3 ms.
- CPU and GPU cloud budgets: 512 MiB each. Charge in-flight and retired resources.
- Run 10-minute navigation/close/reopen exercise; no per-cycle resource leak.
- Record GPU/driver, power mode, RAM, exact compiler/commit, viewport dimensions, cache limits, visible points, and stalls.
- Distinguish frame interval, CPU work duration, optional GPU duration, cache accounting, RSS and mapped-file size. One does not substitute for another.
- Deletion/export remain Round 03. No boot settings, system cache flushing, or fixture deletion.
- Actual evidence is required. No unavailable GPU, missing fixture, empty sample set, or shortened orbit can yield a passing verdict.

## Task 1: Frame metrics and repeatable orbit

**Files:** Create `crates/cirrus-app/src/diagnostics.rs` and
`crates/cirrus-app/tests/acceptance_metrics.rs`; modify lib.rs, app.rs, main.rs,
app Cargo.toml (declare clap and sysinfo using core's existing constraints) and Cargo.lock;
create `docs/round-02-acceptance.md` with instructions and pending evidence labels.
**Consumes:** `Scene.camera`, `Scene.limits`, `ViewerEngine::stats()` and
`RenderStats`. **Produces:** diagnostics types and explicit launch options.

```rust
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct FrameSample {
    pub frame_interval_ms: f64,
    pub cpu_work_ms: f64,
    pub gpu_ms: Option<f64>,
    pub visible_points: u64,
    pub cpu_cache_bytes: u64,
    pub gpu_cache_bytes: u64,
    pub retired_gpu_bytes: u64,
}
pub fn p95_nearest_rank(samples: &[f64]) -> Option<f64> {
    if samples.is_empty() || samples.iter().any(|v| !v.is_finite() || *v < 0.0) {
        return None;
    }
    let mut sorted = samples.to_vec();
    sorted.sort_by(f64::total_cmp);
    let index = ((sorted.len() * 95).div_ceil(100)).saturating_sub(1);
    Some(sorted[index])
}
pub fn orbit_camera(start: &cirrus_render::Camera, elapsed_secs: f64)
    -> cirrus_render::Camera
{
    let mut camera = start.clone();
    camera.yaw += std::f64::consts::TAU * elapsed_secs / 60.0;
    camera
}
```

- [ ] Write tests before copying implementation:

```rust
#[test]
fn p95_rejects_missing_and_invalid_evidence() {
    assert_eq!(p95_nearest_rank(&[]), None);
    assert_eq!(p95_nearest_rank(&[f64::NAN]), None);
    assert_eq!(p95_nearest_rank(&[-1.0]), None);
    assert_eq!(p95_nearest_rank(&[1.0, 5.0, 3.0, 2.0, 4.0]), Some(5.0));
    let series: Vec<f64> = (1..=100).map(f64::from).collect();
    assert_eq!(p95_nearest_rank(&series), Some(95.0));
}
```

- [ ] Run `cargo test -p cirrus-app --test acceptance_metrics`; expect missing diagnostics module/functions.
- [ ] Implement these functions and `FrameRecorder::new()`,
  `FrameRecorder::begin_frame(now: Instant)` and
  `FrameRecorder::end_frame(now: Instant, stats: RenderStats)`. Begin-to-begin
  intervals include scheduler/presentation waiting; begin-to-end records CPU
  app work. Do not label egui update duration as presentation time. Request
  continuous repaint only during recording. Explicitly report that frame
  intervals are event-loop cadence, not hardware scanout measurements.
- [ ] Measure first coarse latency from UI acceptance of an existing path until
  the first nonempty viewport submission completes. Use a GPU completion event
  associated with that submission; queue work completion is a conservative
  proxy for first rendered image, not reader-open timing. Confirm visible pixels
  in the manual check. First nonempty draw must belong to the requested cloud.
- [ ] Add launch argument parsing to thin main.rs (reuse clap dependency already
  used by core, declared directly in app) and pass options into app.rs:

```rust
#[derive(clap::Parser)]
pub struct LaunchOptions {
    #[arg(long)] pub open: Option<std::path::PathBuf>,
    #[arg(long)] pub acceptance_report: Option<std::path::PathBuf>,
    #[arg(long, default_value_t = 60)] pub orbit_seconds: u64,
}
```

  `--open` calls `OpenManager::submit(OpenRequest::Existing(path))`; the manager allocates the CloudKey;
  normal file-picker launch remains unchanged. The app sets its existing scene
  camera using orbit_camera, not a second renderer. Acceptance mode waits for
  nonempty initial rendering and stable loading or a recorded timeout. It
  collects exactly the requested duration using monotonic wall time, then sends
  samples to a writer thread. Keep report writes off the UI thread. Status says
  Recording/Report saved; normal controls remain available to cancel.
- [ ] Log actual adapter information from eframe's render state and current
  physical viewport size. Resize outer window until the *central viewport*
  measures 1920 x 1080; window decorations/panels do not count toward this area.
  Run on an appropriate display or render that offscreen viewport without
  stretching the workload definition. GPU timestamps are optional diagnostics;
  retain None if unavailable. Do not add mandatory GPU features solely for timing.
- [ ] Sample RSS periodically with sysinfo on a worker; record mapped octree
  logical bytes from file sizes and label them logical, not resident pages.
  Report charged hierarchy overhead separately when available. Do not fabricate
  an RSS-per-mapping split unsupported by platform counters.
- [ ] Run focused/full tests and clippy. Commit named task files:
  `git commit -m "test: instrument desktop viewer acceptance"`.

## Task 2: Performance, lifecycle, and interaction evidence

**Files:** Extend diagnostics.rs and acceptance_metrics.rs; create
`crates/cirrus-app/examples/acceptance_fixture.rs`; populate
`docs/round-02-acceptance.md`; commit measured report data under
`docs/round-02-acceptance/` (small JSON summaries and compressed/raw sample files
only; no point data). Extend app.rs only for the diagnostics hooks below.
**Consumes:** recorded samples and Plan 02 opening/close controls.
**Produces:** explicit verdict logic and completed acceptance record.

```rust
pub struct RunEvidence {
    pub viewport: [u32; 2], pub point_budget: u64,
    pub duration_secs: f64, pub first_coarse_ms: f64,
    pub frames: Vec<FrameSample>,
}
impl RunEvidence {
    pub fn validate(&self) -> Result<(), String>;
}
```

- [ ] Add regressions where a single fast frame over a claimed 60 seconds fails,
  empty samples fail, zero drawn points fail, invalid numeric values fail,
  and retired GPU bytes are included. A proper run has at least 100 valid
  intervals, nonzero visible data, measured duration >= 60, interval sum within
  one second of that duration, exact viewport/budget, and p95 <= 33.3 ms.
  CPU/GPU charged maxima must be <= 536,870,912 bytes. First coarse <= 2000 ms.
- [ ] Run acceptance_metrics; expect failures before validation is implemented.
- [ ] Implement `validate` using explicit predicates and p95_nearest_rank.
  It returns a reason for every failed requirement; never defaults missing JSON
  fields to zero. Scene interaction and lifecycle verdicts remain separate
  required fields in the final report; a performance pass is not full acceptance.
- [ ] Run these exact existing converted fixtures from the repository root:

```powershell
cargo run --locked --release -p cirrus-app -- --open '.pointclouds/theatro-cirrus.octree' --acceptance-report 'docs/round-02-acceptance/survey.json' --orbit-seconds 60
cargo run --locked --release -p cirrus-app -- --open '.pointclouds/synthetic-2b-multi.octree' --acceptance-report 'docs/round-02-acceptance/2b.json' --orbit-seconds 60
```

  Reopen once for warm measurements. Label a first-after-boot run separately if
  naturally available; do not claim the filesystem cache is cold merely because
  the application restarted. Conversion throughput is separate historical Round
  01 evidence; `.pointclouds/theatro-cirrus-bench.laz` is the same 289M survey,
  not a small smoke fixture.
- [ ] During a separate ten-minute exercise, complete ten one-minute cycles:
  open the survey, navigate for 30 seconds, close it, wait for Detached and job
  completion, record resources, then reopen for the next cycle. Extend a cycle
  if completion takes longer; total duration must be at least ten minutes.
  Every close must leave zero cloud buffers/reservations and pending requests
  for that cloud, including GPU retirement after completion. Report per-cycle
  baseline RSS and high-water marks; allocator retention alone is not a leak.
  A persistent monotonic RSS increase requires investigation, even if counters
  report zero. Preserve raw observations and any unresolved discrepancy.
- [ ] Use `.pointclouds/color-grid.octree` plus a newly generated tiny fixture to
  verify RGB/intensity, missing attributes, circular splats, additive detail,
  occlusion, partial draws, and oversized node errors. Tiny fixture generator
  belongs in `crates/cirrus-app/examples/acceptance_fixture.rs`: write an ASCII
  PLY with known RGB/intensity points at [0,0,0], [1,0,0], [0,1,0], convert through
  existing core, and repeat with offset [700000,9500000,100]. Include at least two
  collinear points at different camera depths for picking. Document expected
  positions/colors and measure the known 1-unit segment within 0.01 source units.
- [ ] Exercise transforms with pivot, inside/outside clipping, Undo/Redo, picking
  after resize, Escape during measurement, measurement after cloud translation,
  scene save/reopen, missing-path relink, identity mismatch, and dirty-close
  Save/Discard/Cancel. Store screenshots and exact observed outcomes.
- [ ] Create corruption only in copies of the tiny fixture. Verify missing
  hierarchy, truncated point data, unsupported input, unwritable destination and
  cancelled source conversion leave another cloud responsive. Never alter real
  survey or synthetic-2B files. Run existing GPU regression tests with a real
  adapter and include their output summary.
- [ ] Run focused/full tests, clippy and release build. Record actual results,
  commands, commit, fixture point counts and platform conditions. A failed gate
  keeps the task pending until fixed or the user explicitly changes acceptance.
- [ ] Commit task files and measured evidence:
  `git commit -m "test: record desktop viewer acceptance"`.

## Task 3: Windows executable and user handoff

**Files:** Update `docs/desktop-viewer.md`, README.md, acceptance report, and
`crates/cirrus-app/src/main.rs` (Windows subsystem attribute).
**Consumes:** verified release app and recorded evidence. **Produces:** release
executable path/hash and instructions sufficient for launching without a terminal.

- [ ] Run `cargo build --locked --release -p cirrus-app`. Expect
  `target/release/cirrus-app.exe`; verify the current file exists and record its
  SHA256 using `Get-FileHash`. Keep generated binaries out of Git.
- [ ] Launch that executable through Explorer or a file association-free direct
  launch. Verify Open, drag/drop, source conversion, view controls, measurements,
  Save Scene and reopen. A release build should use the Windows GUI subsystem;
  configure `#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem =
  "windows")]` in main.rs and retain file/UI diagnostics when no console exists.
- [ ] Write concise instructions: executable location, accepted inputs, conversion
  destination/memory controls, orbit/pan/zoom, camera presets, color modes,
  transforms/pivot, clip visibility, picking limitations, source units, scene
  references/relink and cancellation. Explain that clipping does not delete and
  scene save does not export points. Link measured limitations from acceptance.
- [ ] Update README's stale design-phase status to reflect actual completed Round
  02 behavior only. Link Round 01/02 progress and spec paths. No installer,
  signing, automatic update system, or app-store publication is part of this task.
- [ ] Run `git diff --check`, validate documentation paths, repeat release launch
  after any subsystem flag change, and run workspace tests/clippy if code changed.
- [ ] Commit: `git commit -m "docs: document desktop viewer release"`.

## Completion record

Mark this plan complete only when performance, lifecycle, interaction, existing
core regressions, and Windows executable gates all have evidence. The repository
tracker records actual task commit timestamps. The orchestrator handles final
review and integration under the user's existing authorization.
