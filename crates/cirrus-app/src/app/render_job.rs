//! Drives a still render (`--render`): one `StillJob` step per frame.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use cirrus_render::quality::{JobReport, JobStep, Look, StillJob, StillSettings};
use cirrus_render::Camera;
use eframe::egui;

use super::CirrusApp;

/// How long the launch hook waits for the scene before giving up.
const HOOK_WAIT: Duration = Duration::from_secs(120);

pub(super) struct RenderRun {
    job: StillJob,
    path: PathBuf,
    exit: bool,
    total: u32,
}

pub(super) fn report_line(path: &Path, report: &JobReport) -> String {
    let name = path.file_name().map_or_else(
        || path.display().to_string(),
        |name| name.to_string_lossy().into_owned(),
    );
    let mut line = format!("Saved {name} in {:.1} s", report.total.as_secs_f64());
    if report.budget_limited {
        line.push_str(", detail limited by GPU memory");
    }
    if report.timed_out {
        line.push_str(", timed out waiting for detail");
    }
    line
}

impl RenderRun {
    /// Progress line: loading until the first sample.
    pub(super) fn status(&self) -> String {
        match self.job.samples() {
            0 => "Loading detail…".to_owned(),
            done => format!("Sample {done} of {}", self.total),
        }
    }

    pub(super) fn fraction(&self) -> f32 {
        self.job.samples() as f32 / self.total.max(1) as f32
    }
}

impl CirrusApp {
    pub(super) fn start_render(
        &mut self,
        path: PathBuf,
        camera: Camera,
        look: Look,
        settings: StillSettings,
        exit: bool,
    ) {
        let (Some(state), Some(_)) = (&self.render_state, &self.engine) else {
            return self.render_failed("No GPU renderer".to_owned(), exit);
        };
        let max = state.device.limits().max_texture_dimension_2d;
        let samples = settings.samples;
        let job = StillJob::new(camera, self.scene.cloud_views(), look, settings, max);
        match job {
            Ok(job) => {
                self.render_job = Some(RenderRun {
                    job,
                    path,
                    exit,
                    total: samples,
                })
            }
            Err(error) => self.render_failed(error, exit),
        }
    }

    pub(super) fn poll_render(&mut self, ctx: &egui::Context) {
        if let Some((path, launched)) = &self.render_hook {
            if self.render_job.is_none() {
                if self.hook_ready() {
                    let path = path.clone();
                    if let Some(name) = self.render_view.take() {
                        let Some(view) = self.scene.views.views.iter().find(|v| v.name == name)
                        else {
                            eprintln!("No view named {name}");
                            std::process::exit(1);
                        };
                        let view = view.clone();
                        self.look = crate::views::apply_view(&mut self.scene, &view);
                        self.look_from_file = true;
                    }
                    let budget = self.performance.tier().max_budget(self.performance.memory);
                    let mut settings = self.render_still.clone();
                    if !self.render_still_from_file {
                        settings.samples = 16;
                        settings.detail = 1;
                    }
                    let mut settings = settings.still(budget, self.performance.tier().shadow_map());
                    if !self.render_still_from_file {
                        settings.load_timeout = HOOK_WAIT;
                    }
                    let look = if self.look_from_file {
                        self.look.clone()
                    } else {
                        super::look_panel::built_in_look("Draft").unwrap_or_default()
                    };
                    let look = look.resolve(&self.auto_inputs());
                    self.render_hook = None;
                    let camera = self.scene.camera.clone();
                    self.start_render(path, camera, look, settings, true);
                } else if launched.elapsed() > HOOK_WAIT {
                    eprintln!("Render not started: the scene was not ready within 120 s.");
                    std::process::exit(2);
                } else {
                    // Keep frames coming so the 120 s limit is checked.
                    ctx.request_repaint_after(std::time::Duration::from_secs(1));
                }
            }
        }
        let (Some(run), Some(engine), Some(state)) = (
            self.render_job.as_mut(),
            self.engine.as_mut(),
            self.render_state.as_ref(),
        ) else {
            return;
        };
        ctx.request_repaint();
        match run
            .job
            .step(engine, &state.device, &state.queue, Instant::now())
        {
            Ok(JobStep::Done(image)) => {
                let run = self.render_job.take().expect("job is running");
                let [w, h] = image.size;
                // The live view's budget goes back; the per-frame sync
                // restores the rest.
                engine.set_point_budget(self.scene.limits.point_budget);
                match image::save_buffer(
                    &run.path,
                    &image.rgba,
                    w,
                    h,
                    image::ExtendedColorType::Rgba8,
                ) {
                    Ok(()) => {
                        self.render_message = Some(report_line(&run.path, run.job.report()));
                        if run.exit {
                            std::process::exit(0);
                        }
                    }
                    Err(error) => self.render_failed(
                        format!("Saving {} failed: {error}", run.path.display()),
                        run.exit,
                    ),
                }
            }
            Ok(_) => {}
            Err(error) => {
                let run = self.render_job.take().expect("job is running");
                engine.set_point_budget(self.scene.limits.point_budget);
                self.render_failed(error, run.exit);
            }
        }
    }

    pub(super) fn cancel_render(&mut self) {
        if let (Some(run), Some(engine)) = (self.render_job.take(), self.engine.as_mut()) {
            run.job.cancel(engine);
            engine.set_point_budget(self.scene.limits.point_budget);
        }
    }

    fn render_failed(&mut self, error: String, exit: bool) {
        if exit {
            eprintln!("Render failed: {error}");
            std::process::exit(1);
        }
        self.transient_error = Some(error);
    }

    /// Nothing is loading and every visible cloud has its octree attached.
    fn hook_ready(&self) -> bool {
        self.engine.is_some()
            && !self.scene_busy()
            && self.scene_queue.is_empty()
            && self.open_manager.is_idle()
            && self
                .scene
                .cloud_views()
                .iter()
                .all(|view| !view.visible || self.octrees.contains_key(&view.key))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn report_line_names_limits() {
        let mut report = JobReport {
            total: Duration::from_secs_f64(12.34),
            budget_limited: true,
            ..JobReport::default()
        };
        let path = Path::new("out/r.png");
        assert_eq!(
            report_line(path, &report),
            "Saved r.png in 12.3 s, detail limited by GPU memory"
        );
        report.timed_out = true;
        assert!(report_line(path, &report).ends_with(", timed out waiting for detail"));
        report.budget_limited = false;
        report.timed_out = false;
        assert_eq!(report_line(path, &report), "Saved r.png in 12.3 s");
    }
}
