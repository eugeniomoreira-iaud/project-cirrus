mod common;

use std::f64::consts::{FRAC_PI_2, FRAC_PI_4};
use std::time::{Duration, Instant};

use cirrus_render::{
    Camera, CloudView, EdlSettings, Projection, RenderLimits, RenderStats, ViewerEngine,
};
use glam::DVec3;

use common::{point_octree, real_device, view};

const SIZE: u32 = 64;
const CENTER: u32 = SIZE / 2;

/// A small dense square at z = 0.5 over a wide dense square at z = -0.5,
/// seen straight down -Z: the only depth step is the small square's outline.
fn two_depth_points() -> Vec<[f64; 3]> {
    let square = |half: i32, z: f64| {
        (-half..=half).flat_map(move |x| {
            (-half..=half).map(move |y| [f64::from(x) * 0.05, f64::from(y) * 0.05, z])
        })
    };
    square(3, 0.5).chain(square(19, -0.5)).collect()
}

struct Harness {
    device: wgpu::Device,
    queue: wgpu::Queue,
    engine: ViewerEngine,
    camera: Camera,
    cloud: CloudView,
}

impl Harness {
    fn new(points: &[[f64; 3]]) -> Result<(Self, common::TestOctree), String> {
        let (info, device, queue) = real_device()?;
        eprintln!("adapter: {info:?}");
        let fixture = point_octree(points);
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
        engine.attach(cloud.key, fixture.octree.clone());
        let harness = Self {
            device,
            queue,
            engine,
            camera: Camera {
                target: DVec3::ZERO,
                yaw: -FRAC_PI_2,
                pitch: FRAC_PI_2,
                distance: 4.0,
                vertical_fov: FRAC_PI_4,
                ortho_height: 4.0,
                projection: Projection::Perspective,
                dolly_below: 0.0,
            },
            cloud,
        };
        Ok((harness, fixture))
    }

    fn frame(&mut self) -> Result<RenderStats, String> {
        self.engine
            .set_view(self.camera.clone(), [SIZE, SIZE], vec![self.cloud.clone()]);
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("cirrus EDL test frame"),
            });
        self.engine
            .prepare_frame(&self.device, &self.queue, &mut encoder);
        self.queue.submit([encoder.finish()]);
        self.engine.after_submit(&self.queue);
        self.device
            .poll(wgpu::PollType::wait_indefinitely())
            .map_err(|error| error.to_string())?;
        Ok(self.engine.stats())
    }

    /// Renders until every point is drawn and all cleanup has completed, then
    /// returns the viewport color target as RGBA8 rows.
    fn render(&mut self, points: u64) -> Result<(RenderStats, Vec<u8>), String> {
        let deadline = Instant::now() + Duration::from_secs(3);
        let stats = loop {
            let stats = self.frame()?;
            if stats.visible_points == points
                && stats.pending_loads == 0
                && stats.pending_uploads == 0
            {
                break stats;
            }
            if Instant::now() >= deadline {
                return Err(format!("engine did not settle: {stats:?}"));
            }
            std::thread::sleep(Duration::from_millis(2));
        };
        let texture = self.engine.color_view().ok_or("no color target")?.texture();
        let readback = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("cirrus EDL test readback"),
            size: u64::from(SIZE * SIZE * 4),
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("cirrus EDL test readback"),
            });
        encoder.copy_texture_to_buffer(
            texture.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &readback,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(SIZE * 4),
                    rows_per_image: Some(SIZE),
                },
            },
            texture.size(),
        );
        self.queue.submit([encoder.finish()]);
        readback.slice(..).map_async(wgpu::MapMode::Read, |_| {});
        self.device
            .poll(wgpu::PollType::wait_indefinitely())
            .map_err(|error| error.to_string())?;
        let pixels = readback.slice(..).get_mapped_range().to_vec();
        Ok((stats, pixels))
    }
}

