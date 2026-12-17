mod common;

use std::sync::Arc;
use std::time::{Duration, Instant};

use std::f64::consts::{FRAC_PI_2, FRAC_PI_4};

use cirrus_core::Aabb;
use cirrus_render::quality::{
    JobStep, Look, LookMode, RenderedImage, StillJob, StillSettings, ToneMap,
};
use cirrus_render::{
    Camera, ClassStyle, ClipBox, CloudView, ColorMode, Projection, RenderLimits, SelectionStatus,
    ViewerEngine,
};
use glam::DVec3;

use common::{
    classified_octree, normal_octree, normals_octree, point_octree, real_device, test_octree, view,
    TestOctree,
};

fn frame(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    engine: &mut ViewerEngine,
) -> Result<(), String> {
    let mut encoder =
        device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: None });
    engine.prepare_frame(device, queue, &mut encoder);
    queue.submit([encoder.finish()]);
    engine.after_submit(queue);
    device
        .poll(wgpu::PollType::wait_indefinitely())
        .map_err(|error| error.to_string())?;
    Ok(())
}

/// Runs frames until the selection is no longer loading.
fn settle(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    engine: &mut ViewerEngine,
) -> Result<SelectionStatus, String> {
    for _ in 0..600 {
        frame(device, queue, engine)?;
        let status = engine.selection_status();
        if status != SelectionStatus::Loading {
            return Ok(status);
        }
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    Ok(SelectionStatus::Loading)
}

fn settle_fixture(limits: RenderLimits) -> Result<(SelectionStatus, u64), String> {
    let (_, device, queue) = real_device()?;
    let fixture = test_octree(1000, &[1000, 1000]);
    let mut engine =
        ViewerEngine::new(&device, &queue, wgpu::TextureFormat::Bgra8UnormSrgb, limits);
    engine.attach(view(1).key, Arc::clone(&fixture.octree));
    engine.set_view(
        Camera::fit(Aabb::new([-1.0; 3], [1.0; 3]), 1.0),
        [64, 64],
        vec![view(1)],
    );
    let status = settle(&device, &queue, &mut engine)?;
    Ok((status, engine.stats().visible_points))
}

#[test]
#[ignore = "requires a real graphics adapter"]
fn real_adapter_selection_completes_on_a_small_octree() -> Result<(), String> {
    let (status, points) = settle_fixture(RenderLimits::default())?;
    assert_eq!(status, SelectionStatus::Complete);
    assert_eq!(points, 3000);
    Ok(())
}

#[test]
#[ignore = "requires a real graphics adapter"]
fn real_adapter_reports_budget_limited_instead_of_hanging() -> Result<(), String> {
    let (status, _) = settle_fixture(RenderLimits {
        gpu_bytes: 1000 * 40 + 64 * 1024,
        ..Default::default()
    })?;
    assert_eq!(status, SelectionStatus::BudgetLimited);
    Ok(())
}

const SHADOW_MAP: u32 = 2048;
const COLOUR: [f32; 3] = [0.5, 0.25, 0.75];
const BACKGROUND: [f32; 3] = [0.2, 0.4, 0.6];

fn decode(value: f64) -> f64 {
    if value <= 0.04045 {
        value / 12.92
    } else {
        ((value + 0.055) / 1.055).powf(2.4)
    }
}

fn encode(value: f64) -> f64 {
    let value = value.clamp(0.0, 1.0);
    if value <= 0.0031308 {
        value * 12.92
    } else {
        1.055 * value.powf(1.0 / 2.4) - 0.055
    }
}

fn byte(value: f64) -> i32 {
    (value * 255.0).round() as i32
}

fn pixel(image: &RenderedImage, x: u32, y: u32) -> [u8; 4] {
    let start = ((y * image.size[0] + x) * 4) as usize;
    image.rgba[start..start + 4].try_into().unwrap()
}

fn assert_near(actual: [u8; 4], expected: [f64; 3], tolerance: i32) {
    for channel in 0..3 {
        let difference = (i32::from(actual[channel]) - byte(expected[channel])).abs();
        assert!(
            difference <= tolerance,
            "{actual:?} vs {expected:?} (channel {channel})"
        );
    }
}

/// A dense grid at z = 0 covering a top-down view.
fn grid() -> Vec<[f64; 3]> {
    (-100..=100)
        .flat_map(|x| (-100..=100).map(move |y| [f64::from(x) * 0.02, f64::from(y) * 0.02, 0.0]))
        .collect()
}

struct Job {
    device: wgpu::Device,
    queue: wgpu::Queue,
    engine: ViewerEngine,
    camera: Camera,
    size: [u32; 2],
    _fixture: TestOctree,
}

impl Job {
    fn new(points: &[[f64; 3]], size: [u32; 2]) -> Result<Self, String> {
        Self::coloured(points, size, COLOUR)
    }

    fn coloured(points: &[[f64; 3]], size: [u32; 2], colour: [f32; 3]) -> Result<Self, String> {
        Self::with_fixture(point_octree(points), size, colour)
    }

    fn with_fixture(fixture: TestOctree, size: [u32; 2], colour: [f32; 3]) -> Result<Self, String> {
        let (_, device, queue) = real_device()?;
        let mut engine = ViewerEngine::new(
            &device,
            &queue,
            wgpu::TextureFormat::Bgra8UnormSrgb,
            RenderLimits::default(),
        );
        let cloud = CloudView {
            color: ColorMode::Uniform(colour),
            ..view(1)
        };
        engine.attach(cloud.key, Arc::clone(&fixture.octree));
        let camera = Camera {
            target: DVec3::ZERO,
            yaw: -FRAC_PI_2,
            pitch: FRAC_PI_2,
            distance: 4.0,
            vertical_fov: FRAC_PI_4,
            ortho_height: 4.0,
            projection: Projection::Perspective,
            dolly_below: 0.0,
        };
        engine.set_view(camera.clone(), size, vec![cloud]);
        assert_eq!(
            settle(&device, &queue, &mut engine)?,
            SelectionStatus::Complete
        );
        Ok(Self {
            device,
            queue,
            engine,
            camera,
            size,
            _fixture: fixture,
        })
    }

    /// Replaces the cloud's view, keeping the camera.
    fn set(&mut self, cloud: CloudView) -> Result<(), String> {
        self.engine
            .set_view(self.camera.clone(), self.size, vec![cloud]);
        frame(&self.device, &self.queue, &mut self.engine)
    }

    fn sample(&mut self, look: &Look, index: u32, accumulated: u32) -> Result<(), String> {
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor { label: None });
        self.engine.render_sample(
            &self.device,
            &self.queue,
            &mut encoder,
            look,
            SHADOW_MAP,
            index,
            accumulated,
        )?;
        self.queue.submit([encoder.finish()]);
        Ok(())
    }

    fn still(
        &mut self,
        look: &Look,
        samples: u32,
        transparent: bool,
    ) -> Result<RenderedImage, String> {
        for index in 0..samples {
            self.sample(look, index, index)?;
        }
        self.engine
            .finish_image(&self.device, &self.queue, transparent)
    }

    fn one(&mut self, look: &Look, index: u32) -> Result<RenderedImage, String> {
        self.sample(look, index, 0)?;
        self.engine.finish_image(&self.device, &self.queue, false)
    }

    /// The live viewport colour target as tight RGBA8 rows (64 px wide).
    fn live(&mut self) -> Result<Vec<u8>, String> {
        frame(&self.device, &self.queue, &mut self.engine)?;
        let texture = self.engine.color_texture().ok_or("no colour target")?;
        let size = texture.size();
        let readback = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: u64::from(size.width * size.height * 4),
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor { label: None });
        encoder.copy_texture_to_buffer(
            texture.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &readback,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(size.width * 4),
                    rows_per_image: Some(size.height),
                },
            },
            size,
        );
        self.queue.submit([encoder.finish()]);
        readback.slice(..).map_async(wgpu::MapMode::Read, |_| {});
        self.device
            .poll(wgpu::PollType::wait_indefinitely())
            .map_err(|error| error.to_string())?;
        let pixels = readback.slice(..).get_mapped_range().to_vec();
        Ok(pixels)
    }
}

