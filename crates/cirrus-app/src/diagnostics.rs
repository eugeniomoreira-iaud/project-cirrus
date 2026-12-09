//! Acceptance diagnostics: frame metrics, a repeatable camera orbit and the
//! JSON report written by `--acceptance-report`.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender, TryRecvError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use cirrus_render::{Camera, CloudKey, RenderLimits, RenderStats};
use eframe::egui;

/// Required frame-interval p95 for a passing orbit.
pub const FRAME_BUDGET_MS: f64 = 33.3;
/// Required orbit length; shorter recordings never pass.
pub const REQUIRED_ORBIT_SECS: u64 = 60;
/// Required physical size of the central viewport.
pub const TARGET_VIEWPORT: [u32; 2] = [1920, 1080];
/// Required warm first coarse draw latency.
pub const FIRST_COARSE_BUDGET_MS: f64 = 2000.0;
/// How long acceptance mode waits for the first draw, stable loading and the
/// target viewport before recording anyway and noting the timeout.
const WAIT_TIMEOUT: Duration = Duration::from_secs(120);

const TIMING_NOTE: &str = "frame_interval_ms is begin-to-begin event-loop cadence, \
including scheduler and presentation waits; it is not a hardware scanout measurement. \
cpu_work_ms is app update work only, not presentation. gpu_ms is not measured (None). \
first_coarse_ms runs from accepting the --open path until the GPU queue finished the work \
submitted with the first nonempty draw of that cloud, a conservative proxy for the first \
rendered image. octree_file_bytes_logical is the octree's file sizes, not resident pages. \
Hierarchy overhead is not reported separately.";

#[derive(clap::Parser)]
pub struct LaunchOptions {
    /// Existing octree directory or metadata.json to open at startup.
    #[arg(long)]
    pub open: Option<PathBuf>,
    /// Record the acceptance orbit after opening and write a JSON report here.
    #[arg(long, requires = "open")]
    pub acceptance_report: Option<PathBuf>,
    #[arg(long, default_value_t = 60)]
    pub orbit_seconds: u64,
}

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

#[derive(Clone, Debug, serde::Serialize)]
pub struct RssSample {
    pub elapsed_secs: f64,
    pub rss_bytes: u64,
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

pub fn orbit_camera(start: &Camera, elapsed_secs: f64) -> Camera {
    let mut camera = start.clone();
    camera.yaw += std::f64::consts::TAU * elapsed_secs / 60.0;
    camera
}

/// Collects one sample per frame after the first: begin-to-begin interval and
/// begin-to-end app work.
#[derive(Default)]
pub struct FrameRecorder {
    previous_begin: Option<Instant>,
    current: Option<(Instant, f64)>,
    samples: Vec<FrameSample>,
}

impl FrameRecorder {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn begin_frame(&mut self, now: Instant) {
        self.current = self
            .previous_begin
            .map(|previous| (now, millis(now - previous)));
        self.previous_begin = Some(now);
    }

    pub fn end_frame(&mut self, now: Instant, stats: RenderStats) {
        if let Some((begin, frame_interval_ms)) = self.current.take() {
            self.samples.push(FrameSample {
                frame_interval_ms,
                cpu_work_ms: millis(now - begin),
                gpu_ms: None,
                visible_points: stats.visible_points,
                cpu_cache_bytes: stats.cpu_bytes,
                gpu_cache_bytes: stats.gpu_bytes,
                retired_gpu_bytes: stats.retired_gpu_bytes,
            });
        }
    }

