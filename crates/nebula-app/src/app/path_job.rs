//! Renders a camera path to a PNG sequence and, when `ffmpeg` is on `PATH`, a video.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use eframe::egui;
use nebula_render::quality::RenderedImage;
use nebula_render::quality::{JobReport, JobStep, StillJob, StillSettings};
use nebula_render::ViewerEngine;

use super::NebulaApp;
use crate::path::PathFrames;

pub(super) struct PathRun {
    frames: PathFrames,
    folder: PathBuf,
    name: String,
    fps: u32,
    settings: StillSettings,
    max_dimension: u32,
    viewport: [u32; 2],
    pending: Vec<u32>,
    /// Index into `pending` of the frame being rendered.
    next: usize,
    job: Option<StillJob>,
    /// The cross-fade's second render, and the first one once finished.
    queued: Option<(StillJob, f32)>,
    first: Option<(RenderedImage, f32)>,
    frame_report: JobReport,
    reports: Vec<JobReport>,
    started: Instant,
    video: Option<JoinHandle<Video>>,
}

pub(crate) fn frame_path(folder: &Path, name: &str, frame: u32) -> PathBuf {
    folder.join(format!("{name}_{:05}.png", frame + 1))
}

/// Frames still to render: all, or with `resume` those whose PNG is missing
/// or does not decode.
pub(crate) fn pending_frames(folder: &Path, name: &str, frames: u32, resume: bool) -> Vec<u32> {
    (0..frames)
        .filter(|&frame| !resume || image::open(frame_path(folder, name, frame)).is_err())
        .collect()
}

pub(crate) fn even_size(size: [u32; 2]) -> [u32; 2] {
    size.map(|side| (side & !1).max(2))
}

fn to_linear(byte: u8) -> f32 {
    let c = f32::from(byte) / 255.0;
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

fn to_srgb(linear: f32) -> u8 {
    let c = if linear <= 0.003_130_8 {
        linear * 12.92
    } else {
        1.055 * linear.powf(1.0 / 2.4) - 0.055
    };
    (c * 255.0).round().clamp(0.0, 255.0) as u8
}

/// Mixes two finished RGBA8 sRGB images in linear RGB, `b` by weight `w`.
pub(crate) fn mix_images(a: &[u8], b: &[u8], w: f32) -> Vec<u8> {
    let w = w.clamp(0.0, 1.0);
    let mut out = Vec::with_capacity(a.len());
    for (a, b) in a.as_chunks::<4>().0.iter().zip(b.as_chunks::<4>().0) {
        for i in 0..3 {
            out.push(if w <= 0.0 {
                a[i]
            } else if w >= 1.0 {
                b[i]
            } else {
                to_srgb(to_linear(a[i]) * (1.0 - w) + to_linear(b[i]) * w)
            });
        }
        out.push(255);
    }
    out
}

pub(crate) fn ffmpeg_args(fps: u32, name: &str) -> Vec<String> {
    let mut args: Vec<String> = ["-y", "-framerate"].map(str::to_owned).into();
    args.extend([fps.to_string(), "-i".to_owned(), format!("{name}_%05d.png")]);
    args.extend(["-c:v", "libx264", "-pix_fmt", "yuv420p", "-crf", "18"].map(str::to_owned));
    args.push(format!("{name}.mp4"));
    args
}

pub(crate) enum Video {
    Saved(PathBuf),
    /// The command to run by hand.
    Missing(String),
    /// The command and why it failed.
    Failed(String, String),
}

fn quiet(command: &mut std::process::Command) -> &mut std::process::Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    command
}

/// `ffmpeg -version`, then the encode in `folder`; run on a thread.
pub(crate) fn make_video(program: &str, folder: &Path, fps: u32, name: &str) -> Video {
    let args = ffmpeg_args(fps, name);
    let command = format!("ffmpeg {}", args.join(" "));
    let probe = quiet(std::process::Command::new(program).arg("-version")).output();
    match probe {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Video::Missing(command)
        }
        Err(error) => return Video::Failed(command, error.to_string()),
        Ok(out) if !out.status.success() => {
            return Video::Failed(command, "ffmpeg -version failed".to_owned())
        }
        Ok(_) => {}
    }
    let run = quiet(
        std::process::Command::new(program)
            .args(&args)
            .current_dir(folder),
    )
    .output();
    match run {
        Ok(out) if out.status.success() => Video::Saved(folder.join(format!("{name}.mp4"))),
        Ok(out) => {
            let text = String::from_utf8_lossy(&out.stderr);
            let last = text.lines().rev().find(|l| !l.trim().is_empty());
            Video::Failed(command, last.unwrap_or("ffmpeg failed").trim().to_owned())
        }
        Err(error) => Video::Failed(command, error.to_string()),
    }
}

