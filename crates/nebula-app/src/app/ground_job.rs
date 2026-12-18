//! Filters → Ground: the cloth job that keeps the ground model.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use eframe::egui;
use nebula_core::edits::FilterSpec;
use nebula_core::CancelToken;

use super::{format_count, JobStatus, NebulaApp, GROUND_JOB};
use crate::ground::{run_job, GroundModel, JobInput};
use crate::open_jobs::FileJob;

pub(super) struct GroundRun {
    job: FileJob<nebula_core::Result<nebula_core::ground::ClothStats>>,
    pub cancel: CancelToken,
    /// Raster-pass points read and their total.
    progress: Arc<(AtomicU64, AtomicU64)>,
    /// The model once the job succeeds, its stats still default.
    model: GroundModel,
}

impl NebulaApp {
    /// Runs the cloth over the selected cloud in the background; on success
    /// the result replaces `scene.ground`.
    pub(super) fn start_ground_model(&mut self, ctx: &egui::Context, spec: FilterSpec) {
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
        let ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_millis());
        let path = std::env::temp_dir()
            .join("nebula-fields")
            .join(format!("ground-{ms}.raster"));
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
            path: path.clone(),
        };
        let model = GroundModel {
            created: (ms / 1000) as i64,
            cloud: input.cloud,
            cloud_name: cloud.name.clone(),
            file_to_world: crate::ground::file_to_world(cloud),
            spec,
            stats: Default::default(),
            path: path.to_string_lossy().into_owned(),
            contours: self
                .scene
                .ground
                .as_ref()
                .map(|old| old.contours.clone())
                .unwrap_or_default(),
        };
        let name = format!("Ground model · {}", model.cloud_name);
        let cancel: CancelToken = Arc::new(AtomicBool::new(false));
        let progress = Arc::new((AtomicU64::new(0), AtomicU64::new(0)));
        let (token, counter, repaint) = (cancel.clone(), progress.clone(), ctx.clone());
        match FileJob::spawn(
            move || repaint.request_repaint(),
            move || {
                Ok(run_job(&input, &token, &|done, total| {
                    counter.0.store(done, Ordering::Relaxed);
                    counter.1.store(total, Ordering::Relaxed);
                }))
            },
        ) {
            Ok(job) => {
                self.jobs.insert(
                    GROUND_JOB,
                    JobStatus {
                        name,
                        fraction: Some(0.0),
                        message: "Building the cloth".to_owned(),
                    },
                );
                self.ground_run = Some(GroundRun {
                    job,
                    cancel,
                    progress,
                    model,
                });
                self.transient_error = None;
            }
            Err(error) => self.transient_error = Some(format!("Ground job failed: {error}")),
        }
    }

    /// Keeps the core's terrain registry in step with `scene.ground`: the
    /// raster is read again when the model or its path changes; an unreadable
    /// raster registers nothing.
    pub(super) fn sync_terrain(&mut self) {
        let want = self.scene.ground.as_ref().map(|g| (g.created, &g.path));
        let same = match (&want, &self.terrain_key) {
            (Some((id, path)), Some((key, held))) => id == key && *path == held,
            (None, None) => true,
            _ => false,
        };
        if same {
            return;
        }
        let want = want.map(|(id, path)| (id, path.clone()));
        if let Some((id, _)) = self.terrain_key.take() {
            nebula_core::ground::set_terrain(id, None);
        }
        if let Some((id, path)) = &want {
            let terrain = nebula_core::ground::Terrain::read(std::path::Path::new(path)).ok();
            nebula_core::ground::set_terrain(*id, terrain.map(Arc::new));
        }
        self.terrain_key = want;
    }

    /// Each frame: progress while running; on success keep the model.
    pub(super) fn poll_ground_model(&mut self) {
        let Some(run) = self.ground_run.as_mut() else {
            return;
        };
        let Some(result) = run.job.poll() else {
            let (done, total) = (
                run.progress.0.load(Ordering::Relaxed),
                run.progress.1.load(Ordering::Relaxed),
            );
            if let Some(status) = self.jobs.get_mut(&GROUND_JOB) {
                status.fraction = Some(done as f32 / total.max(1) as f32);
                if total > 0 && !run.cancel.load(Ordering::Relaxed) {
                    status.message =
                        format!("{} of {} points", format_count(done), format_count(total));
                }
            }
            return;
        };
        let mut run = self.ground_run.take().expect("polled above");
        self.jobs.remove(&GROUND_JOB);
        match result {
            Ok(Ok(stats)) => {
                run.model.stats = stats;
                let s = &run.model.stats;
                self.edit_tool.message = Some(format!(
                    "Ground model kept: {:.0} % ground (coarse level).",
                    s.sample_ground as f64 / s.sample_points.max(1) as f64 * 100.0
                ));
                self.scene.ground = Some(run.model);
                self.scene.mark_dirty();
            }
            Ok(Err(nebula_core::Error::Cancelled)) => {
                self.edit_tool.message = Some("Ground job cancelled.".to_owned());
            }
            Ok(Err(error)) => self.edit_tool.message = Some(error.to_string()),
            Err(error) => self.transient_error = Some(format!("Ground job failed: {error}")),
        }
    }
}

