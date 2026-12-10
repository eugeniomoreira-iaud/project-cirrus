mod common;

use std::mem::size_of;
use std::sync::Arc;
use std::time::{Duration, Instant};

use cirrus_core::Aabb;
use cirrus_core::NodeData;
use cirrus_render::gpu::{normalize_intensity, pack_node, GpuPoint};
use cirrus_render::{Camera, RenderEvent, RenderLimits, ViewerEngine};

use common::{real_device, test_octree, view};

#[test]
fn gpu_record_has_exact_budgeted_size() {
    assert_eq!(size_of::<GpuPoint>(), 32);
}

#[test]
fn packing_preserves_record_indices_and_normalizes_rgb() {
    let data = NodeData {
        positions: vec![[1.0, 2.0, 3.0], [4.0, 5.0, 6.0]],
        rgb: Some(vec![[0, 32_768, 65_535], [65_535, 0, 1]]),
        intensity: Some(vec![17, 65_535]),
        normals: None,
        classification: None,
        extras: Vec::new(),
    };

    let packed = pack_node(&data);

    assert_eq!(packed.len(), 2);
    assert_eq!(packed[0].position, [1.0, 2.0, 3.0]);
    assert_eq!(packed[0].record_index, 0);
    assert_eq!(packed[1].record_index, 1);
    assert_eq!(packed[0].rgb_intensity[0], 0.0);
    assert!((packed[0].rgb_intensity[1] - 32_768.0 / 65_535.0).abs() < f32::EPSILON);
    assert_eq!(packed[0].rgb_intensity[2], 1.0);
    assert_eq!(packed[0].rgb_intensity[3], 17.0);
}

#[test]
fn absent_attributes_pack_defined_values() {
    let data = NodeData {
        positions: vec![[0.0; 3]],
        ..NodeData::default()
    };

    assert_eq!(pack_node(&data)[0].rgb_intensity, [0.0; 4]);
}

#[test]
fn constant_intensity_range_uses_mid_gray() {
    assert_eq!(normalize_intensity(42.0, [42.0, 42.0]), 0.5);
    assert_eq!(normalize_intensity(0.0, [0.0, 100.0]), 0.0);
    assert_eq!(normalize_intensity(50.0, [0.0, 100.0]), 0.5);
    assert_eq!(normalize_intensity(100.0, [0.0, 100.0]), 1.0);
}

#[test]
#[ignore = "requires a real graphics adapter"]
fn real_adapter_initializes_and_resizes_private_viewport_targets() -> Result<(), String> {
    let (info, device, queue) = real_device()?;
    eprintln!("adapter: {info:?}");
    let mut engine = ViewerEngine::new(
        &device,
        &queue,
        wgpu::TextureFormat::Bgra8UnormSrgb,
        RenderLimits::default(),
    );

    let camera = Camera::fit(Aabb::new([-1.0; 3], [1.0; 3]), 1.0);
    engine.set_view(camera.clone(), [64, 64], Vec::new());
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
        label: Some("cirrus gpu test encoder"),
    });
    engine.prepare_frame(&device, &queue, &mut encoder);
    queue.submit([encoder.finish()]);
    engine.after_submit(&queue);
    let first_revision = engine.viewport_revision();
    assert!(engine.color_view().is_some());
    // Default EDL adds a 4-byte-per-pixel input target and 16 uniform bytes.
    assert_eq!(engine.stats().viewport_bytes, 64 * 64 * 12 + 16);

    engine.set_view(camera, [32, 48], Vec::new());
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
        label: Some("cirrus gpu resize encoder"),
    });
    engine.prepare_frame(&device, &queue, &mut encoder);
    assert!(engine.viewport_revision() > first_revision);
    assert_eq!(
        engine.stats().viewport_bytes,
        (64 * 64 + 32 * 48) * 12 + 2 * 16,
        "old targets stay charged until the resize submission completes"
    );
    queue.submit([encoder.finish()]);
    engine.after_submit(&queue);
    device
        .poll(wgpu::PollType::wait_indefinitely())
        .map_err(|error| error.to_string())?;
    assert!(engine.stats().pending_uploads > 0);
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
        label: Some("cirrus bounded resize cleanup encoder"),
    });
    engine.prepare_frame(&device, &queue, &mut encoder);
    queue.submit([encoder.finish()]);
    engine.after_submit(&queue);
    assert_eq!(engine.stats().viewport_bytes, 32 * 48 * 12 + 16);
    Ok(())
}