fn flat(look: Look) -> Look {
    Look {
        edl_strength: 0.0,
        point_size: 4.0,
        background: BACKGROUND,
        ..look
    }
}

#[test]
#[ignore = "requires a real graphics adapter"]
fn real_adapter_flat_solid_keeps_point_colour() -> Result<(), String> {
    let mut job = Job::new(&grid(), [64, 64])?;
    let image = job.still(&flat(Look::default()), 1, false)?;
    assert_near(pixel(&image, 32, 32), COLOUR.map(f64::from), 1);

    let image = job.still(
        &flat(Look {
            exposure: 1.0,
            ..Look::default()
        }),
        1,
        false,
    )?;
    let centre = pixel(&image, 32, 32);
    for channel in 0..3 {
        let actual = decode(f64::from(centre[channel]) / 255.0);
        let expected = (2.0 * decode(f64::from(COLOUR[channel]))).min(1.0);
        assert!(
            (actual - expected).abs() <= 2.0 / 255.0,
            "channel {channel}: {actual} vs {expected}"
        );
    }
    Ok(())
}

#[test]
#[ignore = "requires a real graphics adapter"]
fn real_adapter_background_is_not_tone_mapped() -> Result<(), String> {
    let mut job = Job::new(&[[0.0; 3]], [64, 64])?;
    let look = Look {
        tone_map: ToneMap::Filmic,
        exposure: 2.0,
        background: BACKGROUND,
        ..Look::default()
    };
    let image = job.still(&look, 1, false)?;
    assert_near(
        pixel(&image, 0, 0),
        BACKGROUND.map(|c| encode(f64::from(c))),
        1,
    );
    Ok(())
}

