mod common;

use std::mem::size_of;
use std::sync::Arc;
use std::time::{Duration, Instant};

use glam::DVec3;
use nebula_core::Aabb;
use nebula_core::NodeData;
use nebula_render::gpu::{normalize_intensity, pack_node, GpuPoint};
use nebula_render::{
    read_rgba, Camera, ClassStyle, ClipBox, ColorMode, EdlSettings, Projection, RenderEvent,
    RenderLimits, ScalarOverlay, ScalarRamp, ViewerEngine, SCALAR_NONE, SCALAR_RAMP,
};

use common::{classified_octree, point_octree, real_device, test_octree, view};

#[test]
fn gpu_record_has_exact_budgeted_size() {
    assert_eq!(size_of::<GpuPoint>(), 40);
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
        class_override: None,
        scalar: None,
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
    let uniform_stride = 672_u64.div_ceil(uniform_alignment) * uniform_alignment;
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
            gpu_bytes: uniform_stride,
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
        assert!(
            (1..=8).contains(&stats.drawn_points),
            "every node is thinned to fit the cap: {}",
            stats.drawn_points
        );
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

const CLASS_VIEWPORT: [u32; 2] = [96, 64];
const LEFT: [f64; 3] = [-0.5, 0.0, 0.0];
const RIGHT: [f64; 3] = [0.5, 0.0, 0.0];

#[test]
#[ignore = "requires a real graphics adapter"]
fn class_palette_colours_and_hides_points() -> Result<(), String> {
    let (info, device, queue) = real_device()?;
    eprintln!("adapter: {info:?}");
    let fixture = classified_octree(&[(LEFT, 2), (RIGHT, 6)]);
    let mut engine = ViewerEngine::new(
        &device,
        &queue,
        wgpu::TextureFormat::Rgba8UnormSrgb,
        RenderLimits::default(),
    );
    engine
        .set_edl(EdlSettings {
            enabled: false,
            ..EdlSettings::default()
        })
        .unwrap();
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
    let mut cloud = nebula_render::CloudView {
        point_size: 6.0,
        color: ColorMode::Classification,
        ..view(1)
    };
    engine.attach(cloud.key, Arc::clone(&fixture.octree));
    let mut styles = [ClassStyle {
        color: [170; 3],
        visible: true,
        highlight: false,
        fade: 1.0,
    }; 256];
    styles[2].color = [255, 0, 0];
    styles[6].color = [0, 255, 0];
    engine.set_class_styles(&styles);

    let frame = |engine: &mut ViewerEngine| -> Result<(Vec<u8>, Vec<RenderEvent>), String> {
        let mut encoder = device.create_command_encoder(&Default::default());
        engine.prepare_frame(&device, &queue, &mut encoder);
        queue.submit([encoder.finish()]);
        engine.after_submit(&queue);
        device
            .poll(wgpu::PollType::wait_indefinitely())
            .map_err(|error| error.to_string())?;
        let events = engine.drain_events();
        Ok((read_colors(&device, &queue, engine)?, events))
    };
    engine.set_view(camera.clone(), CLASS_VIEWPORT, vec![cloud.clone()]);
    let deadline = Instant::now() + Duration::from_secs(3);
    let pixels = loop {
        let (pixels, _) = frame(&mut engine)?;
        let stats = engine.stats();
        if stats.visible_points == 2 && stats.pending_loads == 0 && stats.pending_uploads == 0 {
            break pixels;
        }
        if Instant::now() >= deadline {
            return Err(format!("engine did not settle: {stats:?}"));
        }
        std::thread::sleep(Duration::from_millis(2));
    };
    let pixel_of = |world: [f64; 3]| -> usize {
        let relative = DVec3::from_array(world) - camera.origin();
        let clip = camera.view_projection(CLASS_VIEWPORT) * relative.extend(1.0);
        let ndc = clip.truncate() / clip.w;
        let x = ((ndc.x + 1.0) * 0.5 * f64::from(CLASS_VIEWPORT[0])) as usize;
        let y = ((1.0 - ndc.y) * 0.5 * f64::from(CLASS_VIEWPORT[1])) as usize;
        (y * CLASS_VIEWPORT[0] as usize + x) * 4
    };
    let at = |pixels: &[u8], world| pixels[pixel_of(world)..pixel_of(world) + 3].to_vec();
    let background = pixels[..3].to_vec();
    assert_eq!(at(&pixels, LEFT), [255, 0, 0]);
    assert_eq!(at(&pixels, RIGHT), [0, 255, 0]);

    styles[6].visible = false;
    engine.set_class_styles(&styles);
    let (pixels, _) = frame(&mut engine)?;
    assert_eq!(at(&pixels, LEFT), [255, 0, 0]);
    assert_eq!(at(&pixels, RIGHT), background, "class 6 is hidden");
    assert_eq!(engine.stats().pending_uploads, 0, "no point re-upload");

    cloud.color = ColorMode::Rgb;
    engine.set_view(camera.clone(), CLASS_VIEWPORT, vec![cloud.clone()]);
    let (pixels, _) = frame(&mut engine)?;
    assert_ne!(at(&pixels, LEFT), background);
    assert_eq!(at(&pixels, RIGHT), background, "hidden in every mode");
    let rgb_left = at(&pixels, LEFT);
    styles[6].visible = true;
    styles[6].highlight = true;
    engine.set_class_styles(&styles);
    let (pixels, _) = frame(&mut engine)?;
    assert_eq!(at(&pixels, RIGHT), [0, 255, 0], "highlight overrides Rgb");
    assert_eq!(at(&pixels, LEFT), rgb_left, "other classes keep Rgb");
    styles[6].visible = false;
    styles[6].highlight = false;
    engine.set_class_styles(&styles);

    let pick = |engine: &mut ViewerEngine, request, world: [f64; 3]| {
        let index = pixel_of(world) / 4;
        let pixel = [
            (index % CLASS_VIEWPORT[0] as usize) as u32,
            (index / CLASS_VIEWPORT[0] as usize) as u32,
        ];
        engine.request_pick(request, pixel);
        let deadline = Instant::now() + Duration::from_secs(3);
        loop {
            if let Some(hit) = frame(engine)?.1.iter().find_map(|event| match event {
                RenderEvent::Pick { request: id, hit } if *id == request => Some(hit.clone()),
                _ => None,
            }) {
                return Ok::<_, String>(hit);
            }
            if Instant::now() >= deadline {
                return Err(format!("pick {request} never completed"));
            }
        }
    };
    assert!(pick(&mut engine, 1, LEFT)?.is_some(), "visible class picks");
    for style in &mut styles {
        style.visible = false;
    }
    engine.set_class_styles(&styles);
    assert!(pick(&mut engine, 2, LEFT)?.is_none());
    assert!(pick(&mut engine, 3, RIGHT)?.is_none());

    // palette_grows_past_256_entries: deletion classes need indices past 255.
    cloud.color = ColorMode::Classification;
    engine.set_view(camera.clone(), CLASS_VIEWPORT, vec![cloud.clone()]);
    let mut wide = vec![
        ClassStyle {
            color: [170; 3],
            visible: true,
            highlight: false,
            fade: 1.0,
        };
        300
    ];
    wide[2].visible = false;
    wide[6].color = [0, 255, 0];
    engine.set_class_styles(&wide);
    let (pixels, _) = frame(&mut engine)?;
    assert_eq!(at(&pixels, LEFT), background, "class 2 is hidden");
    assert_eq!(at(&pixels, RIGHT), [0, 255, 0], "class 6 is drawn");

    // class_overlay_and_reload_recolour_resident_nodes: edit layers reach the
    // GPU through the overlay, applied when a node is read again.
    wide[2] = ClassStyle {
        color: [255, 0, 0],
        visible: true,
        highlight: false,
        fade: 1.0,
    };
    wide[280].color = [0, 0, 255];
    engine.set_class_styles(&wide);
    engine.set_class_overlay(
        cloud.key,
        Some(Arc::new(|name: &str, data: &NodeData| {
            (name == "r").then(|| vec![280; data.len()])
        })),
    );
    let (pixels, _) = frame(&mut engine)?;
    assert_eq!(
        at(&pixels, LEFT),
        [255, 0, 0],
        "resident nodes keep classes"
    );
    engine.reload_nodes(cloud.key, &["r".to_string()]);
    let deadline = Instant::now() + Duration::from_secs(3);
    loop {
        let (pixels, _) = frame(&mut engine)?;
        if at(&pixels, LEFT) == [0, 0, 255] && at(&pixels, RIGHT) == [0, 0, 255] {
            break;
        }
        if Instant::now() >= deadline {
            return Err(format!("overlay never applied: {:?}", engine.stats()));
        }
        std::thread::sleep(Duration::from_millis(2));
    }

    // scalar_overlay_colours_points: a per-point scalar draws through the
    // diverging ramp once the node is read again. It takes the intensity
    // slot, so removing it brings the finite raw intensity back.
    cloud.color = ColorMode::Scalar {
        low: -0.01,
        high: 0.03,
        ramp: ScalarRamp::BlueRed,
        hide_outside: false,
    };
    engine.set_view(camera.clone(), CLASS_VIEWPORT, vec![cloud.clone()]);
    let near = |pixel: &[u8], want: [u8; 3]| {
        pixel
            .iter()
            .zip(want)
            .all(|(got, want)| got.abs_diff(want) <= 2)
    };
    let scalar = |engine: &mut ViewerEngine, value: Option<f32>| -> Result<Vec<u8>, String> {
        let overlay = value.map(|value| -> ScalarOverlay {
            Arc::new(move |_: &str, data: &NodeData| Some(vec![value; data.len()]))
        });
        engine.set_scalar_overlay(cloud.key, overlay);
        let nodes = engine.loaded_nodes(cloud.key);
        engine.reload_nodes(cloud.key, &nodes);
        let deadline = Instant::now() + Duration::from_secs(3);
        loop {
            frame(engine)?;
            let stats = engine.stats();
            if stats.visible_points == 2 && stats.pending_loads == 0 && stats.pending_uploads == 0 {
                return Ok(at(&frame(engine)?.0, LEFT));
            }
            if Instant::now() >= deadline {
                return Err(format!("scalar overlay never applied: {stats:?}"));
            }
            std::thread::sleep(Duration::from_millis(2));
        }
    };
    for (value, want) in [
        (0.03, SCALAR_RAMP[4]),
        (-0.01, SCALAR_RAMP[0]),
        (0.01, SCALAR_RAMP[2]),
        (0.05, SCALAR_NONE),
        (-0.02, SCALAR_NONE),
        (f32::NAN, SCALAR_NONE),
    ] {
        let pixel = scalar(&mut engine, Some(value))?;
        assert!(near(&pixel, want), "{value}: {pixel:?}");
    }
    let pixel = scalar(&mut engine, None)?;
    assert!(
        !near(&pixel, SCALAR_NONE),
        "raw intensity is back: {pixel:?}"
    );
    scalar(&mut engine, Some(0.01))?;
    cloud.color = ColorMode::Rgb;
    engine.set_view(camera.clone(), CLASS_VIEWPORT, vec![cloud.clone()]);
    let (pixels, _) = frame(&mut engine)?;
    assert_eq!(at(&pixels, LEFT), [255, 255, 255], "no RGB draws white");

    // scalar_ramp_and_hiding: the view picks the ramp; hiding drops points
    // off the ramp from the frame and from picking. The overlay still gives 0.01.
    let scalar_view = |low: f32, ramp: ScalarRamp, hide_outside: bool| ColorMode::Scalar {
        low,
        high: 0.05,
        ramp,
        hide_outside,
    };
    cloud.color = scalar_view(0.01, ScalarRamp::Viridis, false);
    engine.set_view(camera.clone(), CLASS_VIEWPORT, vec![cloud.clone()]);
    let pixel = at(&frame(&mut engine)?.0, LEFT);
    let viridis = ScalarRamp::Viridis.stops()[0];
    assert!(near(&pixel, viridis), "Viridis low: {pixel:?}");
    cloud.color = scalar_view(0.02, ScalarRamp::Viridis, true);
    engine.set_view(camera.clone(), CLASS_VIEWPORT, vec![cloud.clone()]);
    assert_eq!(at(&frame(&mut engine)?.0, LEFT), background, "hidden");
    assert!(
        pick(&mut engine, 4, LEFT)?.is_none(),
        "hidden is not picked"
    );
    cloud.color = scalar_view(-0.01, ScalarRamp::Viridis, true);
    engine.set_view(camera.clone(), CLASS_VIEWPORT, vec![cloud.clone()]);
    assert!(pick(&mut engine, 5, LEFT)?.is_some(), "in range picks");
    Ok(())
}

/// The clear colour fills empty space with EDL on or off.
#[test]
#[ignore = "needs a real GPU adapter"]
fn background_uses_the_set_clear_colour() -> Result<(), String> {
    let (_, device, queue) = real_device()?;
    let mut engine = ViewerEngine::new(
        &device,
        &queue,
        wgpu::TextureFormat::Rgba8UnormSrgb,
        RenderLimits::default(),
    );
    let linear = |c: u8| {
        let c = f64::from(c) / 255.0;
        ((c + 0.055) / 1.055).powf(2.4)
    };
    engine.set_background([0x20, 0x25, 0x2B].map(linear));
    let camera = Camera {
        target: DVec3::ZERO,
        yaw: 0.0,
        pitch: 0.0,
        distance: 4.0,
        vertical_fov: std::f64::consts::FRAC_PI_4,
        ortho_height: 4.0,
        projection: Projection::Perspective,
        dolly_below: 0.0,
    };
    engine.set_view(camera, CLASS_VIEWPORT, Vec::new());
    // EDL shades only silhouettes, so empty background is the same either way.
    for enabled in [false, true] {
        engine
            .set_edl(EdlSettings {
                enabled,
                ..EdlSettings::default()
            })
            .unwrap();
        let mut encoder = device.create_command_encoder(&Default::default());
        engine.prepare_frame(&device, &queue, &mut encoder);
        queue.submit([encoder.finish()]);
        engine.after_submit(&queue);
        device
            .poll(wgpu::PollType::wait_indefinitely())
            .map_err(|error| error.to_string())?;
        let pixels = read_colors(&device, &queue, &engine)?;
        for (got, want) in pixels[..3].iter().zip([0x20u8, 0x25, 0x2B]) {
            assert!(got.abs_diff(want) <= 1, "edl {enabled}: {:?}", &pixels[..3]);
        }
    }
    Ok(())
}

#[test]
#[ignore = "requires a real graphics adapter"]
fn section_dim_darkens_outside_points() -> Result<(), String> {
    let (info, device, queue) = real_device()?;
    eprintln!("adapter: {info:?}");
    let fixture = classified_octree(&[(LEFT, 2)]);
    let mut engine = ViewerEngine::new(
        &device,
        &queue,
        wgpu::TextureFormat::Rgba8UnormSrgb,
        RenderLimits::default(),
    );
    engine
        .set_edl(EdlSettings {
            enabled: false,
            ..EdlSettings::default()
        })
        .unwrap();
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
    let mut cloud = nebula_render::CloudView {
        point_size: 6.0,
        color: ColorMode::Uniform([1.0, 1.0, 1.0]),
        ..view(1)
    };
    engine.attach(cloud.key, Arc::clone(&fixture.octree));
    let mut render = |cloud: &nebula_render::CloudView| -> Result<Vec<u8>, String> {
        engine.set_view(camera.clone(), CLASS_VIEWPORT, vec![cloud.clone()]);
        let deadline = Instant::now() + Duration::from_secs(3);
        loop {
            let mut encoder = device.create_command_encoder(&Default::default());
            engine.prepare_frame(&device, &queue, &mut encoder);
            queue.submit([encoder.finish()]);
            engine.after_submit(&queue);
            device
                .poll(wgpu::PollType::wait_indefinitely())
                .map_err(|error| error.to_string())?;
            let stats = engine.stats();
            if stats.visible_points == 1 && stats.pending_loads == 0 && stats.pending_uploads == 0 {
                return read_colors(&device, &queue, &engine);
            }
            if Instant::now() >= deadline {
                return Err(format!("engine did not settle: {stats:?}"));
            }
            std::thread::sleep(Duration::from_millis(2));
        }
    };
    let relative = DVec3::from_array(LEFT) - camera.origin();
    let clip = camera.view_projection(CLASS_VIEWPORT) * relative.extend(1.0);
    let ndc = clip.truncate() / clip.w;
    let x = ((ndc.x + 1.0) * 0.5 * f64::from(CLASS_VIEWPORT[0])) as usize;
    let y = ((1.0 - ndc.y) * 0.5 * f64::from(CLASS_VIEWPORT[1])) as usize;
    let at = (y * CLASS_VIEWPORT[0] as usize + x) * 4;

    let full = render(&cloud)?;
    let background = full[..3].to_vec();
    assert_ne!(full[at..at + 3], background[..]);
    // A thin slab above the point: the point is outside it.
    cloud.section_clip = Some(ClipBox::new(
        Aabb::new([-2.0, -2.0, 0.3], [2.0, 2.0, 0.35]),
        true,
    ));
    let hidden = render(&cloud)?;
    assert_eq!(hidden[at..at + 3], background[..], "slab only hides it");
    cloud.section_dim = true;
    let dimmed = render(&cloud)?;
    assert_ne!(dimmed[at..at + 3], background[..], "dimmed still draws");
    assert!(
        f32::from(dimmed[at]) <= 0.3 * f32::from(full[at]),
        "dimmed {:?} full {:?}",
        &dimmed[at..at + 3],
        &full[at..at + 3]
    );
    Ok(())
}

/// RGBA bytes of the viewport target, rows unpadded.
fn read_colors(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    engine: &ViewerEngine,
) -> Result<Vec<u8>, String> {
    read_rgba(
        device,
        queue,
        engine.color_texture().ok_or("no viewport target")?,
    )
}

/// A point under an orthographic top-down tile camera lands within half a
/// pixel of its projected position, on an otherwise transparent target.
#[test]
#[ignore = "requires a real graphics adapter"]
fn ortho_tile_places_a_point_within_half_a_pixel() -> Result<(), String> {
    const TILE: [u32; 2] = [64, 64];
    let (info, device, queue) = real_device()?;
    eprintln!("adapter: {info:?}");
    let fixture = point_octree(&[[0.3, -0.2, 0.0]]);
    let mut engine = ViewerEngine::new(
        &device,
        &queue,
        wgpu::TextureFormat::Rgba8UnormSrgb,
        RenderLimits::default(),
    );
    engine.set_transparent_background(true);
    let cloud = nebula_render::CloudView {
        point_size: 1.0,
        ..view(1)
    };
    engine.attach(cloud.key, Arc::clone(&fixture.octree));
    let camera = Camera {
        target: DVec3::ZERO,
        yaw: -std::f64::consts::FRAC_PI_2,
        pitch: std::f64::consts::FRAC_PI_2,
        distance: 10.0,
        vertical_fov: std::f64::consts::FRAC_PI_4,
        ortho_height: 2.0,
        projection: Projection::Orthographic,
        dolly_below: 0.0,
    };
    engine.set_view(camera, TILE, vec![cloud]);
    let deadline = Instant::now() + Duration::from_secs(3);
    let pixels = loop {
        let mut encoder = device.create_command_encoder(&Default::default());
        engine.prepare_frame(&device, &queue, &mut encoder);
        queue.submit([encoder.finish()]);
        engine.after_submit(&queue);
        device
            .poll(wgpu::PollType::wait_indefinitely())
            .map_err(|error| error.to_string())?;
        let stats = engine.stats();
        if stats.visible_points == 1 && stats.pending_loads == 0 && stats.pending_uploads == 0 {
            break read_rgba(
                &device,
                &queue,
                engine.color_texture().ok_or("no viewport target")?,
            )?;
        }
        if Instant::now() >= deadline {
            return Err(format!("engine did not settle: {stats:?}"));
        }
        std::thread::sleep(Duration::from_millis(2));
    };
    let (mut weight, mut sum_x, mut sum_y) = (0.0, 0.0, 0.0);
    for (index, pixel) in pixels.as_chunks::<4>().0.iter().enumerate() {
        let alpha = f64::from(pixel[3]);
        if alpha > 0.0 {
            let (x, y) = (index % TILE[0] as usize, index / TILE[0] as usize);
            assert!(
                x.abs_diff(41) <= 2 && y.abs_diff(38) <= 2,
                "stray pixel at ({x}, {y}): {pixel:?}"
            );
            weight += alpha;
            sum_x += alpha * x as f64;
            sum_y += alpha * y as f64;
        }
    }
    assert!(weight > 0.0, "the point was not drawn");
    let centre = (sum_x / weight + 0.5, sum_y / weight + 0.5);
    let want = ((0.3 + 1.0) / 2.0 * 64.0, (1.0 - (-0.2 + 1.0) / 2.0) * 64.0);
    assert!(
        (centre.0 - want.0).abs() <= 0.5 && (centre.1 - want.1).abs() <= 0.5,
        "centroid {centre:?}, want {want:?}"
    );
    Ok(())
}

#[test]
#[ignore = "requires a real graphics adapter"]
fn refinement_loads_past_the_roots_when_the_budget_holds_the_whole_tree() -> Result<(), String> {
    let (_, device, queue) = real_device()?;
    // 1 + 8 + 64 nodes of 8 points: 584 in all.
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
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("cirrus refinement frame"),
        });
        engine.prepare_frame(&device, &queue, &mut encoder);
        queue.submit([encoder.finish()]);
        engine.after_submit(&queue);
        device
            .poll(wgpu::PollType::wait_indefinitely())
            .map_err(|error| error.to_string())?;
        let stats = engine.stats();
        if stats.visible_points == 584 {
            return Ok(());
        }
        if Instant::now() >= deadline {
            return Err(format!("refinement stalled: {stats:?}"));
        }
        std::thread::sleep(Duration::from_millis(2));
    }
}