    pub fn into_samples(self) -> Vec<FrameSample> {
        self.samples
    }
}

#[derive(Debug, Default, serde::Serialize)]
pub struct AcceptanceReport {
    pub passed: bool,
    pub failures: Vec<String>,
    pub timing_note: String,
    pub octree: PathBuf,
    pub octree_file_bytes_logical: u64,
    pub adapter: String,
    pub hardware_adapter: bool,
    pub total_memory_bytes: u64,
    pub viewport: [u32; 2],
    pub viewport_constant: bool,
    pub point_budget: u64,
    pub cpu_cache_limit_bytes: u64,
    pub gpu_cache_limit_bytes: u64,
    pub first_coarse_ms: Option<f64>,
    pub wait_timed_out: bool,
    pub orbit_seconds: u64,
    pub recorded_secs: f64,
    pub p95_frame_interval_ms: Option<f64>,
    pub max_frame_interval_ms: Option<f64>,
    pub samples: Vec<FrameSample>,
    pub rss: Vec<RssSample>,
}

impl AcceptanceReport {
    /// Computes the summary and verdict; missing or partial evidence fails.
    pub fn finalize(&mut self) {
        let intervals = self
            .samples
            .iter()
            .map(|sample| sample.frame_interval_ms)
            .collect::<Vec<_>>();
        self.p95_frame_interval_ms = p95_nearest_rank(&intervals);
        self.max_frame_interval_ms = intervals.iter().copied().reduce(f64::max);
        self.timing_note = TIMING_NOTE.to_owned();
        let mut failures = Vec::new();
        match self.p95_frame_interval_ms {
            None => failures.push("no valid frame samples".to_owned()),
            Some(p95) if p95 > FRAME_BUDGET_MS => failures.push(format!(
                "p95 frame interval {p95:.1} ms exceeds {FRAME_BUDGET_MS} ms"
            )),
            Some(_) => {}
        }
        if self.orbit_seconds < REQUIRED_ORBIT_SECS
            || self.recorded_secs < REQUIRED_ORBIT_SECS as f64
        {
            failures.push(format!(
                "orbit recorded {:.1} s, {REQUIRED_ORBIT_SECS} s required",
                self.recorded_secs
            ));
        }
        if !self.hardware_adapter {
            failures.push("no hardware GPU adapter".to_owned());
        }
        if self.viewport != TARGET_VIEWPORT || !self.viewport_constant {
            failures.push(format!(
                "central viewport {:?} was not 1920 x 1080 for the whole orbit",
                self.viewport
            ));
        }
        match self.first_coarse_ms {
            None => failures.push("no first coarse draw recorded".to_owned()),
            Some(ms) if ms > FIRST_COARSE_BUDGET_MS => failures.push(format!(
                "first coarse draw {ms:.0} ms exceeds {FIRST_COARSE_BUDGET_MS} ms"
            )),
            Some(_) => {}
        }
        if self.samples.iter().any(|sample| {
            sample.visible_points > self.point_budget
                || sample.cpu_cache_bytes > self.cpu_cache_limit_bytes
                || sample.gpu_cache_bytes > self.gpu_cache_limit_bytes
        }) {
            failures.push("point, CPU cache or GPU cache budget exceeded".to_owned());
        }
        self.passed = failures.is_empty();
        self.failures = failures;
    }
}

enum Phase {
    Waiting,
    Recording {
        start: Instant,
        /// Captured at the first recorded frame.
        camera: Option<Camera>,
        recorder: FrameRecorder,
        rss: (Sender<()>, JoinHandle<Vec<RssSample>>),
    },
    Writing(Receiver<Result<(), String>>),
    Done(String),
}

/// Acceptance mode: waits for the `--open` cloud, records the orbit and hands
/// the report to a writer thread.
pub struct Acceptance {
    path: PathBuf,
    job: Option<u64>,
    cloud: Option<CloudKey>,
    accepted: Instant,
    first_draw_done: Option<Receiver<Instant>>,
    phase: Phase,
    report: AcceptanceReport,
}

impl Acceptance {
    pub fn new(
        path: PathBuf,
        orbit_seconds: u64,
        job: Option<u64>,
        accepted: Instant,
        render_state: Option<&eframe::egui_wgpu::RenderState>,
        limits: RenderLimits,
    ) -> Self {
        let info = render_state.map(|state| state.adapter.get_info());
        Self {
            path,
            job,
            cloud: None,
            accepted,
            first_draw_done: None,
            phase: Phase::Waiting,
            report: AcceptanceReport {
                adapter: info.as_ref().map_or_else(
                    || "no wgpu adapter".to_owned(),
                    |info| {
                        format!(
                            "{} ({:?}, {:?}, driver {} {})",
                            info.name,
                            info.backend,
                            info.device_type,
                            info.driver,
                            info.driver_info
                        )
                    },
                ),
                hardware_adapter: info
                    .is_some_and(|info| info.device_type != wgpu::DeviceType::Cpu),
                point_budget: limits.point_budget,
                cpu_cache_limit_bytes: limits.cpu_bytes,
                gpu_cache_limit_bytes: limits.gpu_bytes,
                orbit_seconds,
                viewport_constant: true,
                ..Default::default()
            },
        }
    }