#[test]
#[ignore = "requires a real graphics adapter"]
fn real_adapter_accumulation_equals_mean_of_single_samples() -> Result<(), String> {
    let points = (-3..=3)
        .flat_map(|x| {
            (-3..=3).map(move |y| [f64::from(x) * 0.3, f64::from(y) * 0.3, f64::from(x) * 0.1])
        })
        .collect::<Vec<_>>();
    let mut job = Job::new(&points, [64, 64])?;
    let look = Look {
        point_size: 3.0,
        background: BACKGROUND,
        ..Look::default()
    };
    let accumulated = job.still(&look, 4, false)?;
    let singles = (0..4)
        .map(|index| job.one(&look, index))
        .collect::<Result<Vec<_>, _>>()?;
    for (i, actual) in accumulated.rgba.iter().enumerate() {
        let mean = singles
            .iter()
            .map(|image| decode(f64::from(image.rgba[i]) / 255.0))
            .sum::<f64>()
            / 4.0;
        let expected = if i % 4 == 3 { 255 } else { byte(encode(mean)) };
        assert!(
            (i32::from(*actual) - expected).abs() <= 2,
            "byte {i}: {actual} vs {expected}"
        );
    }
    Ok(())
}

#[test]
#[ignore = "requires a real graphics adapter"]
fn real_adapter_transparent_alpha_is_coverage() -> Result<(), String> {
    let mut job = Job::new(&[[0.0; 3]], [64, 64])?;
    let look = flat(Look::default());
    let image = job.still(&look, 1, true)?;
    assert_eq!(pixel(&image, 0, 0)[3], 0);
    assert_eq!(pixel(&image, 32, 32)[3], 255);
    let image = job.still(&look, 1, false)?;
    assert_eq!(pixel(&image, 0, 0)[3], 255);
    Ok(())
}

#[test]
#[ignore = "requires a real graphics adapter"]
fn real_adapter_readback_unpads_odd_widths() -> Result<(), String> {
    let mut job = Job::new(&[[0.0; 3]], [1001, 7])?;
    let image = job.still(&flat(Look::default()), 1, false)?;
    assert_eq!(image.size, [1001, 7]);
    assert_eq!(image.rgba.len(), 1001 * 7 * 4);
    // A skewed readback would move the centre point off its pixel.
    assert_near(pixel(&image, 500, 3), COLOUR.map(f64::from), 2);
    assert_near(
        pixel(&image, 1000, 0),
        BACKGROUND.map(|c| encode(f64::from(c))),
        1,
    );
    Ok(())
}

#[test]
#[ignore = "requires a real graphics adapter"]
fn real_adapter_live_frame_unchanged_after_release() -> Result<(), String> {
    let mut job = Job::new(&grid(), [64, 64])?;
    let before = job.live()?;
    job.still(&Look::default(), 2, false)?;
    job.engine.release_quality();
    assert_eq!(job.live()?, before);
    Ok(())
}

#[test]
#[ignore = "requires a real graphics adapter"]
fn real_adapter_edl_keeps_an_isolated_point_colour() -> Result<(), String> {
    let mut job = Job::new(&[[0.0; 3]], [64, 64])?;
    let look = Look {
        point_size: 4.0,
        ..Look::default()
    };
    assert_eq!(look.edl_strength, 1.0);
    let image = job.still(&look, 1, false)?;
    assert_near(pixel(&image, 32, 32), COLOUR.map(f64::from), 2);
    Ok(())
}

const WHITE: [f32; 3] = [1.0; 3];

/// A square grid at height `z`, `half` metres either side of the origin.
fn square(half: f64, spacing: f64, z: f64) -> Vec<[f64; 3]> {
    let steps = (half / spacing).round() as i32;
    (-steps..=steps)
        .flat_map(|x| {
            (-steps..=steps).map(move |y| [f64::from(x) * spacing, f64::from(y) * spacing, z])
        })
        .collect()
}