pub(crate) fn path_report(
    frames: u32,
    total: Duration,
    reports: &[JobReport],
    video: &Video,
) -> String {
    let mut line = format!("Rendered {frames} frames in {:.1} s", total.as_secs_f64());
    let limited = reports.iter().filter(|r| r.budget_limited).count();
    let timed_out = reports.iter().filter(|r| r.timed_out).count();
    if limited > 0 {
        line.push_str(&format!(", {limited} detail limited by GPU memory"));
    }
    if timed_out > 0 {
        line.push_str(&format!(", {timed_out} timed out waiting for detail"));
    }
    line.push_str(". ");
    match video {
        Video::Saved(path) => line.push_str(&format!("Video saved as {}", path.display())),
        Video::Missing(command) => {
            line.push_str(&format!("ffmpeg not found; make the video with: {command}"))
        }
        Video::Failed(command, why) => line.push_str(&format!(
            "ffmpeg failed ({why}); make the video with: {command}"
        )),
    }
    line
}

impl PathRun {
    pub(super) fn status(&self) -> String {
        if self.video.is_some() {
            return "Making video…".to_owned();
        }
        let frame = format!("Frame {} of {}", self.next + 1, self.pending.len());
        match self.job.as_ref().map_or(0, StillJob::samples) {
            0 => format!("{frame} — loading detail…"),
            done => format!("{frame} — sample {done} of {}", self.settings.samples),
        }
    }

    pub(super) fn fraction(&self) -> f32 {
        let done = self.job.as_ref().map_or(0, StillJob::samples) as f32
            / self.settings.samples.max(1) as f32;
        (self.next as f32 + done) / self.pending.len().max(1) as f32
    }

    /// Sets up the jobs of frame `pending[next]`.
    fn begin(
        &mut self,
        scene: &crate::scene::Scene,
        engine: &mut ViewerEngine,
    ) -> Result<(), String> {
        let frame = self.pending[self.next];
        let state = self
            .frames
            .state(f64::from(frame) / f64::from(self.fps), scene);
        engine.set_class_styles(&state.classes);
        let camera = super::preview::frame_camera(&state.camera, self.viewport, self.settings.size);
        let make = |look| {
            StillJob::new(
                camera.clone(),
                state.clouds.clone(),
                look,
                self.settings.clone(),
                self.max_dimension,
            )
        };
        self.job = Some(make(state.look.clone())?);
        self.queued = match state.cross {
            Some((look, weight)) => Some((make(look)?, weight)),
            None => None,
        };
        self.frame_report = JobReport::default();
        Ok(())
    }

    fn finish_frame(&mut self, rgba: &[u8]) -> Result<(), String> {
        let frame = self.pending[self.next];
        let [w, h] = self.settings.size;
        let path = frame_path(&self.folder, &self.name, frame);
        image::save_buffer(&path, rgba, w, h, image::ExtendedColorType::Rgba8)
            .map_err(|error| format!("Saving {} failed: {error}", path.display()))?;
        let r = &self.frame_report;
        let line = format!(
            "{} {:.2} {} {}\n",
            frame + 1,
            r.load_wait.as_secs_f64(),
            r.timed_out,
            r.budget_limited
        );
        // ponytail: a failed report write is ignored; the frames are what matter.
        if let Ok(mut file) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(self.folder.join(format!("{}_report.txt", self.name)))
        {
            let _ = file.write_all(line.as_bytes());
        }
        self.reports.push(self.frame_report.clone());
        Ok(())
    }
}

fn merge(into: &mut JobReport, from: &JobReport) {
    into.load_wait += from.load_wait;
    into.timed_out |= from.timed_out;
    into.budget_limited |= from.budget_limited;
}

