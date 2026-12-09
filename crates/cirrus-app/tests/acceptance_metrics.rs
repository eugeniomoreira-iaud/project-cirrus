use std::f64::consts::TAU;
use std::time::{Duration, Instant};

use cirrus_app::diagnostics::{
    orbit_camera, p95_nearest_rank, AcceptanceReport, FrameRecorder, FrameSample,
};
use cirrus_core::Aabb;
use cirrus_render::{Camera, RenderStats};

#[test]
fn p95_rejects_missing_and_invalid_evidence() {
    assert_eq!(p95_nearest_rank(&[]), None);
    assert_eq!(p95_nearest_rank(&[f64::NAN]), None);
    assert_eq!(p95_nearest_rank(&[-1.0]), None);
    assert_eq!(p95_nearest_rank(&[1.0, 5.0, 3.0, 2.0, 4.0]), Some(5.0));
    let series: Vec<f64> = (1..=100).map(f64::from).collect();
    assert_eq!(p95_nearest_rank(&series), Some(95.0));
}

#[test]
fn orbit_turns_once_per_minute_and_keeps_the_rest_of_the_camera() {
    let start = Camera::fit(Aabb::new([-1.0; 3], [1.0; 3]), 16.0 / 9.0);
    let quarter = orbit_camera(&start, 15.0);
    assert!((quarter.yaw - start.yaw - TAU / 4.0).abs() < 1e-12);
    assert!((orbit_camera(&start, 60.0).yaw - start.yaw - TAU).abs() < 1e-12);
    assert_eq!(quarter.target, start.target);
    assert_eq!(
        (quarter.pitch, quarter.distance),
        (start.pitch, start.distance)
    );
}

#[test]
fn recorder_separates_frame_interval_from_cpu_work() {
    let t0 = Instant::now();
    let ms = |value| t0 + Duration::from_millis(value);
    let stats = RenderStats {
        visible_points: 7,
        cpu_bytes: 1,
        gpu_bytes: 2,
        retired_gpu_bytes: 3,
        ..Default::default()
    };
    let mut recorder = FrameRecorder::new();
    recorder.begin_frame(ms(0));
    recorder.end_frame(ms(5), stats);
    recorder.begin_frame(ms(16));
    recorder.end_frame(ms(20), stats);

    let samples = recorder.into_samples();
    assert_eq!(samples.len(), 1, "the first frame has no interval yet");
    let sample = &samples[0];
    assert!((sample.frame_interval_ms - 16.0).abs() < 1e-9);
    assert!((sample.cpu_work_ms - 4.0).abs() < 1e-9);
    assert_eq!(sample.gpu_ms, None);
    assert_eq!(
        (
            sample.visible_points,
            sample.cpu_cache_bytes,
            sample.gpu_cache_bytes,
            sample.retired_gpu_bytes
        ),
        (7, 1, 2, 3)
    );
}

fn passing_report() -> AcceptanceReport {
    AcceptanceReport {
        hardware_adapter: true,
        viewport: [1920, 1080],
        viewport_constant: true,
        point_budget: 2_000_000,
        cpu_cache_limit_bytes: 512 << 20,
        gpu_cache_limit_bytes: 512 << 20,
        first_coarse_ms: Some(900.0),
        orbit_seconds: 60,
        recorded_secs: 60.01,
        samples: (0..3600)
            .map(|_| FrameSample {
                frame_interval_ms: 16.7,
                cpu_work_ms: 4.0,
                gpu_ms: None,
                visible_points: 2_000_000,
                cpu_cache_bytes: 400 << 20,
                gpu_cache_bytes: 400 << 20,
                retired_gpu_bytes: 0,
            })
            .collect(),
        ..Default::default()
    }
}

fn fails(edit: impl FnOnce(&mut AcceptanceReport)) -> bool {
    let mut report = passing_report();
    edit(&mut report);
    report.finalize();
    !report.passed && !report.failures.is_empty()
}

#[test]
fn complete_evidence_within_budget_passes() {
    let mut report = passing_report();
    report.finalize();
    assert_eq!(report.failures, Vec::<String>::new());
    assert!(report.passed);
    assert_eq!(report.p95_frame_interval_ms, Some(16.7));
}

#[test]
fn missing_short_or_out_of_budget_evidence_never_passes() {
    assert!(fails(|r| r.samples.clear()), "empty sample set");
    assert!(
        fails(|r| {
            r.orbit_seconds = 30;
            r.recorded_secs = 30.0;
        }),
        "shortened orbit option"
    );
    assert!(fails(|r| r.recorded_secs = 59.9), "recording cut short");
    assert!(fails(|r| r.hardware_adapter = false), "software adapter");
    assert!(fails(|r| r.viewport = [1280, 720]), "small viewport");
    assert!(fails(|r| r.viewport_constant = false), "viewport resized");
    assert!(fails(|r| r.first_coarse_ms = None), "no first draw");
    assert!(
        fails(|r| r.first_coarse_ms = Some(2500.0)),
        "slow first draw"
    );
    assert!(
        fails(|r| r.samples[0].frame_interval_ms = f64::NAN),
        "invalid sample"
    );
    assert!(
        fails(|r| r
            .samples
            .iter_mut()
            .for_each(|s| s.frame_interval_ms = 40.0)),
        "slow frames"
    );
    assert!(
        fails(|r| r.samples[0].gpu_cache_bytes = (512 << 20) + 1),
        "GPU budget"
    );
    assert!(
        fails(|r| r.samples[0].cpu_cache_bytes = (512 << 20) + 1),
        "CPU budget"
    );
    assert!(
        fails(|r| r.samples[0].visible_points = 2_000_001),
        "point budget"
    );
}