fn luminance(pixel: [u8; 4]) -> f64 {
    let [r, g, b, _] = pixel.map(|c| decode(f64::from(c) / 255.0));
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

#[test]
#[ignore = "requires a real graphics adapter"]
fn real_adapter_see_through_brightens_with_overlap() -> Result<(), String> {
    let look = Look {
        mode: LookMode::SeeThrough,
        opacity: 0.1,
        density: 1.0,
        point_size: 1.0,
        ..Look::default()
    };
    let one = square(1.0, 0.02, 0.0);
    let two = [one.clone(), square(1.0, 0.02, -0.1)].concat();
    let single = Job::coloured(&one, [64, 64], WHITE)?.still(&look, 16, false)?;
    let double = Job::coloured(&two, [64, 64], WHITE)?.still(&look, 16, false)?;
    let (a, b) = (
        luminance(pixel(&single, 32, 32)),
        luminance(pixel(&double, 32, 32)),
    );
    assert!(a > 0.0 && a < b && b < 1.0, "one grid {a}, two grids {b}");
    assert_eq!(pixel(&double, 2, 2), [0, 0, 0, 255]);
    Ok(())
}

#[test]
#[ignore = "requires a real graphics adapter"]
fn real_adapter_edges_skip_small_holes_and_draw_silhouettes() -> Result<(), String> {
    let points = square(1.0, 0.05, 0.0)
        .into_iter()
        .enumerate()
        .filter(|(i, _)| i % 7 != 3)
        .map(|(_, point)| point)
        .collect::<Vec<_>>();
    let mut job = Job::coloured(&points, [128, 128], WHITE)?;
    let look = Look {
        point_size: 4.0,
        edl_strength: 0.0,
        edge_strength: 1.0,
        edge_colour: [1.0, 0.0, 0.0],
        ..Look::default()
    };
    let image = job.still(&look, 4, false)?;
    let red = |x, y| {
        let [r, g, b, _] = pixel(&image, x, y);
        r >= 128 && g < 128 && b < 128
    };
    let lit = |x, y| pixel(&image, x, y) != [0, 0, 0, 255];
    let left = (0..128).find(|x| lit(*x, 64)).ok_or("empty row")?;
    let right = (0..128).rev().find(|x| lit(*x, 64)).ok_or("empty row")?;
    let top = (0..128).find(|y| lit(64, *y)).ok_or("empty column")?;
    let bottom = (0..128).rev().find(|y| lit(64, *y)).ok_or("empty column")?;
    for (x, y) in [(left, 64), (right, 64), (64, top), (64, bottom)] {
        assert!(
            red(x, y),
            "border pixel {x},{y} is {:?}",
            pixel(&image, x, y)
        );
    }
    for y in top + 5..bottom - 4 {
        for x in left + 5..right - 4 {
            assert!(!red(x, y), "inner pixel {x},{y} is red");
        }
    }
    Ok(())
}

#[test]
#[ignore = "requires a real graphics adapter"]
fn real_adapter_depth_of_field_blurs_off_focus_only() -> Result<(), String> {
    // The camera is 4 m above the origin: near quad in focus, far quad at 8 m.
    let near = square(0.3, 0.01, 0.0)
        .into_iter()
        .map(|[x, y, z]| [x - 0.7, y, z]);
    let far = square(0.6, 0.02, -4.0)
        .into_iter()
        .map(|[x, y, z]| [x + 1.4, y, z]);
    let points = near.chain(far).collect::<Vec<_>>();
    let mut job = Job::coloured(&points, [128, 128], WHITE)?;
    let look = Look {
        point_size: 2.0,
        edl_strength: 0.0,
        ..Look::default()
    };
    let sharp = job.still(&look, 32, false)?;
    let blurred = job.still(
        &Look {
            aperture: 0.2,
            ..look
        },
        32,
        false,
    )?;
    let difference =
        |x| i32::from(pixel(&sharp, x, 64)[0]).abs_diff(i32::from(pixel(&blurred, x, 64)[0]));
    let focused = (0..64).map(difference).max().unwrap_or(0);
    let off = (64..128).map(difference).max().unwrap_or(0);
    assert!(focused <= 10, "focused quad changed by {focused}");
    assert!(off > 30, "far quad changed by only {off}");
    Ok(())
}

struct Still {
    device: wgpu::Device,
    queue: wgpu::Queue,
    engine: ViewerEngine,
    _fixture: TestOctree,
}

impl Still {
    fn new(limits: RenderLimits) -> Result<Self, String> {
        let (_, device, queue) = real_device()?;
        let fixture = test_octree(1000, &[1000, 1000]);
        let mut engine =
            ViewerEngine::new(&device, &queue, wgpu::TextureFormat::Bgra8UnormSrgb, limits);
        engine.attach(view(1).key, Arc::clone(&fixture.octree));
        Ok(Self {
            device,
            queue,
            engine,
            _fixture: fixture,
        })
    }

    fn job(&self, visible: bool, samples: u32) -> Result<StillJob, String> {
        StillJob::new(
            Camera::fit(Aabb::new([-1.0; 3], [1.0; 3]), 1.0),
            vec![CloudView { visible, ..view(1) }],
            Look {
                background: BACKGROUND,
                ..Look::default()
            },
            StillSettings {
                size: [320, 200],
                samples,
                detail: 2,
                point_budget: 1_000_000,
                load_timeout: Duration::from_secs(60),
                transparent: false,
                shadow_map: SHADOW_MAP,
            },
            self.device.limits().max_texture_dimension_2d,
        )
    }

    /// Steps `job` up to `max` times. Returns the step count and the image
    /// if done; quality targets must be released once done.
    fn run(
        &mut self,
        job: &mut StillJob,
        max: u32,
    ) -> Result<(u32, Option<RenderedImage>), String> {
        for count in 1..=max {
            match job.step(&mut self.engine, &self.device, &self.queue, Instant::now())? {
                JobStep::Loading => {}
                JobStep::Sampled(_) => {
                    assert_ne!(
                        self.engine.selection_status(),
                        SelectionStatus::Loading,
                        "sampled before the selection completed"
                    );
                    assert!(self.engine.quality_resident());
                }
                JobStep::Done(image) => {
                    assert!(!self.engine.quality_resident(), "quality not released");
                    return Ok((count, Some(image)));
                }
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        Ok((max, None))
    }
}

#[test]
#[ignore = "requires a real graphics adapter"]
fn real_adapter_still_job_waits_then_samples() -> Result<(), String> {
    let mut still = Still::new(RenderLimits::default())?;
    let mut job = still.job(true, 8)?;
    let (_, image) = still.run(&mut job, 2000)?;
    let image = image.ok_or("job did not finish")?;
    assert_eq!(image.size, [320, 200]);
    let report = job.report();
    assert_eq!(report.samples, 8);
    assert!(!report.timed_out && !report.budget_limited);
    Ok(())
}

#[test]
#[ignore = "requires a real graphics adapter"]
fn real_adapter_still_job_finishes_budget_limited() -> Result<(), String> {
    let mut still = Still::new(RenderLimits {
        gpu_bytes: 1000 * 40 + 64 * 1024,
        ..Default::default()
    })?;
    let mut job = still.job(true, 2)?;
    let (_, image) = still.run(&mut job, 1000)?;
    assert!(image.is_some(), "job did not finish");
    assert!(job.report().budget_limited);
    Ok(())
}

#[test]
#[ignore = "requires a real graphics adapter"]
fn real_adapter_still_job_on_hidden_clouds_is_background() -> Result<(), String> {
    let mut still = Still::new(RenderLimits::default())?;
    let mut job = still.job(false, 2)?;
    let (_, image) = still.run(&mut job, 100)?;
    let image = image.ok_or("job did not finish")?;
    for y in 0..200 {
        for x in 0..320 {
            assert_near(
                pixel(&image, x, y),
                BACKGROUND.map(|c| encode(f64::from(c))),
                1,
            );
        }
    }
    Ok(())
}

#[test]
#[ignore = "requires a real graphics adapter"]
fn real_adapter_cancel_releases_quality() -> Result<(), String> {
    let mut still = Still::new(RenderLimits::default())?;
    let mut job = still.job(true, 8)?;
    let mut sampled = 0;
    while sampled < 2 {
        match job.step(
            &mut still.engine,
            &still.device,
            &still.queue,
            Instant::now(),
        )? {
            JobStep::Loading => {}
            JobStep::Sampled(_) => sampled += 1,
            JobStep::Done(_) => return Err("finished early".to_owned()),
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    assert!(still.engine.quality_resident());
    job.cancel(&mut still.engine);
    assert!(!still.engine.quality_resident());
    Ok(())
}

/// Copies a 64-px-wide RGBA8 texture back as tight rows.
fn read_texture(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    texture: &wgpu::Texture,
) -> Result<Vec<u8>, String> {
    let size = texture.size();
    let readback = device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: u64::from(size.width * size.height * 4),
        usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let mut encoder =
        device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: None });
    encoder.copy_texture_to_buffer(
        texture.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &readback,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(size.width * 4),
                rows_per_image: Some(size.height),
            },
        },
        size,
    );
    queue.submit([encoder.finish()]);
    readback.slice(..).map_async(wgpu::MapMode::Read, |_| {});
    device
        .poll(wgpu::PollType::wait_indefinitely())
        .map_err(|error| error.to_string())?;
    let pixels = readback.slice(..).get_mapped_range().to_vec();
    Ok(pixels)
}

#[test]
#[ignore = "requires a real graphics adapter"]
fn real_adapter_preview_matches_the_still_finish() -> Result<(), String> {
    let (_, device, queue) = real_device()?;
    let fixture = test_octree(1000, &[1000]);
    let mut engine = ViewerEngine::new(
        &device,
        &queue,
        wgpu::TextureFormat::Bgra8UnormSrgb,
        RenderLimits::default(),
    );
    engine.attach(view(1).key, Arc::clone(&fixture.octree));
    engine.set_view(
        Camera::fit(Aabb::new([-1.0; 3], [1.0; 3]), 1.0),
        [64, 64],
        vec![view(1)],
    );
    assert_eq!(
        settle(&device, &queue, &mut engine)?,
        SelectionStatus::Complete
    );
    let look = Look::default();
    for index in 0..4 {
        let mut encoder =
            device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: None });
        engine.render_sample(
            &device,
            &queue,
            &mut encoder,
            &look,
            SHADOW_MAP,
            index,
            index,
        )?;
        queue.submit([encoder.finish()]);
    }
    let mut encoder =
        device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: None });
    engine.finish_preview(&queue, &mut encoder)?;
    queue.submit([encoder.finish()]);
    let (view, _) = engine.preview_view().ok_or("no preview")?;
    let preview = read_texture(&device, &queue, view.texture())?;
    let still = engine.finish_image(&device, &queue, false)?;
    assert_eq!(preview, still.rgba);

    engine.release_quality();
    assert!(engine.preview_view().is_none());
    Ok(())
}

