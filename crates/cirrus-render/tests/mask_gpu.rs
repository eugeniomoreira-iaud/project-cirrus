//! A masked octree on the GPU path: overlays only see kept points and a
//! dropped position cannot be picked.

mod common;

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use cirrus_core::edits::Members;
use cirrus_core::Octree;
use cirrus_render::{Camera, CloudView, Projection, RenderEvent, RenderLimits, ViewerEngine};
use glam::DVec3;

use common::{point_octree, real_device, view};

#[test]
#[ignore = "requires a real graphics adapter"]
fn real_adapter_never_sees_a_dropped_point() -> Result<(), String> {
    const DROPPED: [f64; 3] = [-0.6, 0.0, 0.0];
    const KEPT: [f64; 3] = [0.6, 0.0, 0.0];
    const VIEWPORT: [u32; 2] = [96, 64];
    let fixture = point_octree(&[DROPPED, KEPT]);
    let mut masked = Octree::open(&fixture.directory.path().join("test.octree")).unwrap();
    let mut mask = Members::default();
    mask.insert("r", 2, vec![1]);
    masked.apply_mask(Arc::new(mask)).unwrap();

    let (_, device, queue) = real_device()?;
    let mut engine = ViewerEngine::new(
        &device,
        &queue,
        wgpu::TextureFormat::Bgra8UnormSrgb,
        RenderLimits::default(),
    );
    let cloud = CloudView {
        point_size: 6.0,
        ..view(1)
    };
    engine.attach(cloud.key, Arc::new(masked));
    // What the field overlays and their histogram are built from.
    let seen = Arc::new(Mutex::new(Vec::new()));
    let log = Arc::clone(&seen);
    engine.set_scalar_overlay(
        cloud.key,
        Some(Arc::new(move |_: &str, data: &cirrus_core::NodeData| {
            log.lock().unwrap().push(data.len());
            Some(vec![0.0; data.len()])
        })),
    );
    let camera = Camera {
        target: DVec3::ZERO,
        yaw: -std::f64::consts::FRAC_PI_2,
        pitch: std::f64::consts::FRAC_PI_2 - 1e-6,
        distance: 4.0,
        vertical_fov: std::f64::consts::FRAC_PI_4,
        ortho_height: 4.0,
        projection: Projection::Perspective,
        dolly_below: 0.0,
    };
    let pixel = |world: [f64; 3]| {
        let relative = DVec3::from_array(world) - camera.origin();
        let clip = camera.view_projection(VIEWPORT) * relative.extend(1.0);
        let ndc = clip.truncate() / clip.w;
        [
            ((ndc.x + 1.0) * 0.5 * f64::from(VIEWPORT[0])) as u32,
            ((1.0 - ndc.y) * 0.5 * f64::from(VIEWPORT[1])) as u32,
        ]
    };
    engine.set_view(camera.clone(), VIEWPORT, vec![cloud.clone()]);

    let deadline = Instant::now() + Duration::from_secs(300);
    let mut answers = Vec::new();
    let mut requested = false;
    while answers.len() < 2 {
        assert!(Instant::now() < deadline, "no answer: {:?}", engine.stats());
        let mut encoder = device.create_command_encoder(&Default::default());
        engine.prepare_frame(&device, &queue, &mut encoder);
        queue.submit([encoder.finish()]);
        engine.after_submit(&queue);
        device
            .poll(wgpu::PollType::wait_indefinitely())
            .map_err(|error| error.to_string())?;
        for event in engine.drain_events() {
            if let RenderEvent::Pick { request, hit } = event {
                let point = hit.map(|hit| (hit.point.record_index, hit.point.local_position));
                answers.push((request, point));
                if request == 1 {
                    engine.request_pick(2, pixel(KEPT));
                }
            }
        }
        let stats = engine.stats();
        if !requested && stats.visible_points == 1 && stats.pending_uploads == 0 {
            requested = true;
            engine.request_pick(1, pixel(DROPPED));
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    // Part numbering: the only kept record is 0.
    let [(1, None), (2, Some((0, position)))] = answers[..] else {
        panic!("{answers:?}");
    };
    // The record is re-read on the CPU: it has to be the kept point.
    assert!(
        position.abs_diff_eq(DVec3::from_array(KEPT), 1e-3),
        "{position}"
    );
    let seen = seen.lock().unwrap();
    assert!(!seen.is_empty() && seen.iter().all(|&n| n == 1), "{seen:?}");
    Ok(())
}