#[test]
#[ignore = "requires a real graphics adapter"]
fn export_tile_settles_at_the_floor() -> Result<(), String> {
    let (_, device, queue) = real_device()?;
    // Root spacing 0.5 is 4 px at 64 px over an ortho height of 8, so the
    // 1 px floor stops at level 2: 1 + 8 + 64 nodes of 8 points.
    let fixture = common::wide_test_octree(3, 8);
    let cloud = view(1);
    let mut engine = ViewerEngine::new(
        &device,
        &queue,
        wgpu::TextureFormat::Rgba8UnormSrgb,
        RenderLimits {
            point_budget: 1 << 30,
            cpu_bytes: 16 << 20,
            gpu_bytes: 16 << 20,
        },
    );
    engine.set_draw_cap(u64::MAX);
    engine.set_refine_floor(1.0);
    engine.attach(cloud.key, Arc::clone(&fixture.octree));
    let mut camera = Camera {
        target: DVec3::ZERO,
        yaw: -std::f64::consts::FRAC_PI_2,
        pitch: std::f64::consts::FRAC_PI_2,
        distance: 10.0,
        vertical_fov: std::f64::consts::FRAC_PI_4,
        ortho_height: 8.0,
        projection: Projection::Orthographic,
        dolly_below: 0.0,
    };
    engine.set_view(camera.clone(), [64, 64], vec![cloud.clone()]);
    let frame = |engine: &mut ViewerEngine| -> Result<(), String> {
        let mut encoder = device.create_command_encoder(&Default::default());
        engine.prepare_frame(&device, &queue, &mut encoder);
        queue.submit([encoder.finish()]);
        engine.after_submit(&queue);
        device
            .poll(wgpu::PollType::wait_indefinitely())
            .map(|_| ())
            .map_err(|error| error.to_string())
    };
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        frame(&mut engine)?;
        if let Some(truncated) = engine.detail_settled() {
            assert!(!truncated);
            break;
        }
        if Instant::now() >= deadline {
            return Err(format!("tile did not settle: {:?}", engine.stats()));
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    assert_eq!(
        engine.stats().drawn_points,
        73 * 8,
        "a level 3 node was drawn"
    );
    // Zooming in brings level 3 above the floor; it has to load first.
    camera.ortho_height = 4.0;
    engine.set_view(camera, [64, 64], vec![cloud]);
    frame(&mut engine)?;
    assert_eq!(engine.detail_settled(), None);
    Ok(())
}

#[test]
#[ignore = "requires a real graphics adapter"]
fn a_node_released_before_upload_is_read_again_when_wanted() -> Result<(), String> {
    let (_, device, queue) = real_device()?;
    let fixture = test_octree(8, &[8, 8]);
    let mut engine = ViewerEngine::new(
        &device,
        &queue,
        wgpu::TextureFormat::Rgba8UnormSrgb,
        RenderLimits::default(),
    );
    let cloud = view(1);
    engine.attach(cloud.key, Arc::clone(&fixture.octree));
    let camera = Camera::fit(Aabb::new([-1.0; 3], [1.0; 3]), 1.0);
    engine.set_view(camera, [64, 64], vec![cloud]);
    let wait = |engine: &mut ViewerEngine, ready: &dyn Fn(&ViewerEngine) -> bool| {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            engine.selected_nodes(); // takes in what the readers sent
            if ready(engine) {
                return Ok(());
            }
            if Instant::now() >= deadline {
                return Err(format!("timed out: {:?}", engine.stats()));
            }
            std::thread::sleep(Duration::from_millis(2));
        }
    };
    let frame = |engine: &mut ViewerEngine| {
        let mut encoder = device.create_command_encoder(&Default::default());
        engine.prepare_frame(&device, &queue, &mut encoder);
        queue.submit([encoder.finish()]);
        engine.after_submit(&queue);
        let _ = device.poll(wgpu::PollType::wait_indefinitely());
    };
    // All three nodes are decoded and none is uploaded.
    wait(&mut engine, &|engine| {
        let stats = engine.stats();
        engine.selection_done().is_some()
            && stats.pending_loads == 0
            && stats.pending_uploads == 0
            && stats.cpu_bytes > 0
    })?;
    // The view wants only the root when the uploads start.
    engine.set_point_budget(8);
    wait(&mut engine, &|engine| engine.selection_done().is_some())?;
    frame(&mut engine);
    engine.set_point_budget(1 << 20);
    let deadline = Instant::now() + Duration::from_secs(10);
    while engine.selection_status() != nebula_render::SelectionStatus::Complete {
        if Instant::now() >= deadline {
            return Err(format!("never completed: {:?}", engine.stats()));
        }
        frame(&mut engine);
        std::thread::sleep(Duration::from_millis(2));
    }
    assert_eq!(engine.stats().visible_points, 24);
    Ok(())
}