impl NebulaApp {
    pub(super) fn start_path_render(&mut self, folder: PathBuf, name: String, resume: bool) {
        if self.ortho_run.is_some() {
            self.transient_error = Some("An orthophoto export is running".to_owned());
            return;
        }
        let Some(state) = &self.render_state else {
            self.transient_error = Some("No GPU renderer".to_owned());
            return;
        };
        let max_dimension = state.device.limits().max_texture_dimension_2d;
        let views = self.scene.views.views.clone();
        if views.is_empty() || self.engine.is_none() {
            self.transient_error = Some("Add a view before rendering a path".to_owned());
            return;
        }
        let frames = PathFrames::new(&views, |camera| self.auto_inputs_for(camera));
        let fps = self.scene.views.path.fps;
        let count = frames.timeline.frames(fps);
        let budget = self.performance.tier().max_budget(self.performance.memory);
        let mut settings = self
            .render_path
            .still(budget, self.performance.tier().shadow_map());
        settings.size = even_size(settings.size);
        settings.transparent = false;
        let mut run = PathRun {
            frames,
            pending: pending_frames(&folder, &name, count, resume),
            folder,
            name,
            fps,
            settings,
            max_dimension,
            viewport: self.viewport,
            next: 0,
            job: None,
            queued: None,
            first: None,
            frame_report: JobReport::default(),
            reports: Vec::new(),
            started: Instant::now(),
            video: None,
        };
        if let Err(error) = std::fs::create_dir_all(&run.folder) {
            self.transient_error = Some(format!("{}: {error}", run.folder.display()));
            return;
        }
        if run.pending.is_empty() {
            run.video = Some(spawn_video(&run));
        } else if let Some(engine) = self.engine.as_mut() {
            if let Err(error) = run.begin(&self.scene, engine) {
                self.transient_error = Some(error);
                return;
            }
        }
        self.render_message = None;
        self.path_run = Some(run);
    }

    pub(super) fn poll_path(&mut self, ctx: &egui::Context) {
        let Some(mut run) = self.path_run.take() else {
            return;
        };
        ctx.request_repaint();
        if let Some(handle) = run.video.take() {
            if handle.is_finished() {
                let video = handle.join().unwrap_or_else(|_| {
                    Video::Failed(String::new(), "the video thread panicked".to_owned())
                });
                let total = run.started.elapsed();
                self.render_message = Some(path_report(
                    run.reports.len() as u32,
                    total,
                    &run.reports,
                    &video,
                ));
                return;
            }
            run.video = Some(handle);
            self.path_run = Some(run);
            return;
        }
        let (Some(engine), Some(state)) = (self.engine.as_mut(), self.render_state.as_ref()) else {
            return;
        };
        let step = run.job.as_mut().expect("a running path has a job").step(
            engine,
            &state.device,
            &state.queue,
            Instant::now(),
        );
        let result = match step {
            Ok(JobStep::Done(image)) => {
                let done = run.job.take().expect("job is running");
                merge(&mut run.frame_report, done.report());
                Self::path_frame_done(&mut run, image, &self.scene, engine)
            }
            Ok(_) => Ok(()),
            Err(error) => Err(error),
        };
        match result {
            Ok(()) => {
                if run.next >= run.pending.len() {
                    engine.set_point_budget(self.scene.limits.point_budget);
                    run.video = Some(spawn_video(&run));
                }
                self.path_run = Some(run);
            }
            Err(error) => {
                engine.set_point_budget(self.scene.limits.point_budget);
                self.transient_error = Some(error);
            }
        }
    }

    /// One render of the frame finished: start the cross-fade's second one,
    /// or save the frame and begin the next.
    fn path_frame_done(
        run: &mut PathRun,
        image: RenderedImage,
        scene: &crate::scene::Scene,
        engine: &mut ViewerEngine,
    ) -> Result<(), String> {
        let rgba = if let Some((first, weight)) = run.first.take() {
            mix_images(&first.rgba, &image.rgba, weight)
        } else if let Some((job, weight)) = run.queued.take() {
            run.first = Some((image, weight));
            run.job = Some(job);
            return Ok(());
        } else {
            image.rgba
        };
        run.finish_frame(&rgba)?;
        run.next += 1;
        if run.next < run.pending.len() {
            run.begin(scene, engine)?;
        }
        Ok(())
    }

    pub(super) fn cancel_path(&mut self) {
        if let (Some(run), Some(engine)) = (self.path_run.take(), self.engine.as_mut()) {
            if let Some(job) = run.job {
                job.cancel(engine);
            }
            engine.set_point_budget(self.scene.limits.point_budget);
            self.render_message = Some(format!(
                "Path render cancelled after {} frames",
                run.reports.len()
            ));
        }
    }
}