    /// The opening job finished; its cloud is the one the first draw must show.
    pub fn cloud_ready(&mut self, job: u64, key: CloudKey, octree: &Path) {
        if self.job == Some(job) {
            self.cloud = Some(key);
            self.report.octree = octree.to_path_buf();
        }
    }

    /// Drives the orbit camera; call first thing in the frame.
    pub fn begin_frame(&mut self, now: Instant, camera: &mut Camera) {
        let Phase::Recording {
            start,
            camera: start_camera,
            recorder,
            ..
        } = &mut self.phase
        else {
            return;
        };
        let elapsed = now - *start;
        if elapsed < Duration::from_secs(self.report.orbit_seconds) {
            recorder.begin_frame(now);
            let start_camera = start_camera.get_or_insert_with(|| camera.clone());
            *camera = orbit_camera(start_camera, elapsed.as_secs_f64());
            return;
        }
        let Phase::Recording { recorder, rss, .. } =
            std::mem::replace(&mut self.phase, Phase::Done(String::new()))
        else {
            unreachable!("matched above");
        };
        let mut report = std::mem::take(&mut self.report);
        report.recorded_secs = elapsed.as_secs_f64();
        report.samples = recorder.into_samples();
        let path = self.path.clone();
        let (sender, receiver) = mpsc::channel();
        std::thread::spawn(move || {
            let (stop, handle) = rss;
            drop(stop);
            report.rss = handle.join().unwrap_or_default();
            report.octree_file_bytes_logical = file_bytes(&report.octree);
            let mut system = sysinfo::System::new();
            system.refresh_memory();
            report.total_memory_bytes = system.total_memory();
            report.finalize();
            let written = std::fs::File::create(&path)
                .map_err(|error| error.to_string())
                .and_then(|file| {
                    serde_json::to_writer_pretty(std::io::BufWriter::new(file), &report)
                        .map_err(|error| error.to_string())
                });
            let _ = sender.send(written);
        });
        self.phase = Phase::Writing(receiver);
    }

    /// Records the frame and advances the state machine; call last in the frame.
    pub fn end_frame(
        &mut self,
        ctx: &egui::Context,
        viewport: [u32; 2],
        interacting: bool,
        first_drawn: &[CloudKey],
        stats: RenderStats,
        render_state: Option<&eframe::egui_wgpu::RenderState>,
    ) {
        let now = Instant::now();
        match &mut self.phase {
            Phase::Waiting => {
                if let (Some(key), None, Some(state)) =
                    (self.cloud, &self.first_draw_done, render_state)
                {
                    if first_drawn.contains(&key) {
                        let (sender, receiver) = mpsc::channel();
                        state.queue.on_submitted_work_done(move || {
                            let _ = sender.send(Instant::now());
                        });
                        self.first_draw_done = Some(receiver);
                    }
                }
                if let (None, Some(done)) = (self.report.first_coarse_ms, &self.first_draw_done) {
                    if let Ok(done) = done.try_recv() {
                        self.report.first_coarse_ms = Some(millis(done - self.accepted));
                    }
                }
                // [1, 1] means no renderer drew a viewport this frame.
                if viewport != TARGET_VIEWPORT && viewport != [1, 1] {
                    request_viewport(ctx, viewport);
                }
                let ready = self.report.first_coarse_ms.is_some()
                    && stats.pending_loads == 0
                    && stats.pending_uploads == 0
                    && viewport == TARGET_VIEWPORT;
                let timed_out = now - self.accepted >= WAIT_TIMEOUT;
                if ready || timed_out {
                    self.report.wait_timed_out = !ready;
                    self.report.viewport = viewport;
                    self.phase = Phase::Recording {
                        start: now,
                        camera: None,
                        recorder: FrameRecorder::new(),
                        rss: spawn_rss_sampler(),
                    };
                }
                ctx.request_repaint_after(Duration::from_millis(100));
            }
            Phase::Recording { recorder, .. } => {
                if interacting {
                    self.phase =
                        Phase::Done("Acceptance recording cancelled by navigation".to_owned());
                    return;
                }
                recorder.end_frame(now, stats);
                self.report.viewport_constant &= viewport == self.report.viewport;
                ctx.request_repaint();
            }
            Phase::Writing(receiver) => match receiver.try_recv() {
                Ok(Ok(())) => {
                    self.phase =
                        Phase::Done(format!("Acceptance report saved: {}", self.path.display()))
                }
                Ok(Err(error)) => {
                    self.phase = Phase::Done(format!("Acceptance report failed: {error}"))
                }
                Err(TryRecvError::Disconnected) => {
                    self.phase = Phase::Done("Acceptance report writer stopped".to_owned())
                }
                Err(TryRecvError::Empty) => ctx.request_repaint_after(Duration::from_millis(100)),
            },
            Phase::Done(_) => {}
        }
    }

