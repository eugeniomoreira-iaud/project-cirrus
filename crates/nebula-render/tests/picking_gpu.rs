mod common;

use std::f64::consts::{FRAC_PI_2, FRAC_PI_4};
use std::sync::Arc;
use std::time::{Duration, Instant};

use glam::DVec3;
use nebula_core::Aabb;
use nebula_render::{
    Camera, ClipBox, CloudView, Pane, PickHit, Projection, RenderEvent, RenderLimits, RenderStats,
    ViewerEngine,
};

use common::{point_octree, real_device, test_octree, view};

const NEAR: [f64; 3] = [0.0, 0.0, 0.5];
const FAR: [f64; 3] = [0.0, 0.0, -0.5];
const SIDE: [f64; 3] = [0.6, -0.3, 0.0];
/// Non-square, so pixel addressing is checked on both physical axes.
const VIEWPORT: [u32; 2] = [96, 64];

struct Harness {
    device: wgpu::Device,
    queue: wgpu::Queue,
    engine: ViewerEngine,
    camera: Camera,
    cloud: CloudView,
    events: Vec<RenderEvent>,
}

impl Harness {
    fn new(octree: Arc<nebula_core::Octree>, limits: RenderLimits) -> Result<Self, String> {
        let (info, device, queue) = real_device()?;
        eprintln!("adapter: {info:?}");
        let mut engine =
            ViewerEngine::new(&device, &queue, wgpu::TextureFormat::Bgra8UnormSrgb, limits);
        let cloud = CloudView {
            point_size: 6.0,
            ..view(1)
        };
        engine.attach(cloud.key, octree);
        let mut harness = Self {
            device,
            queue,
            engine,
            // Looking straight down -Z, so NEAR hides FAR on the same pixel.
            camera: Camera {
                target: DVec3::ZERO,
                yaw: -FRAC_PI_2,
                pitch: FRAC_PI_2 - 1e-6,
                distance: 4.0,
                vertical_fov: FRAC_PI_4,
                ortho_height: 4.0,
                projection: Projection::Perspective,
                dolly_below: 0.0,
            },
            cloud,
            events: Vec::new(),
        };
        harness.set_view(VIEWPORT);
        Ok(harness)
    }

    fn set_view(&mut self, viewport: [u32; 2]) {
        self.engine
            .set_view(self.camera.clone(), viewport, vec![self.cloud.clone()]);
    }

    fn frame(&mut self) -> Result<RenderStats, String> {
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("cirrus picking test frame"),
            });
        self.engine
            .prepare_frame(&self.device, &self.queue, &mut encoder);
        self.queue.submit([encoder.finish()]);
        self.engine.after_submit(&self.queue);
        self.device
            .poll(wgpu::PollType::wait_indefinitely())
            .map_err(|error| error.to_string())?;
        self.events.extend(self.engine.drain_events());
        Ok(self.engine.stats())
    }

    fn settle(&mut self, visible: u64) -> Result<RenderStats, String> {
        let deadline = Instant::now() + Duration::from_secs(3);
        loop {
            let stats = self.frame()?;
            if stats.visible_points == visible
                && stats.pending_loads == 0
                && stats.pending_uploads == 0
            {
                return Ok(stats);
            }
            if Instant::now() >= deadline {
                return Err(format!("engine did not settle: {stats:?}"));
            }
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    fn wait_pick(&mut self, request: u64) -> Result<Option<PickHit>, String> {
        let deadline = Instant::now() + Duration::from_secs(3);
        loop {
            self.frame()?;
            let answers = self
                .events
                .iter()
                .filter_map(|event| match event {
                    RenderEvent::Pick { request: id, hit } if *id == request => Some(hit.clone()),
                    _ => None,
                })
                .collect::<Vec<_>>();
            match answers.as_slice() {
                [] if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(2)),
                [] => return Err(format!("pick {request} never completed")),
                [hit] => return Ok(hit.clone()),
                _ => return Err(format!("pick {request} completed more than once")),
            }
        }
    }

    fn pick(&mut self, request: u64, pixel: [u32; 2]) -> Result<Option<PickHit>, String> {
        self.engine.request_pick(request, pixel);
        self.wait_pick(request)
    }

    fn pixel_of(&self, world: [f64; 3], viewport: [u32; 2]) -> [u32; 2] {
        let relative = DVec3::from_array(world) - self.camera.origin();
        let clip = self.camera.view_projection(viewport) * relative.extend(1.0);
        let ndc = clip.truncate() / clip.w;
        [
            ((ndc.x + 1.0) * 0.5 * f64::from(viewport[0])) as u32,
            ((1.0 - ndc.y) * 0.5 * f64::from(viewport[1])) as u32,
        ]
    }
}