fn spawn_video(run: &PathRun) -> JoinHandle<Video> {
    let (folder, name, fps) = (run.folder.clone(), run.name.clone(), run.fps);
    std::thread::spawn(move || make_video("ffmpeg", &folder, fps, &name))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn png(path: &Path) {
        image::save_buffer(path, &[0; 16], 2, 2, image::ExtendedColorType::Rgba8).unwrap();
    }

    #[test]
    fn frame_paths_are_one_based_and_padded() {
        assert_eq!(
            frame_path(Path::new("out"), "walk", 0),
            Path::new("out").join("walk_00001.png")
        );
    }

    #[test]
    fn resume_skips_written_frames_and_redoes_unreadable_ones() {
        let dir = tempfile::tempdir().unwrap();
        png(&frame_path(dir.path(), "p", 0));
        png(&frame_path(dir.path(), "p", 1));
        std::fs::write(frame_path(dir.path(), "p", 2), [0u8; 10]).unwrap();
        assert_eq!(pending_frames(dir.path(), "p", 5, true), [2, 3, 4]);
        assert_eq!(pending_frames(dir.path(), "p", 5, false), [0, 1, 2, 3, 4]);
    }

    #[test]
    fn even_size_rounds_down() {
        assert_eq!(even_size([1921, 1081]), [1920, 1080]);
        assert_eq!(even_size([1, 1]), [2, 2]);
    }

    #[test]
    fn mix_images_blends_in_linear() {
        let black = [0, 0, 0, 255];
        let white = [255, 255, 255, 255];
        let mid = mix_images(&black, &white, 0.5);
        assert!(
            mid[..3].iter().all(|&c| (187..=189).contains(&c)),
            "{mid:?}"
        );
        assert_eq!(mid[3], 255);
        assert_eq!(mix_images(&black, &white, 0.0), black);
        assert_eq!(mix_images(&black, &white, 1.0), white);
    }

    #[test]
    fn ffmpeg_args_match_the_spec() {
        assert_eq!(
            ffmpeg_args(30, "walk").join(" "),
            "-y -framerate 30 -i walk_%05d.png -c:v libx264 -pix_fmt yuv420p -crf 18 walk.mp4"
        );
    }

    #[test]
    fn missing_ffmpeg_reports_the_command() {
        let dir = tempfile::tempdir().unwrap();
        let video = make_video("nebula-no-such-ffmpeg", dir.path(), 30, "walk");
        let Video::Missing(command) = &video else {
            panic!("expected Missing");
        };
        assert!(command.starts_with("ffmpeg -y -framerate 30 "));
        let report = path_report(2, Duration::from_secs(1), &[], &video);
        assert!(report.ends_with(&format!("ffmpeg not found; make the video with: {command}")));
    }

    #[test]
    fn path_report_names_limits() {
        let reports = [
            JobReport::default(),
            JobReport {
                budget_limited: true,
                ..JobReport::default()
            },
            JobReport {
                timed_out: true,
                ..JobReport::default()
            },
        ];
        let video = Video::Saved(PathBuf::from("walk.mp4"));
        assert!(path_report(3, Duration::from_secs(4), &reports, &video).starts_with(
            "Rendered 3 frames in 4.0 s, 1 detail limited by GPU memory, 1 timed out waiting for detail. "
        ));
    }

    #[test]
    #[ignore = "needs a GPU adapter"]
    fn real_adapter_path_renders_frames() {
        let mut harness = crate::app::tests::app_harness();
        let state =
            egui_kittest::wgpu::create_render_state(egui_kittest::wgpu::default_wgpu_setup());
        let app = harness.state_mut();
        app.startup_error = None;
        app.engine = Some(nebula_render::ViewerEngine::new(
            &state.device,
            &state.queue,
            state.target_format,
            Default::default(),
        ));
        app.render_state = Some(state);
        let look = crate::looks::LookDto::default();
        let mut second = crate::views::capture_view(&app.scene, &look, "b");
        second.step_s = 0.1;
        app.scene.views.views = vec![crate::views::capture_view(&app.scene, &look, "a"), second];
        app.render_path.size = [64, 64];
        app.render_path.samples = 2;
        let dir = tempfile::tempdir().unwrap();
        app.start_path_render(dir.path().to_path_buf(), "p".to_owned(), false);
        let start = Instant::now();
        while harness.state().path_run.is_some() && start.elapsed() < Duration::from_secs(300) {
            harness.step();
        }
        assert!(harness.state().path_run.is_none());
        assert_eq!(pending_frames(dir.path(), "p", 4, true), Vec::<u32>::new());
        harness
            .state_mut()
            .start_path_render(dir.path().to_path_buf(), "p".to_owned(), true);
        assert!(harness
            .state()
            .path_run
            .as_ref()
            .unwrap()
            .pending
            .is_empty());
    }
}