    pub fn status(&self) -> String {
        match &self.phase {
            Phase::Waiting => {
                "Acceptance: waiting for first draw, stable loading and a 1920 x 1080 viewport"
                    .to_owned()
            }
            Phase::Recording { start, .. } => format!(
                "Recording acceptance orbit — {} / {} s (navigate to cancel)",
                start.elapsed().as_secs(),
                self.report.orbit_seconds
            ),
            Phase::Writing(_) => "Writing acceptance report".to_owned(),
            Phase::Done(message) => message.clone(),
        }
    }
}

fn millis(duration: Duration) -> f64 {
    duration.as_secs_f64() * 1000.0
}

/// Asks the window to grow or shrink until the central viewport hits the target.
fn request_viewport(ctx: &egui::Context, viewport: [u32; 2]) {
    let Some(inner) = ctx.input(|input| input.viewport().inner_rect) else {
        return;
    };
    let pixels_per_point = ctx.pixels_per_point();
    let delta = egui::vec2(
        (TARGET_VIEWPORT[0] as f32 - viewport[0] as f32) / pixels_per_point,
        (TARGET_VIEWPORT[1] as f32 - viewport[1] as f32) / pixels_per_point,
    );
    ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(inner.size() + delta));
}

/// Samples this process's resident set once a second until the sender drops.
fn spawn_rss_sampler() -> (Sender<()>, JoinHandle<Vec<RssSample>>) {
    let (stop, stopped) = mpsc::channel::<()>();
    let start = Instant::now();
    let handle = std::thread::spawn(move || {
        let mut system = sysinfo::System::new();
        let pid = sysinfo::get_current_pid().ok();
        let mut samples = Vec::new();
        loop {
            if let Some(pid) = pid {
                system.refresh_processes(sysinfo::ProcessesToUpdate::Some(&[pid]), true);
                if let Some(process) = system.process(pid) {
                    samples.push(RssSample {
                        elapsed_secs: start.elapsed().as_secs_f64(),
                        rss_bytes: process.memory(),
                    });
                }
            }
            if !matches!(
                stopped.recv_timeout(Duration::from_secs(1)),
                Err(RecvTimeoutError::Timeout)
            ) {
                return samples;
            }
        }
    });
    (stop, handle)
}

/// Sum of the octree directory's file sizes (logical, not resident).
fn file_bytes(directory: &Path) -> u64 {
    std::fs::read_dir(directory)
        .map(|entries| {
            entries
                .filter_map(|entry| entry.ok()?.metadata().ok())
                .filter(|metadata| metadata.is_file())
                .map(|metadata| metadata.len())
                .sum()
        })
        .unwrap_or(0)
}