fn record(hit: Option<PickHit>) -> Option<(String, u32, DVec3)> {
    hit.map(|hit| {
        (
            hit.point.node_name,
            hit.point.record_index,
            hit.point.local_position,
        )
    })
}

fn assert_record(hit: Option<PickHit>, node: &str, index: u32, local: [f64; 3]) {
    let (name, record_index, position) = record(hit).expect("expected a visible point");
    assert_eq!((name.as_str(), record_index), (node, index));
    assert!(
        position.abs_diff_eq(DVec3::from_array(local), 1e-3),
        "{position} != {local:?}"
    );
}

#[test]
#[ignore = "requires a real graphics adapter"]
fn real_adapter_picks_the_nearest_visible_unclipped_record() -> Result<(), String> {
    let fixture = point_octree(&[NEAR, FAR, SIDE]);
    let mut harness = Harness::new(Arc::clone(&fixture.octree), RenderLimits::default())?;
    let baseline = harness.settle(3)?;
    // FAR's splat covers this pixel too: clipping NEAR below picks FAR there.
    let center = harness.pixel_of(NEAR, VIEWPORT);

    let hit = harness.pick(1, center)?.expect("near splat");
    assert_eq!(hit.point.cloud, harness.cloud.key);
    assert_record(Some(hit), "r", 0, NEAR);
    assert_eq!(
        harness.engine.stats().gpu_bytes,
        baseline.gpu_bytes,
        "pick targets, uniforms and readback are released after decoding"
    );
    let side = harness.pixel_of(SIDE, VIEWPORT);
    assert_ne!(side, center);
    assert_record(harness.pick(2, side)?, "r", 2, SIDE);
    // A click in the gap beside a splat still finds the nearest point.
    let beside = [side[0] + 6, side[1]];
    assert_record(harness.pick(7, beside)?, "r", 2, SIDE);
    assert!(harness.pick(3, [0, 0])?.is_none(), "background");
    assert!(harness.pick(4, [VIEWPORT[0], 0])?.is_none(), "outside");

    harness.cloud.clip = Some(ClipBox {
        yaw: 0.0,
        active: true,
        shown: true,
        bounds: Aabb::new([-1.0; 3], [1.0, 1.0, 0.0]),
        keep_inside: true,
        fade: 1.0,
    });
    harness.set_view(VIEWPORT);
    harness.settle(3)?;
    assert_record(harness.pick(5, center)?, "r", 1, FAR);

    harness.cloud.visible = false;
    harness.set_view(VIEWPORT);
    harness.settle(0)?;
    assert!(harness.pick(6, center)?.is_none(), "hidden cloud");
    Ok(())
}

#[test]
#[ignore = "requires a real graphics adapter"]
fn real_adapter_hides_points_in_a_turned_scene_box() -> Result<(), String> {
    let fixture = point_octree(&[NEAR, FAR, SIDE]);
    let mut harness = Harness::new(Arc::clone(&fixture.octree), RenderLimits::default())?;
    harness.settle(3)?;
    let side = harness.pixel_of(SIDE, VIEWPORT);
    // Thin in X and long in Y around (0.6, 0, 0): SIDE, 0.3 off on Y, is in
    // it; turned a quarter, the box is thin in Y and SIDE is out.
    let mut scene = ClipBox::new(Aabb::new([0.55, -0.4, -0.1], [0.65, 0.4, 0.1]), false);
    let side_index = |hit: Option<nebula_render::PickHit>| hit.map(|hit| hit.point.record_index);
    harness.cloud.scene_clip = Some(scene);
    harness.set_view(VIEWPORT);
    harness.settle(3)?;
    assert_ne!(side_index(harness.pick(1, side)?), Some(2), "kept outside");
    scene.yaw = std::f64::consts::FRAC_PI_2;
    harness.cloud.scene_clip = Some(scene);
    harness.set_view(VIEWPORT);
    harness.settle(3)?;
    assert_record(harness.pick(2, side)?, "r", 2, SIDE);
    scene.active = false;
    scene.yaw = 0.0;
    harness.cloud.scene_clip = Some(scene);
    harness.set_view(VIEWPORT);
    harness.settle(3)?;
    assert_record(harness.pick(3, side)?, "r", 2, SIDE);
    Ok(())
}