#[cfg(test)]
pub(super) mod tests {
    use std::sync::atomic::AtomicBool;
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    use nebula_core::edits::FilterSpec;

    use super::super::tests::app_harness;
    use super::{run_job, FileJob, GroundRun, JobInput};
    use crate::test_support::lattice_cloud;

    fn plane_with_trees() -> Vec<[f64; 3]> {
        let mut points = Vec::new();
        for i in 0..100 {
            for j in 0..100 {
                points.push([i as f64 * 0.2, j as f64 * 0.2, 0.0]);
            }
        }
        for i in 0..20 {
            points.push([5.0 + i as f64 * 0.1, 8.0, 3.0]);
        }
        points
    }

    fn spec() -> FilterSpec {
        FilterSpec::Ground {
            rigidness: 2,
            cell: 0.5,
            max_distance: 0.2,
        }
    }

    /// An app with one selected cloud; the directory keeps the files alive.
    pub(in crate::app) fn app_with_cloud(
        harness: &mut egui_kittest::Harness<'static, super::NebulaApp>,
    ) -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        let (cloud, octree) = lattice_cloud(dir.path(), 1, &plane_with_trees());
        let app = harness.state_mut();
        app.octrees.insert(cloud.key, octree);
        app.scene.selected_clouds = vec![cloud.key];
        app.scene.clouds.push(cloud);
        dir
    }

    fn finish(harness: &mut egui_kittest::Harness<'static, super::NebulaApp>) {
        let deadline = Instant::now() + Duration::from_secs(300);
        while harness.state().ground_run.is_some() {
            assert!(Instant::now() < deadline, "ground job did not finish");
            harness.state_mut().poll_ground_model();
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn ground_job_sets_the_model() {
        let mut harness = app_harness();
        let _dir = app_with_cloud(&mut harness);
        let ctx = harness.ctx.clone();
        harness.state_mut().start_ground_model(&ctx, spec());
        finish(&mut harness);
        let app = harness.state();
        let model = app.scene.ground.as_ref().expect("model kept");
        assert!(std::path::Path::new(&model.path).exists());
        assert!(model.stats.sample_ground > 0);
        assert!(app
            .edit_tool
            .message
            .as_deref()
            .unwrap()
            .starts_with("Ground model kept: "));
    }

    fn input(dir: &std::path::Path, scene_clip: Option<nebula_core::edits::ClipFrame>) -> JobInput {
        std::fs::create_dir_all(dir).unwrap();
        let (cloud, octree) = lattice_cloud(dir, 1, &plane_with_trees());
        JobInput {
            octree,
            stack: Default::default(),
            cloud: cloud.persistent_cloud_id,
            visible: (0..32).collect(),
            clip: None,
            scene_clip,
            until: None,
            spec: spec(),
            path: dir.join("cancelled.raster"),
        }
    }

    #[test]
    fn cancelled_job_writes_nothing_and_keeps_the_model() {
        let dir = tempfile::tempdir().unwrap();
        let cancel: nebula_core::CancelToken = Arc::new(AtomicBool::new(true));
        let job = input(dir.path(), None);
        let result = run_job(&job, &cancel, &|_, _| {});
        assert!(matches!(result, Err(nebula_core::Error::Cancelled)));
        assert!(!job.path.exists());

        let mut harness = app_harness();
        let app = harness.state_mut();
        let kept = crate::ground::tests::model();
        app.scene.ground = Some(kept.clone());
        app.ground_run = Some(GroundRun {
            job: FileJob::spawn(|| {}, || Ok(Err(nebula_core::Error::Cancelled))).unwrap(),
            cancel,
            progress: Default::default(),
            model: kept.clone(),
        });
        finish(&mut harness);
        assert_eq!(harness.state().scene.ground, Some(kept));
    }

    #[test]
    fn scene_clip_keeps_excluded_points_out_of_the_cloth() {
        let dir = tempfile::tempdir().unwrap();
        let never = AtomicBool::new(false);
        let never: nebula_core::CancelToken = Arc::new(never);
        let all = run_job(&input(&dir.path().join("a"), None), &never, &|_, _| {}).unwrap();
        let half = nebula_core::edits::CloudClip {
            min: [-1.0, -1.0, -1.0],
            max: [10.0, 30.0, 10.0],
            keep_inside: true,
            yaw: 0.0,
        };
        let clipped = run_job(
            &input(&dir.path().join("b"), Some(half.frame())),
            &never,
            &|_, _| {},
        )
        .unwrap();
        assert!(clipped.sample_points < all.sample_points);
    }
}