#[test]
#[ignore = "requires a real graphics adapter"]
fn real_engine_streams_uploads_draws_and_reaches_idle() -> Result<(), String> {
    let (info, device, queue) = real_device()?;
    eprintln!("adapter: {info:?}");
    let fixture = test_octree(4, &[]);
    let _directory = fixture.directory;
    let cloud = view(1).key;
    let uniform_alignment = u64::from(device.limits().min_uniform_buffer_offset_alignment);
    let uniform_stride = 256_u64.div_ceil(uniform_alignment) * uniform_alignment;
    let point_buffer_bytes = 4 * size_of::<GpuPoint>() as u64;
    let minimum_gpu_bytes =
        uniform_stride + uniform_stride + point_buffer_bytes + size_of::<GpuPoint>() as u64;
    let mut engine = ViewerEngine::new(
        &device,
        &queue,
        wgpu::TextureFormat::Bgra8UnormSrgb,
        RenderLimits {
            point_budget: 100,
            cpu_bytes: 1 << 20,
            gpu_bytes: minimum_gpu_bytes,
        },
    );
    engine.attach(cloud, Arc::clone(&fixture.octree));
    engine.set_view(
        Camera::fit(Aabb::new([-1.0; 3], [1.0; 3]), 1.0),
        [64, 64],
        vec![view(1)],
    );

    let deadline = Instant::now() + Duration::from_secs(3);
    loop {
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("cirrus real engine frame"),
        });
        engine.prepare_frame(&device, &queue, &mut encoder);
        queue.submit([encoder.finish()]);
        engine.after_submit(&queue);
        device
            .poll(wgpu::PollType::wait_indefinitely())
            .map_err(|error| error.to_string())?;
        let stats = engine.stats();
        if stats.visible_points == 4 && stats.pending_loads == 0 && stats.pending_uploads == 0 {
            break;
        }
        if Instant::now() >= deadline {
            return Err(format!("engine did not settle: {stats:?}"));
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    assert_eq!(
        engine.stats().gpu_bytes,
        uniform_stride + point_buffer_bytes,
        "completion releases both minimum point staging and uniform staging"
    );

    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
        label: Some("cirrus stable real engine frame"),
    });
    engine.prepare_frame(&device, &queue, &mut encoder);
    queue.submit([encoder.finish()]);
    engine.after_submit(&queue);
    assert_eq!(
        engine.stats().pending_uploads,
        0,
        "stable uniforms must not schedule perpetual cleanup callbacks"
    );

    let tight_cloud = view(2).key;
    let mut tight = ViewerEngine::new(
        &device,
        &queue,
        wgpu::TextureFormat::Bgra8UnormSrgb,
        RenderLimits {
            point_budget: 100,
            cpu_bytes: 1 << 20,
            gpu_bytes: 512,
        },
    );
    tight.attach(tight_cloud, fixture.octree);
    tight.set_view(
        Camera::fit(Aabb::new([-1.0; 3], [1.0; 3]), 1.0),
        [64, 64],
        vec![view(2)],
    );
    let deadline = Instant::now() + Duration::from_secs(3);
    let mut errors = Vec::new();
    while errors.is_empty() {
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("cirrus tight budget frame"),
        });
        tight.prepare_frame(&device, &queue, &mut encoder);
        queue.submit([encoder.finish()]);
        tight.after_submit(&queue);
        device
            .poll(wgpu::PollType::wait_indefinitely())
            .map_err(|error| error.to_string())?;
        errors.extend(
            tight
                .drain_events()
                .into_iter()
                .filter_map(|event| match event {
                    RenderEvent::Error { message, .. } => Some(message),
                    _ => None,
                }),
        );
        if Instant::now() >= deadline {
            return Err("tight GPU budget did not produce an error".to_string());
        }
    }
    assert_eq!(errors.len(), 1);
    assert!(errors[0].contains("GPU budget"), "{}", errors[0]);
    for _ in 0..3 {
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("cirrus repeated tight budget frame"),
        });
        tight.prepare_frame(&device, &queue, &mut encoder);
        queue.submit([encoder.finish()]);
        tight.after_submit(&queue);
        device
            .poll(wgpu::PollType::wait_indefinitely())
            .map_err(|error| error.to_string())?;
    }
    assert!(
        tight
            .drain_events()
            .into_iter()
            .all(|event| !matches!(event, RenderEvent::Error { .. })),
        "a permanently impossible upload is reported once per cloud lifetime"
    );
    Ok(())
}

#[test]
#[ignore = "requires a real graphics adapter"]
fn draw_cap_changes_leave_selection_and_residency_alone() -> Result<(), String> {
    let (info, device, queue) = real_device()?;
    eprintln!("adapter: {info:?}");
    let fixture = common::wide_test_octree(2, 8);
    let cloud = view(1).key;
    let mut engine = ViewerEngine::new(
        &device,
        &queue,
        wgpu::TextureFormat::Bgra8UnormSrgb,
        RenderLimits {
            point_budget: 10_000,
            cpu_bytes: 16 << 20,
            gpu_bytes: 16 << 20,
        },
    );
    engine.attach(cloud, Arc::clone(&fixture.octree));
    engine.set_view(
        Camera::fit(Aabb::new([-1.0; 3], [1.0; 3]), 1.0),
        [64, 64],
        vec![view(1)],
    );
    let frame = |engine: &mut ViewerEngine| -> Result<_, String> {
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("cirrus draw cap frame"),
        });
        engine.prepare_frame(&device, &queue, &mut encoder);
        queue.submit([encoder.finish()]);
        engine.after_submit(&queue);
        device
            .poll(wgpu::PollType::wait_indefinitely())
            .map_err(|error| error.to_string())?;
        Ok(engine.stats())
    };
    let deadline = Instant::now() + Duration::from_secs(5);
    let settled = loop {
        let stats = frame(&mut engine)?;
        if stats.visible_points > 8 && stats.pending_loads == 0 && stats.pending_uploads == 0 {
            break stats;
        }
        if Instant::now() >= deadline {
            return Err(format!("engine did not settle: {stats:?}"));
        }
        std::thread::sleep(Duration::from_millis(2));
    };
    assert_eq!(settled.drawn_points, settled.visible_points);

    engine.set_draw_cap(8);
    for _ in 0..5 {
        let stats = frame(&mut engine)?;
        assert_eq!(stats.drawn_points, 8, "only the root is drawn");
        assert_eq!(
            (
                stats.visible_points,
                stats.cpu_bytes,
                stats.gpu_bytes,
                stats.pending_loads,
                stats.pending_uploads
            ),
            (
                settled.visible_points,
                settled.cpu_bytes,
                settled.gpu_bytes,
                0,
                0
            ),
            "the cap must not change selection or residency"
        );
    }
    engine.set_draw_cap(u64::MAX);
    assert_eq!(frame(&mut engine)?.drawn_points, settled.visible_points);
    Ok(())
}