#[test]
#[ignore = "requires a real graphics adapter"]
fn real_adapter_hides_points_outside_the_section_slab() -> Result<(), String> {
    let fixture = point_octree(&[NEAR, FAR, SIDE]);
    let mut harness = Harness::new(Arc::clone(&fixture.octree), RenderLimits::default())?;
    harness.settle(3)?;
    let side = harness.pixel_of(SIDE, VIEWPORT);
    // Thin in X and long in Y around (0.6, 0, 0): SIDE, 0.3 off on Y, is in
    // it; turned a quarter, the box is thin in Y and SIDE is out.
    let mut slab = ClipBox::new(Aabb::new([0.55, -0.4, -0.1], [0.65, 0.4, 0.1]), false);
    let side_index = |hit: Option<nebula_render::PickHit>| hit.map(|hit| hit.point.record_index);
    harness.cloud.section_clip = Some(slab);
    harness.set_view(VIEWPORT);
    harness.settle(3)?;
    assert_ne!(side_index(harness.pick(1, side)?), Some(2), "kept outside");
    slab.yaw = std::f64::consts::FRAC_PI_2;
    harness.cloud.section_clip = Some(slab);
    harness.set_view(VIEWPORT);
    harness.settle(3)?;
    assert_record(harness.pick(2, side)?, "r", 2, SIDE);
    slab.active = false;
    slab.yaw = 0.0;
    harness.cloud.section_clip = Some(slab);
    harness.set_view(VIEWPORT);
    harness.settle(3)?;
    assert_record(harness.pick(3, side)?, "r", 2, SIDE);
    Ok(())
}

#[test]
#[ignore = "requires a real graphics adapter"]
fn real_adapter_dimmed_context_draws_but_is_not_picked() -> Result<(), String> {
    let fixture = point_octree(&[NEAR, FAR, SIDE]);
    let mut harness = Harness::new(Arc::clone(&fixture.octree), RenderLimits::default())?;
    harness.settle(3)?;
    let side = harness.pixel_of(SIDE, VIEWPORT);
    let side_index = |hit: Option<nebula_render::PickHit>| hit.map(|hit| hit.point.record_index);
    // Keeps only NEAR's neighbourhood; SIDE is outside.
    harness.cloud.section_clip = Some(ClipBox::new(
        Aabb::new([-0.1, -0.1, 0.4], [0.1, 0.1, 0.6]),
        true,
    ));
    for (request, dim) in [(1, true), (2, false)] {
        harness.cloud.section_dim = dim;
        harness.set_view(VIEWPORT);
        harness.settle(3)?;
        assert_ne!(
            side_index(harness.pick(request, side)?),
            Some(2),
            "dim {dim}"
        );
    }
    Ok(())
}

#[test]
#[ignore = "requires a real graphics adapter"]
fn real_adapter_hides_points_in_a_turned_cloud_box() -> Result<(), String> {
    let fixture = point_octree(&[NEAR, FAR, SIDE]);
    let mut harness = Harness::new(Arc::clone(&fixture.octree), RenderLimits::default())?;
    harness.settle(3)?;
    let side = harness.pixel_of(SIDE, VIEWPORT);
    // Thin in X and long in Y around (0.6, 0, 0): SIDE, 0.3 off on Y, is in
    // it; turned a quarter, the box is thin in Y and SIDE is out.
    let mut clip = ClipBox::new(Aabb::new([0.55, -0.4, -0.1], [0.65, 0.4, 0.1]), false);
    let side_index = |hit: Option<nebula_render::PickHit>| hit.map(|hit| hit.point.record_index);
    harness.cloud.clip = Some(clip);
    harness.set_view(VIEWPORT);
    harness.settle(3)?;
    assert_ne!(side_index(harness.pick(1, side)?), Some(2), "kept outside");
    clip.yaw = std::f64::consts::FRAC_PI_2;
    harness.cloud.clip = Some(clip);
    harness.set_view(VIEWPORT);
    harness.settle(3)?;
    assert_record(harness.pick(2, side)?, "r", 2, SIDE);
    clip.active = false;
    clip.yaw = 0.0;
    harness.cloud.clip = Some(clip);
    harness.set_view(VIEWPORT);
    harness.settle(3)?;
    assert_record(harness.pick(3, side)?, "r", 2, SIDE);
    Ok(())
}

#[test]
#[ignore = "requires a real graphics adapter"]
fn real_adapter_picks_a_scaled_cloud() -> Result<(), String> {
    let fixture = point_octree(&[NEAR, FAR, SIDE]);
    let mut harness = Harness::new(Arc::clone(&fixture.octree), RenderLimits::default())?;
    harness.cloud.transform.scale = 1.5;
    harness.set_view(VIEWPORT);
    harness.settle(3)?;

    let scaled_side = SIDE.map(|axis| axis * 1.5);
    assert_record(
        harness.pick(1, harness.pixel_of(scaled_side, VIEWPORT))?,
        "r",
        2,
        SIDE,
    );
    Ok(())
}