#[test]
#[ignore = "requires a real graphics adapter"]
fn real_adapter_gbuffer_normal_faces_the_camera() -> Result<(), String> {
    // The camera looks down -z from +z; view-space +z points at it.
    for fixture in [
        normal_octree(&grid(), [0.0, 0.0, -1.0]),
        point_octree(&grid()),
    ] {
        let mut job = Job::with_fixture(fixture, [64, 64], COLOUR)?;
        job.sample(&flat(Look::default()), 0, 0)?;
        let normals = job.engine.gbuffer_normals(&job.device, &job.queue)?;
        let texel = pixel(&normals, 32, 32);
        let decoded = texel.map(|byte| f64::from(byte) / 255.0 * 2.0 - 1.0);
        assert!(decoded[2] > 0.99, "normal {decoded:?}");
        assert!(
            decoded[0].abs() < 0.02 && decoded[1].abs() < 0.02,
            "normal {decoded:?}"
        );
    }
    Ok(())
}

/// Sum of the RGB bytes at `(x, y)`.
fn brightness(image: &RenderedImage, x: u32, y: u32) -> f64 {
    pixel(image, x, y)[..3].iter().map(|c| f64::from(*c)).sum()
}

/// Lit with a sun and sky; Daylight-like.
fn lit(look: Look) -> Look {
    Look {
        lighting: 1.0,
        sun_intensity: 1.6,
        sky_intensity: 0.35,
        shadow_strength: 1.0,
        shadow_softness: 0.0,
        // Shadow texels of 1 cm: 2.5-texel splats cover the 2 cm grid.
        shadow_area: 20.0,
        ..flat(look)
    }
}

