//! The still render job: wait for detail, then average jittered samples.

use std::time::{Duration, Instant};

use crate::quality::{Look, RenderedImage};
use crate::{Camera, CloudView, SelectionStatus, ViewerEngine};

#[derive(Clone, Debug, PartialEq)]
pub struct StillSettings {
    pub size: [u32; 2],
    pub samples: u32,
    pub detail: u32,
    pub point_budget: u64,
    pub load_timeout: Duration,
    pub transparent: bool,
    /// Shadow map edge in texels.
    pub shadow_map: u32,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct JobReport {
    pub load_wait: Duration,
    pub timed_out: bool,
    pub budget_limited: bool,
    pub samples: u32,
    pub total: Duration,
}

#[derive(Debug)]
pub enum JobStep {
    Loading,
    Sampled(u32),
    Done(RenderedImage),
}

enum Phase {
    Start,
    Loading(Instant),
    Sampling(u32),
}

pub struct StillJob {
    camera: Camera,
    clouds: Vec<CloudView>,
    look: Look,
    settings: StillSettings,
    phase: Phase,
    report: JobReport,
    started: Option<Instant>,
}

/// Refuses an empty side or one above the GPU's texture limit.
pub fn check_output_size(size: [u32; 2], max_dimension: u32) -> Result<(), String> {
    if size.contains(&0) {
        return Err("Size must be at least 1 × 1".to_owned());
    }
    if size.iter().any(|side| *side > max_dimension) {
        return Err(format!(
            "Largest size on this GPU is {max_dimension} × {max_dimension}"
        ));
    }
    Ok(())
}

impl StillJob {
    pub fn new(
        camera: Camera,
        clouds: Vec<CloudView>,
        look: Look,
        settings: StillSettings,
        max_dimension: u32,
    ) -> Result<Self, String> {
        look.validate()?;
        if !(1..=1024).contains(&settings.samples) {
            return Err(format!("Samples {} is outside 1 to 1024", settings.samples));
        }
        if !(1..=4).contains(&settings.detail) {
            return Err(format!("Detail {} is outside 1 to 4", settings.detail));
        }
        check_output_size(settings.size, max_dimension)?;
        Ok(Self {
            camera,
            clouds,
            look,
            settings,
            phase: Phase::Start,
            report: JobReport::default(),
            started: None,
        })
    }

    pub fn step(
        &mut self,
        engine: &mut ViewerEngine,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        now: Instant,
    ) -> Result<JobStep, String> {
        let result = self.advance(engine, device, queue, now);
        if !matches!(result, Ok(JobStep::Loading | JobStep::Sampled(_))) {
            engine.release_quality();
            engine.set_detail(1);
        }
        result
    }

    fn advance(
        &mut self,
        engine: &mut ViewerEngine,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        now: Instant,
    ) -> Result<JobStep, String> {
        let started = *self.started.get_or_insert(now);
        match self.phase {
            Phase::Start => {
                engine.set_detail(self.settings.detail);
                engine.set_point_budget(self.settings.point_budget);
                engine.set_draw_cap(u64::MAX);
                engine.set_adaptive_points(false);
                engine.set_view(self.camera.clone(), self.settings.size, self.clouds.clone());
                self.phase = Phase::Loading(now);
                Ok(JobStep::Loading)
            }
            Phase::Loading(since) => {
                let mut encoder =
                    device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: None });
                engine.prepare_frame(device, queue, &mut encoder);
                queue.submit([encoder.finish()]);
                engine.after_submit(queue);
                let status = engine.selection_status();
                let timed_out =
                    status == SelectionStatus::Loading && now - since >= self.settings.load_timeout;
                if status == SelectionStatus::Loading && !timed_out {
                    return Ok(JobStep::Loading);
                }
                self.report.load_wait = now - since;
                self.report.timed_out = timed_out;
                self.report.budget_limited = status == SelectionStatus::BudgetLimited;
                self.phase = Phase::Sampling(0);
                Ok(JobStep::Loading)
            }
            Phase::Sampling(index) => {
                let mut encoder =
                    device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: None });
                engine.render_sample(
                    device,
                    queue,
                    &mut encoder,
                    &self.look,
                    self.settings.shadow_map,
                    index,
                    index,
                )?;
                queue.submit([encoder.finish()]);
                let done = index + 1;
                self.report.samples = done;
                self.phase = Phase::Sampling(done);
                if done < self.settings.samples {
                    return Ok(JobStep::Sampled(done));
                }
                let image = engine.finish_image(device, queue, self.settings.transparent)?;
                self.report.total = now - started;
                Ok(JobStep::Done(image))
            }
        }
    }

    /// Drops the quality targets and restores detail 1. The caller restores
    /// the draw cap, adaptive size and budget.
    pub fn cancel(self, engine: &mut ViewerEngine) {
        engine.release_quality();
        engine.set_detail(1);
    }

    pub fn report(&self) -> &JobReport {
        &self.report
    }

    pub fn samples(&self) -> u32 {
        self.report.samples
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn camera() -> Camera {
        Camera::fit(nebula_core::Aabb::new([-1.0; 3], [1.0; 3]), 1.0)
    }

    fn settings() -> StillSettings {
        StillSettings {
            size: [64, 64],
            samples: 4,
            detail: 2,
            point_budget: 1000,
            load_timeout: Duration::from_secs(1),
            transparent: false,
            shadow_map: 2048,
        }
    }

    fn make(look: Look, settings: StillSettings) -> Result<StillJob, String> {
        StillJob::new(camera(), vec![], look, settings, 8192)
    }

    #[test]
    fn check_output_size_names_the_limit() {
        assert_eq!(
            check_output_size([8193, 100], 8192),
            Err("Largest size on this GPU is 8192 × 8192".to_owned())
        );
        assert_eq!(check_output_size([8192, 8192], 8192), Ok(()));
        assert!(check_output_size([0, 10], 8192).is_err());
    }

    #[test]
    fn still_job_rejects_bad_settings() {
        assert!(make(Look::default(), settings()).is_ok());
        for samples in [0, 1025] {
            let bad = StillSettings {
                samples,
                ..settings()
            };
            assert!(make(Look::default(), bad).is_err());
        }
        let bad = StillSettings {
            detail: 5,
            ..settings()
        };
        assert!(make(Look::default(), bad).is_err());
        let look = Look {
            opacity: 0.0,
            ..Look::default()
        };
        assert!(make(look, settings()).is_err());
    }
}
