use std::f64::consts::TAU;
use std::time::{Duration, Instant};

use cirrus_app::diagnostics::{
    hardware_adapter, octree_file_bytes, orbit_camera, p95_nearest_rank, write_report, Acceptance,
    AcceptanceReport, FrameRecorder, FrameSample, LaunchOptions,
};
use cirrus_core::Aabb;
use cirrus_render::{Camera, RenderLimits, RenderStats};
use clap::Parser;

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
        octree_file_bytes_logical: 1,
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

/// The edited report fails, and one failure mentions `needle`.
fn fails_with(needle: &str, edit: impl FnOnce(&mut AcceptanceReport)) {
    let mut report = passing_report();
    edit(&mut report);
    report.finalize();
    assert!(!report.passed, "{needle}: passed");
    assert!(
        report
            .failures
            .iter()
            .any(|failure| failure.contains(needle)),
        "{needle}: {:?}",
        report.failures
    );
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
    fails_with("no valid frame samples", |r| r.samples.clear());
    fails_with("orbit recorded", |r| {
        r.orbit_seconds = 30;
        r.recorded_secs = 30.0;
    });
    fails_with("orbit recorded", |r| r.recorded_secs = 59.9);
    fails_with("hardware", |r| r.hardware_adapter = false);
    fails_with("viewport", |r| r.viewport = [1280, 720]);
    fails_with("viewport", |r| r.viewport_constant = false);
    fails_with("first coarse", |r| r.first_coarse_ms = None);
    fails_with("first coarse", |r| r.first_coarse_ms = Some(2500.0));
    fails_with("no valid frame samples", |r| {
        r.samples[0].frame_interval_ms = f64::NAN
    });
    fails_with("p95", |r| {
        r.samples
            .iter_mut()
            .for_each(|s| s.frame_interval_ms = 40.0)
    });
    fails_with("exceeded", |r| {
        r.samples[0].gpu_cache_bytes = (512 << 20) + 1
    });
    fails_with("exceeded", |r| {
        r.samples[0].cpu_cache_bytes = (512 << 20) + 1
    });
    fails_with("exceeded", |r| r.samples[0].visible_points = 2_000_001);
}

#[test]
fn configured_limits_must_match_the_spec() {
    fails_with("limits differ", |r| r.point_budget = 3_000_000);
    fails_with("limits differ", |r| r.cpu_cache_limit_bytes = 1 << 30);
    fails_with("limits differ", |r| r.gpu_cache_limit_bytes = 1 << 30);
    // A raised limit does not excuse a sample above the spec budget.
    fails_with("exceeded", |r| {
        r.cpu_cache_limit_bytes = 1 << 30;
        r.samples[0].cpu_cache_bytes = 600 << 20;
    });
}

#[test]
fn retired_gpu_bytes_are_charged() {
    fails_with("exceeded", |r| {
        r.samples[0].gpu_cache_bytes = 400 << 20;
        r.samples[0].retired_gpu_bytes = 200 << 20;
    });
}

#[test]
fn wait_timeout_fails() {
    fails_with("timed out", |r| r.wait_timed_out = true);
}

#[test]
fn every_sample_must_draw_points() {
    fails_with("no visible points", |r| r.samples[10].visible_points = 0);
}

#[test]
fn samples_must_cover_the_orbit_without_stalls() {
    fails_with("frame intervals cover", |r| r.samples.truncate(3000));
    fails_with("samples, at least", |r| {
        r.samples.truncate(590);
        r.samples
            .iter_mut()
            .for_each(|s| s.frame_interval_ms = 60_010.0 / 590.0);
    });
    fails_with("stall", |r| r.samples[0].frame_interval_ms = 300.0);
}

#[test]
fn unknown_octree_size_fails() {
    fails_with("octree size", |r| r.octree_file_bytes_logical = 0);
}

#[test]
fn only_discrete_or_integrated_gpus_count_as_hardware() {
    assert!(hardware_adapter(wgpu::DeviceType::DiscreteGpu));
    assert!(hardware_adapter(wgpu::DeviceType::IntegratedGpu));
    assert!(!hardware_adapter(wgpu::DeviceType::Cpu));
    assert!(!hardware_adapter(wgpu::DeviceType::VirtualGpu));
    assert!(!hardware_adapter(wgpu::DeviceType::Other));
}

#[test]
fn octree_size_counts_nested_files() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("octree.bin"), [0; 10]).unwrap();
    std::fs::create_dir(dir.path().join("nested")).unwrap();
    std::fs::write(dir.path().join("nested").join("part.bin"), [0; 5]).unwrap();
    assert_eq!(octree_file_bytes(dir.path()), 15);
    assert_eq!(octree_file_bytes(&dir.path().join("missing")), 0);
}

#[test]
fn acceptance_start_removes_a_stale_report_and_writes_atomically() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("report.json");
    std::fs::write(&path, "stale").unwrap();
    let _acceptance = Acceptance::new(
        path.clone(),
        60,
        None,
        Instant::now(),
        None,
        RenderLimits::default(),
        cirrus_app::performance::Tier::High,
    );
    assert!(!path.exists(), "stale report survives a new run");

    let mut report = passing_report();
    report.finalize();
    write_report(&path, &report).unwrap();
    let written: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(written["passed"], true);
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
}

#[test]
fn launch_options_need_their_parents_and_default_launch_is_plain() {
    let plain = LaunchOptions::try_parse_from(["cirrus-app"]).unwrap();
    assert!(plain.open.is_empty() && plain.acceptance_report.is_none());
    assert!(LaunchOptions::try_parse_from(["cirrus-app", "--orbit-seconds", "5"]).is_err());
    assert!(
        LaunchOptions::try_parse_from(["cirrus-app", "--acceptance-report", "r.json"]).is_err()
    );
    assert!(LaunchOptions::try_parse_from(["cirrus-app", "--bogus"]).is_err());
    let tool = LaunchOptions::try_parse_from(["cirrus-app", "--tool", "lasso"]).unwrap();
    assert_eq!(tool.tool, Some(cirrus_app::app::Tool::Lasso));
    assert!(LaunchOptions::try_parse_from(["cirrus-app", "--tool", "bogus"]).is_err());
    let full = LaunchOptions::try_parse_from([
        "cirrus-app",
        "--open",
        "a.octree",
        "--acceptance-report",
        "r.json",
        "--orbit-seconds",
        "90",
    ])
    .unwrap();
    assert_eq!(full.orbit_seconds, 90);
}