#[test]
#[ignore = "requires a real graphics adapter"]
fn real_adapter_lighting_zero_matches_flat() -> Result<(), String> {
    let mut job = Job::with_fixture(normal_octree(&grid(), [0.3, 0.0, 1.0]), [64, 64], COLOUR)?;
    let daylight = Look {
        lighting: 0.0,
        sun_azimuth: 10.0,
        ..lit(Look::default())
    };
    let a = job.still(&daylight, 4, false)?;
    let b = job.still(&flat(Look::default()), 4, false)?;
    assert_eq!(a, b);
    Ok(())
}

#[test]
#[ignore = "requires a real graphics adapter"]
fn real_adapter_sun_lights_faces_by_angle() -> Result<(), String> {
    // Image right is world +x, image up world +y. Both halves lie at z = 0;
    // the left half's normals lean to +x, the right half's to +y.
    let s = std::f32::consts::FRAC_1_SQRT_2;
    let points = grid()
        .into_iter()
        .map(|p| (p, if p[0] < 0.0 { [s, 0.0, s] } else { [0.0, s, s] }))
        .collect::<Vec<_>>();
    let mut job = Job::with_fixture(normals_octree(&points), [64, 64], COLOUR)?;
    let look = Look {
        sun_azimuth: 0.0,
        sun_elevation: 0.0,
        shadow_strength: 0.0,
        ..lit(Look::default())
    };
    let image = job.one(&look, 0)?;
    let (plus_x, plus_y) = (brightness(&image, 16, 32), brightness(&image, 48, 32));
    assert!(plus_x > plus_y * 1.5, "{plus_x} vs {plus_y}");
    Ok(())
}

