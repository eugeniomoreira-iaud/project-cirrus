//! Filters → Vegetation: the report job, which reruns the last vegetation
//! run's filter over its eligible points for its statistics.

use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;

use eframe::egui;
use nebula_core::edits::FilterSpec;
use nebula_core::CancelToken;

use super::{format_count, JobStatus, NebulaApp, VEGETATION_JOB};
use crate::ground::{run_vegetation, vegetation_report, JobInput};
use crate::open_jobs::FileJob;

const CANCELLED: &str = "Report cancelled.";

pub(super) struct VegetationRun {
    job: FileJob<Result<(), String>>,
    pub cancel: CancelToken,
    progress: Arc<(AtomicU64, AtomicU64)>,
}

impl NebulaApp {
    /// Keeps the spec and eligibility of a vegetation run for its report;
    /// call right after the selection layer is made.
    pub(super) fn remember_vegetation(&mut self, spec: &FilterSpec) {
        let Some(cloud) = self.scene.selected() else {
            return;
        };
        let Some(octree) = self.octrees.get(&cloud.key).cloned() else {
            return;
        };
        let until = self.scene.selection;
        let scene_clip = until
            .and_then(|id| self.scene.edits.spec(id))
            .and_then(|(_, spec)| spec.scene_clip);
        let input = JobInput {
            octree,
            stack: self.scene.edits.clone(),
            cloud: cloud.persistent_cloud_id,
            visible: self.scene.visible_classes().into_iter().collect(),
            clip: cloud
                .view
                .clip
                .filter(|clip| clip.active)
                .map(|clip| clip.cloud_clip()),
            scene_clip,
            until,
            spec: spec.clone(),
            path: Default::default(),
        };
        self.vegetation_last = Some((input, cloud.name.clone()));
    }

    /// Reruns the last vegetation run in the background and writes its
    /// report into `folder`.
    pub(super) fn start_vegetation_report(&mut self, ctx: &egui::Context, folder: &Path) {
        let Some((input, cloud_name)) = self.vegetation_last.clone() else {
            self.transient_error =
                Some("Report not saved: no vegetation run to report.".to_owned());
            return;
        };
        if self.vegetation_run.is_some() {
            self.edit_tool.message = Some("A vegetation report is already running.".to_owned());
            return;
        }
        let crs = crate::report::crs_row(self.scene.crs);
        let folder = folder.to_owned();
        let name = cloud_name.clone();
        let cancel: CancelToken = Arc::new(AtomicBool::new(false));
        let progress = Arc::new((AtomicU64::new(0), AtomicU64::new(0)));
        let (token, counter, repaint) = (cancel.clone(), progress.clone(), ctx.clone());
        match FileJob::spawn(
            move || repaint.request_repaint(),
            move || {
                let stats = run_vegetation(&input, &token, &|done, total| {
                    counter.0.store(done, Ordering::Relaxed);
                    counter.1.store(total, Ordering::Relaxed);
                });
                Ok(match stats {
                    Ok(stats) => {
                        let mut report = vegetation_report(&stats, &input.spec, &name);
                        report.metadata.extend(crs);
                        report.write(&folder)
                    }
                    Err(nebula_core::Error::Cancelled) => Err(CANCELLED.to_owned()),
                    Err(error) => Err(error.to_string()),
                })
            },
        ) {
            Ok(job) => {
                self.jobs.insert(
                    VEGETATION_JOB,
                    JobStatus {
                        name: format!("Vegetation report · {cloud_name}"),
                        fraction: Some(0.0),
                        message: "Measuring vegetation".to_owned(),
                    },
                );
                self.vegetation_run = Some(VegetationRun {
                    job,
                    cancel,
                    progress,
                });
            }
            Err(error) => self.transient_error = Some(format!("Report not saved: {error}")),
        }
    }

    /// Each frame: progress while running; the error of a failed report.
    pub(super) fn poll_vegetation_report(&mut self) {
        let Some(run) = self.vegetation_run.as_mut() else {
            return;
        };
        let Some(result) = run.job.poll() else {
            let (done, total) = (
                run.progress.0.load(Ordering::Relaxed),
                run.progress.1.load(Ordering::Relaxed),
            );
            if let Some(status) = self.jobs.get_mut(&VEGETATION_JOB) {
                status.fraction = Some(done as f32 / total.max(1) as f32);
                if total > 0 && !run.cancel.load(Ordering::Relaxed) {
                    status.message =
                        format!("{} of {} points", format_count(done), format_count(total));
                }
            }
            return;
        };
        self.vegetation_run = None;
        self.jobs.remove(&VEGETATION_JOB);
        if let Err(error) | Ok(Err(error)) = result {
            self.transient_error = Some(if error == CANCELLED {
                error
            } else {
                format!("Report not saved: {error}")
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use super::super::tests::app_harness;
    use crate::ground::tests::model;

    #[test]
    fn report_job_writes_the_report() {
        let mut harness = app_harness();
        let dir = super::super::ground_job::tests::app_with_cloud(&mut harness);
        let app = harness.state_mut();
        // The flat plane at z = 0 stands in for the ground model.
        let terrain = nebula_core::ground::Terrain {
            origin: [-1.0, -1.0],
            cell: 1.0,
            cols: 40,
            rows: 40,
            z: vec![0.0; 1600],
        };
        let mut ground = model();
        ground.created = 1_900_000_201;
        nebula_core::ground::set_terrain(ground.created, Some(std::sync::Arc::new(terrain)));
        let spec = nebula_core::edits::FilterSpec::Vegetation {
            model: ground.created,
            low: 0.2,
            high: 1000.0,
            scatter_over: 0.05,
            planarity_under: 0.5,
            to_ground: None,
        };
        app.scene.ground = Some(ground);
        app.remember_vegetation(&spec);
        let out = dir.path().join("report");
        let ctx = harness.ctx.clone();
        harness.state_mut().start_vegetation_report(&ctx, &out);
        let deadline = Instant::now() + Duration::from_secs(300);
        while harness.state().vegetation_run.is_some() {
            assert!(Instant::now() < deadline, "report job did not finish");
            harness.state_mut().poll_vegetation_report();
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(harness.state().transient_error, None);
        assert!(out.join("bands.csv").exists());
    }
}