fn red(pixels: &[u8], x: u32, y: u32) -> u8 {
    pixels[((y * SIZE + x) * 4) as usize]
}

#[test]
#[ignore = "requires a real graphics adapter"]
fn real_adapter_edl_darkens_depth_edges_but_not_flat_interiors() -> Result<(), String> {
    let points = two_depth_points();
    let (mut harness, _fixture) = Harness::new(&points)?;
    let count = points.len() as u64;
    for projection in [Projection::Perspective, Projection::Orthographic] {
        harness.camera.projection = projection;
        harness.engine.set_edl(EdlSettings {
            enabled: false,
            ..EdlSettings::default()
        })?;
        let (_, plain) = harness.render(count)?;
        harness.engine.set_edl(EdlSettings::default())?;
        let (_, shaded) = harness.render(count)?;

        let white = red(&plain, CENTER, CENTER);
        assert!(white > 200, "{projection:?}: near square is lit: {white}");
        assert_eq!(
            red(&shaded, CENTER, CENTER),
            white,
            "{projection:?}: flat near interior is unshaded"
        );
        assert_eq!(
            [
                red(&plain, CENTER - 12, CENTER),
                red(&shaded, CENTER - 12, CENTER)
            ],
            [white; 2],
            "{projection:?}: flat far interior is lit and unshaded"
        );
        let row = (0..SIZE)
            .filter(|x| red(&plain, *x, CENTER) == white)
            .map(|x| (red(&shaded, x, CENTER), x))
            .collect::<Vec<_>>();
        let (darkest, x) = row.iter().min().copied().unwrap();
        assert!(
            darkest < white / 2,
            "{projection:?}: depth edge is darkened: {row:?}"
        );
        assert!(
            (CENTER - 12..=CENTER + 12).contains(&x) && x.abs_diff(CENTER) > 2,
            "{projection:?}: darkening sits at the near square's outline, x = {x}"
        );
        // Background just left of the cloud's silhouette versus a far corner.
        let outline = (0..SIZE)
            .find(|x| red(&plain, *x, CENTER) == white)
            .unwrap()
            - 1;
        let background = red(&plain, 0, 0);
        assert_eq!(
            [red(&plain, outline, CENTER), red(&shaded, 0, 0)],
            [background; 2],
            "{projection:?}: EDL off and lone background are unchanged"
        );
        assert!(
            red(&shaded, outline, CENTER) < background,
            "{projection:?}: background bordering points is outlined"
        );
    }
    Ok(())
}

#[test]
#[ignore = "requires a real graphics adapter"]
fn real_adapter_edl_off_reproduces_plain_render_and_budget_tracks_target() -> Result<(), String> {
    let points = two_depth_points();
    let (mut harness, _fixture) = Harness::new(&points)?;
    let count = points.len() as u64;
    let pixels = u64::from(SIZE * SIZE);
    let off = EdlSettings {
        enabled: false,
        ..EdlSettings::default()
    };

    harness.engine.set_edl(off)?;
    let (stats, plain) = harness.render(count)?;
    assert_eq!(stats.viewport_bytes, pixels * 8);
    harness.engine.set_edl(EdlSettings::default())?;
    let (stats, shaded) = harness.render(count)?;
    assert_eq!(
        stats.viewport_bytes,
        pixels * 12 + 16,
        "EDL input target and uniforms count like the viewport targets"
    );
    assert_ne!(plain, shaded);
    harness.engine.set_edl(off)?;
    let (stats, replain) = harness.render(count)?;
    assert_eq!(stats.viewport_bytes, pixels * 8);
    assert!(
        plain == replain,
        "EDL off is byte-identical to the plain render"
    );

    assert!(harness
        .engine
        .set_edl(EdlSettings {
            strength: f32::NAN,
            ..EdlSettings::default()
        })
        .is_err());
    let (_, rejected) = harness.render(count)?;
    assert!(plain == rejected, "invalid settings keep the previous ones");
    Ok(())
}