#[test]
#[ignore = "requires a real graphics adapter"]
fn real_adapter_box_casts_a_shadow() -> Result<(), String> {
    // Ground at z = 0 and a 0.4 m block on it; the sun at azimuth 0 casts
    // the block's shadow towards -x (image left).
    let mut points = grid();
    for x in -10..=10 {
        for y in -10..=10 {
            for z in 1..=20 {
                points.push([
                    f64::from(x) * 0.02,
                    f64::from(y) * 0.02,
                    f64::from(z) * 0.02,
                ]);
            }
        }
    }
    let mut job = Job::with_fixture(normal_octree(&points, [0.0, 0.0, 1.0]), [64, 64], COLOUR)?;
    let look = Look {
        sun_azimuth: 0.0,
        sun_elevation: 35.0,
        ..lit(Look::default())
    };
    // World x = -0.4 and +0.4 on the ground, beside the block.
    let (behind, front) = (24, 40);
    let image = job.one(&look, 0)?;
    let (dark, bright) = (
        brightness(&image, behind, 32),
        brightness(&image, front, 32),
    );
    assert!(dark < bright * 0.7, "{dark} vs {bright}");
    let image = job.one(
        &Look {
            shadow_strength: 0.0,
            ..look
        },
        0,
    )?;
    let (dark, bright) = (
        brightness(&image, behind, 32),
        brightness(&image, front, 32),
    );
    assert!((dark - bright).abs() <= bright * 0.02, "{dark} vs {bright}");
    Ok(())
}

/// Lit by the sky alone, so only occlusion shades a face.
fn sky_only(look: Look) -> Look {
    Look {
        sun_intensity: 0.0,
        sky_intensity: 1.0,
        shadow_strength: 0.0,
        ..lit(look)
    }
}

#[test]
#[ignore = "requires a real graphics adapter"]
fn real_adapter_occlusion_darkens_inner_corners() -> Result<(), String> {
    // Three square faces meet in an inside corner at the origin; the camera
    // on +z looks into it along the corner's diagonal, so every face shows.
    let (a, b) = (1.0 / 6f64.sqrt(), 1.0 / 3f64.sqrt());
    let axes = [
        [2.0 * a, 0.0, b],
        [-a, std::f64::consts::FRAC_1_SQRT_2, b],
        [-a, -std::f64::consts::FRAC_1_SQRT_2, b],
    ];
    let mut points = Vec::new();
    for face in 0..3 {
        let (u, v, normal) = (axes[(face + 1) % 3], axes[(face + 2) % 3], axes[face]);
        let normal = normal.map(|c| c as f32);
        for s in 0..50 {
            for t in 0..50 {
                let (s, t) = (f64::from(s) * 0.02, f64::from(t) * 0.02);
                points.push(([0, 1, 2].map(|i| u[i] * s + v[i] * t), normal));
            }
        }
    }
    let mut job = Job::with_fixture(normals_octree(&points), [64, 64], COLOUR)?;
    // Pixels on the face towards image left: beside the corner and mid-face.
    let (corner, middle) = ((31, 32), (17, 32));
    let look = sky_only(Look::default());
    let image = job.one(&look, 0)?;
    let (dark, open) = (
        brightness(&image, corner.0, corner.1),
        brightness(&image, middle.0, middle.1),
    );
    assert!(dark < open * 0.9, "{dark} vs {open}");
    let image = job.one(
        &Look {
            occlusion_strength: 0.0,
            ..look
        },
        0,
    )?;
    let (dark, open) = (
        brightness(&image, corner.0, corner.1),
        brightness(&image, middle.0, middle.1),
    );
    assert!((dark - open).abs() <= open * 0.02, "{dark} vs {open}");
    Ok(())
}

#[test]
#[ignore = "requires a real graphics adapter"]
fn real_adapter_flat_plane_has_no_occlusion() -> Result<(), String> {
    let mut job = Job::with_fixture(normal_octree(&grid(), [0.0, 0.0, 1.0]), [64, 64], COLOUR)?;
    let look = sky_only(Look::default());
    let occluded = job.one(&look, 0)?;
    let open = job.one(
        &Look {
            occlusion_strength: 0.0,
            ..look
        },
        0,
    )?;
    for (a, b) in occluded.rgba.iter().zip(&open.rgba) {
        assert!(
            (f64::from(*a) - f64::from(*b)).abs() <= f64::from(*b) * 0.02,
            "{a} vs {b}"
        );
    }
    Ok(())
}

/// Points 0.1 apart over [-1.5, 1.5]², about 4 px apart at 128 px: 2 px
/// splats never overlap, so coverage counts drawn points.
fn sparse_plane() -> Vec<[f64; 3]> {
    (-15..=15)
        .flat_map(|x| (-15..=15).map(move |y| [f64::from(x) * 0.1, f64::from(y) * 0.1, 0.0]))
        .collect()
}

fn sparse_look() -> Look {
    Look {
        point_size: 2.0,
        ..flat(Look::default())
    }
}