#[test]
#[ignore = "requires a real graphics adapter"]
fn real_adapter_picks_only_the_drawn_prefix_of_a_partial_node() -> Result<(), String> {
    // The packer spreads a node's slots over its records: with three records
    // a two-point prefix draws records 0 and 2, so SIDE (record 1) is left out.
    let fixture = point_octree(&[NEAR, SIDE, FAR]);
    let mut harness = Harness::new(
        Arc::clone(&fixture.octree),
        RenderLimits {
            point_budget: 2,
            ..RenderLimits::default()
        },
    )?;
    harness.settle(2)?;
    let side = harness.pixel_of(SIDE, VIEWPORT);
    assert!(harness.pick(1, side)?.is_none(), "record 1 is not drawn");
    assert_record(
        harness.pick(2, harness.pixel_of(NEAR, VIEWPORT))?,
        "r",
        0,
        NEAR,
    );
    Ok(())
}

#[test]
#[ignore = "requires a real graphics adapter"]
fn real_adapter_completes_pending_picks_after_resize_and_close() -> Result<(), String> {
    let fixture = point_octree(&[NEAR, FAR, SIDE]);
    let mut harness = Harness::new(Arc::clone(&fixture.octree), RenderLimits::default())?;
    let baseline = harness.settle(3)?;

    harness
        .engine
        .request_pick(1, harness.pixel_of(NEAR, VIEWPORT));
    harness.set_view([64, 64]);
    assert!(harness.wait_pick(1)?.is_none(), "resize discards the click");
    assert_eq!(harness.settle(3)?.gpu_bytes, baseline.gpu_bytes);

    // Replacing a queued click completes the replaced one as a miss.
    let center = harness.pixel_of(NEAR, [64, 64]);
    harness.engine.request_pick(2, center);
    harness.engine.request_pick(3, center);
    assert!(harness.wait_pick(2)?.is_none());
    assert_record(harness.wait_pick(3)?, "r", 0, NEAR);

    harness.engine.request_pick(4, center);
    harness.engine.detach(harness.cloud.key);
    assert!(harness.wait_pick(4)?.is_none(), "close discards the click");
    let stats = harness.settle(0)?;
    assert!(harness
        .events
        .iter()
        .any(|event| matches!(event, RenderEvent::Detached(key) if *key == harness.cloud.key)));
    assert_eq!(stats.cpu_bytes, 0);
    Ok(())
}

#[test]
#[ignore = "requires a real graphics adapter"]
fn real_adapter_resolves_original_records_after_decoded_eviction() -> Result<(), String> {
    let fixture = test_octree(1, &[1, 1]);
    let mut harness = Harness::new(Arc::clone(&fixture.octree), RenderLimits::default())?;
    harness.cloud.point_size = 2.0;
    harness.set_view(VIEWPORT);
    let stats = harness.settle(3)?;
    assert_eq!(
        stats.cpu_bytes, 0,
        "decoded node data was released after upload"
    );

    let child = Aabb::new([-1.0; 3], [1.0; 3]).child(1).center();
    assert_record(
        harness.pick(1, harness.pixel_of(child, VIEWPORT))?,
        "r1",
        0,
        child,
    );
    assert_record(
        harness.pick(2, harness.pixel_of([0.0; 3], VIEWPORT))?,
        "r",
        0,
        [0.0; 3],
    );
    Ok(())
}

#[test]
#[ignore = "requires a real graphics adapter"]
fn real_adapter_picks_each_pane_through_its_own_camera() -> Result<(), String> {
    let fixture = point_octree(&[NEAR, FAR, SIDE]);
    let mut harness = Harness::new(Arc::clone(&fixture.octree), RenderLimits::default())?;
    let second = CloudView {
        point_size: 6.0,
        ..view(2)
    };
    harness
        .engine
        .attach(second.key, Arc::clone(&fixture.octree));

    // The right camera centres SIDE, so only its own matrix finds it there.
    let right = Camera {
        target: DVec3::from_array(SIDE),
        ..harness.camera.clone()
    };
    let half = VIEWPORT[0] / 2;
    let pane = |camera: &Camera, x| {
        Some(Pane {
            camera: camera.clone(),
            x,
            width: half,
        })
    };
    let clouds = vec![
        CloudView {
            pane: pane(&harness.camera, 0),
            ..harness.cloud.clone()
        },
        CloudView {
            pane: pane(&right, half),
            ..second.clone()
        },
    ];
    harness
        .engine
        .set_view(harness.camera.clone(), VIEWPORT, clouds);
    harness.settle(6)?;

    let middle = [half / 2, VIEWPORT[1] / 2];
    let left = harness.pick(1, middle)?.expect("left splat");
    assert_eq!(left.point.cloud, harness.cloud.key);
    assert_record(Some(left), "r", 0, NEAR);
    let hit = harness
        .pick(2, [half + middle[0], middle[1]])?
        .expect("right splat");
    assert_eq!(hit.point.cloud, second.key);
    assert_record(Some(hit), "r", 2, SIDE);
    Ok(())
}