/// Whether each pixel differs from the background.
fn covered(image: &RenderedImage) -> Vec<bool> {
    let background = BACKGROUND.map(|c| byte(encode(f64::from(c))));
    image
        .rgba
        .as_chunks::<4>()
        .0
        .iter()
        .map(|p| (0..3).any(|c| (i32::from(p[c]) - background[c]).abs() > 1))
        .collect()
}

fn count(mask: &[bool]) -> usize {
    mask.iter().filter(|&&c| c).count()
}

#[test]
#[ignore = "requires a real graphics adapter"]
fn real_adapter_neutral_fades_match_plan_03() -> Result<(), String> {
    let mut job = Job::new(&grid(), [64, 64])?;
    let daylight = Look {
        tone_map: ToneMap::Filmic,
        edl_strength: 0.0,
        lighting: 1.0,
        occlusion_strength: 2.0,
        ..Look::default()
    };
    let before = job.still(&daylight, 2, false)?;
    let styles = vec![
        ClassStyle {
            color: [170; 3],
            visible: true,
            highlight: false,
            fade: 1.0,
        };
        256
    ];
    job.engine.set_class_styles(&styles);
    job.set(CloudView {
        color: ColorMode::Uniform(COLOUR),
        fade: 1.0,
        color_from: None,
        pane: None,
        ..view(1)
    })?;
    let after = job.still(&daylight, 2, false)?;
    assert!(before.rgba == after.rgba);
    Ok(())
}

#[test]
#[ignore = "requires a real graphics adapter"]
fn real_adapter_cloud_fade_dissolves_stably() -> Result<(), String> {
    let mut job = Job::new(&sparse_plane(), [128, 128])?;
    let look = sparse_look();
    let mut at = |fade: f32| -> Result<Vec<bool>, String> {
        job.set(CloudView {
            color: ColorMode::Uniform(COLOUR),
            fade,
            ..view(1)
        })?;
        Ok(covered(&job.still(&look, 1, false)?))
    };
    let full = count(&at(1.0)?);
    let half = at(0.5)?;
    let share = count(&half) as f64 / full as f64;
    assert!(full > 0 && (0.35..=0.65).contains(&share), "{share}");
    assert_eq!(half, at(0.5)?);
    let (low, high) = (at(0.4)?, at(0.6)?);
    assert!(count(&low) < count(&high));
    assert!(low.iter().zip(&high).all(|(&l, &h)| !l || h));
    Ok(())
}

#[test]
#[ignore = "requires a real graphics adapter"]
fn real_adapter_clip_fade_removes_outside_points() -> Result<(), String> {
    let mut job = Job::new(&sparse_plane(), [128, 128])?;
    let look = sparse_look();
    let mut at = |fade: Option<f32>| -> Result<usize, String> {
        let clip = fade.map(|fade| ClipBox {
            fade,
            ..ClipBox::new(Aabb::new([-2.0, -2.0, -1.0], [0.0, 2.0, 1.0]), true)
        });
        job.set(CloudView {
            color: ColorMode::Uniform(COLOUR),
            clip,
            ..view(1)
        })?;
        Ok(count(&covered(&job.still(&look, 1, false)?)))
    };
    let all = at(None)?;
    let (none, half, inside) = (at(Some(0.0))?, at(Some(0.5))?, at(Some(1.0))?);
    assert_eq!(none, all);
    let share = inside as f64 / all as f64;
    assert!((0.4..=0.6).contains(&share), "{share}");
    assert!(inside < half && half < all, "{inside} {half} {all}");
    Ok(())
}

#[test]
#[ignore = "requires a real graphics adapter"]
fn real_adapter_class_fade_and_colour_blend() -> Result<(), String> {
    let points = sparse_plane()
        .into_iter()
        .map(|p| (p, 2))
        .collect::<Vec<_>>();
    let mut job = Job::with_fixture(classified_octree(&points), [128, 128], COLOUR)?;
    let look = sparse_look();
    let mut styles = vec![
        ClassStyle {
            color: [170; 3],
            visible: true,
            highlight: false,
            fade: 1.0,
        };
        256
    ];
    assert!(count(&covered(&job.still(&look, 1, false)?)) > 0);
    styles[2].fade = 0.0;
    job.engine.set_class_styles(&styles);
    frame(&job.device, &job.queue, &mut job.engine)?;
    assert_eq!(count(&covered(&job.still(&look, 1, false)?)), 0);

    let mut job = Job::new(&grid(), [64, 64])?;
    job.set(CloudView {
        color: ColorMode::Uniform([0.0, 0.0, 1.0]),
        color_from: Some((ColorMode::Uniform([1.0, 0.0, 0.0]), 0.5)),
        pane: None,
        ..view(1)
    })?;
    let image = job.still(&flat(Look::default()), 1, false)?;
    assert_near(pixel(&image, 32, 32), [encode(0.5), 0.0, encode(0.5)], 2);
    Ok(())
}
