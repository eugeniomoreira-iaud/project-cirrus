//! Offscreen quality and speed metrics on a real octree.
//!
//! `NEBULA_VISUAL_OCTREE=<dir.octree> cargo test -p nebula-render --release \
//!   --test visual_metrics -- --ignored --nocapture`
//!
//! Writes PNG captures and `visual_metrics.json` to `NEBULA_VISUAL_OUT`
//! (default `target/perf-report`). Numbers are wall time on the UI-thread
//! path: prepare, submit and a blocking wait for the GPU.

mod common;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use glam::DVec3;
use nebula_core::{Aabb, Octree};
use nebula_render::{
    Camera, CloudKey, CloudView, ColorMode, RenderLimits, RenderStats, Transform, ViewerEngine,
};
use serde_json::{json, Value};

const VIEWPORT: [u32; 2] = [1280, 720];
const BUDGET: u64 = 2_000_000;
const CAPS: [u64; 7] = [
    20_000, 62_500, 125_000, 250_000, 500_000, 1_000_000, 2_000_000,
];

struct Rig {
    device: wgpu::Device,
    queue: wgpu::Queue,
    engine: ViewerEngine,
    camera: Camera,
    view: CloudView,
}

impl Rig {
    fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        octree: &Arc<Octree>,
        adaptive: bool,
        zoom: f64,
    ) -> Self {
        let mut engine = ViewerEngine::new(
            device,
            queue,
            wgpu::TextureFormat::Rgba8UnormSrgb,
            RenderLimits {
                point_budget: BUDGET,
                ..RenderLimits::default()
            },
        );
        engine.set_adaptive_points(adaptive);
        let key = CloudKey {
            id: 1,
            generation: 1,
        };
        engine.attach(key, Arc::clone(octree));
        let bounds = &octree.metadata().bounding_box;
        let mut camera = Camera::fit(
            Aabb::new(bounds.min, bounds.max),
            f64::from(VIEWPORT[0]) / f64::from(VIEWPORT[1]),
        );
        camera.distance *= zoom;
        camera.ortho_height *= zoom;
        let view = CloudView {
            scene_clip: None,
            section_clip: None,
            section_dim: false,
            key,
            visible: true,
            transform: Transform::identity(DVec3::ZERO),
            clip: None,
            color: ColorMode::Rgb,
            point_size: 2.0,
            fade: 1.0,
            color_from: None,
            pane: None,
        };
        Self {
            device: device.clone(),
            queue: queue.clone(),
            engine,
            camera,
            view,
        }
    }

    fn frame(&mut self) -> (f64, RenderStats) {
        let start = Instant::now();
        self.engine
            .set_view(self.camera.clone(), VIEWPORT, vec![self.view.clone()]);
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor { label: None });
        self.engine
            .prepare_frame(&self.device, &self.queue, &mut encoder);
        self.queue.submit([encoder.finish()]);
        self.engine.after_submit(&self.queue);
        let _ = self.device.poll(wgpu::PollType::wait_indefinitely());
        (millis(start.elapsed()), self.engine.stats())
    }

    fn settle(&mut self, limit: Duration) -> Duration {
        let start = Instant::now();
        let mut stable = 0;
        let mut last = 0;
        while start.elapsed() < limit {
            let (_, stats) = self.frame();
            let idle = stats.pending_loads == 0 && stats.pending_uploads == 0;
            stable = if idle && stats.drawn_points == last {
                stable + 1
            } else {
                0
            };
            last = stats.drawn_points;
            if stable >= 5 {
                break;
            }
        }
        start.elapsed()
    }

    /// Saves the viewport as PNG and returns the share of non-background pixels.
    fn capture(&self, path: &Path) -> f64 {
        let texture = self.engine.color_texture().expect("viewport target");
        let [width, height] = VIEWPORT;
        let row = (width * 4).div_ceil(256) * 256;
        let buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: u64::from(row * height),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor { label: None });
        encoder.copy_texture_to_buffer(
            texture.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(row),
                    rows_per_image: Some(height),
                },
            },
            wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
        );
        self.queue.submit([encoder.finish()]);
        buffer.slice(..).map_async(wgpu::MapMode::Read, |_| {});
        let _ = self.device.poll(wgpu::PollType::wait_indefinitely());
        let mapped = buffer.slice(..).get_mapped_range();
        let mut pixels = Vec::with_capacity((width * height * 4) as usize);
        for y in 0..height {
            let start = (y * row) as usize;
            pixels.extend_from_slice(&mapped[start..start + (width * 4) as usize]);
        }
        drop(mapped);
        buffer.unmap();
        let background = [pixels[0], pixels[1], pixels[2]];
        let covered = pixels
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|pixel| pixel[..3] != background)
            .count();
        let file = std::fs::File::create(path).unwrap();
        let mut encoder = png::Encoder::new(std::io::BufWriter::new(file), width, height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        encoder
            .write_header()
            .unwrap()
            .write_image_data(&pixels)
            .unwrap();
        covered as f64 / f64::from(width * height)
    }
}

fn millis(duration: Duration) -> f64 {
    duration.as_secs_f64() * 1000.0
}

fn percentile(values: &[f64], pct: usize) -> f64 {
    let mut sorted = values.to_vec();
    sorted.sort_by(f64::total_cmp);
    sorted[((sorted.len() * pct).div_ceil(100)).saturating_sub(1)]
}

/// Progressive load from a cold engine: captures at fixed times.
fn load_run(rig: &mut Rig, out: &Path, label: &str) -> Value {
    let marks = [0.5, 1.0, 2.0, 4.0, 8.0];
    let start = Instant::now();
    let mut next = 0;
    let mut frames = Vec::new();
    let mut captures = Vec::new();
    let mut first_draw = None;
    let mut stable = 0;
    let mut last = 0;
    while start.elapsed() < Duration::from_secs(60) {
        let (ms, stats) = rig.frame();
        let t = start.elapsed().as_secs_f64();
        if first_draw.is_none() && stats.drawn_points > 0 {
            first_draw = Some(t);
        }
        frames.push(json!({ "t": t, "frame_ms": ms, "drawn": stats.drawn_points,
            "pending_loads": stats.pending_loads, "pending_uploads": stats.pending_uploads }));
        if next < marks.len() && t >= marks[next] {
            let path = out.join(format!("{label}_load_{:04.1}s.png", marks[next]));
            let coverage = rig.capture(&path);
            captures.push(
                json!({ "t": t, "drawn": stats.drawn_points, "coverage": coverage,
                "file": path.file_name().unwrap().to_string_lossy() }),
            );
            next += 1;
        }
        let idle = stats.pending_loads == 0 && stats.pending_uploads == 0;
        stable = if idle && stats.drawn_points == last {
            stable + 1
        } else {
            0
        };
        last = stats.drawn_points;
        if stable >= 5 && next >= 3 {
            break;
        }
    }
    let path = out.join(format!("{label}_load_final.png"));
    let coverage = rig.capture(&path);
    let ms = frames
        .iter()
        .map(|f| f["frame_ms"].as_f64().unwrap())
        .collect::<Vec<_>>();
    json!({
        "first_draw_s": first_draw,
        "settled_s": start.elapsed().as_secs_f64(),
        "final_drawn": last,
        "final_coverage": coverage,
        "frame_ms_p50": percentile(&ms, 50),
        "frame_ms_p95": percentile(&ms, 95),
        "captures": captures,
        "frames": frames,
    })
}

/// Frame cost against points drawn, on a settled view.
fn cost_sweep(rig: &mut Rig, out: &Path, label: &str) -> Value {
    let mut rows = Vec::new();
    for cap in CAPS {
        rig.engine.set_draw_cap(cap);
        rig.frame();
        let ms = (0..8).map(|_| rig.frame().0).collect::<Vec<_>>();
        let drawn = rig.engine.stats().drawn_points;
        let path = out.join(format!("{label}_cap_{cap}.png"));
        let coverage = rig.capture(&path);
        rows.push(
            json!({ "cap": cap, "drawn": drawn, "frame_ms_p50": percentile(&ms, 50),
            "coverage": coverage }),
        );
    }
    rig.engine.set_draw_cap(u64::MAX);
    Value::Array(rows)
}

/// A full turn in 90 frames with a draw cap, then the time to refine at rest.
fn orbit(rig: &mut Rig, cap: u64) -> Value {
    rig.engine.set_draw_cap(cap);
    let start_yaw = rig.camera.yaw;
    let mut ms = Vec::new();
    let mut reloads = 0;
    let begin = Instant::now();
    for step in 1..=90 {
        rig.camera.yaw = start_yaw + std::f64::consts::TAU * f64::from(step) / 90.0;
        let (frame_ms, stats) = rig.frame();
        ms.push(frame_ms);
        reloads += u64::from(stats.pending_loads);
    }
    let orbit_s = begin.elapsed().as_secs_f64();
    rig.engine.set_draw_cap(u64::MAX);
    let refine = rig.settle(Duration::from_secs(30));
    json!({
        "cap": cap,
        "orbit_s": orbit_s,
        "fps": 90.0 / orbit_s,
        "frame_ms_p50": percentile(&ms, 50),
        "frame_ms_p95": percentile(&ms, 95),
        "frame_ms_max": percentile(&ms, 100),
        "pending_load_frames_sum": reloads,
        "refine_after_stop_s": refine.as_secs_f64(),
    })
}

#[test]
#[ignore = "requires a real graphics adapter and NEBULA_VISUAL_OCTREE"]
fn visual_metrics() -> Result<(), String> {
    let Ok(octree_path) = std::env::var("NEBULA_VISUAL_OCTREE") else {
        eprintln!("NEBULA_VISUAL_OCTREE not set; skipping");
        return Ok(());
    };
    let out = PathBuf::from(
        std::env::var("NEBULA_VISUAL_OUT").unwrap_or_else(|_| "../../target/perf-report".into()),
    );
    std::fs::create_dir_all(&out).map_err(|e| e.to_string())?;
    let (info, device, queue) = common::real_device()?;
    let octree = Arc::new(Octree::open(Path::new(&octree_path)).map_err(|e| e.to_string())?);

    let mut report = json!({
        "adapter": format!("{} ({:?}, {:?})", info.name, info.backend, info.device_type),
        "octree": octree_path,
        "octree_points": octree.metadata().points,
        "viewport": VIEWPORT,
        "budget": BUDGET,
    });
    for (view, zoom) in [("overview", 1.0), ("close", 0.2)] {
        for (mode, adaptive) in [("fixed", false), ("adaptive", true)] {
            let label = format!("{view}_{mode}");
            let mut rig = Rig::new(&device, &queue, &octree, adaptive, zoom);
            let load = load_run(&mut rig, &out, &label);
            let sweep = cost_sweep(&mut rig, &out, &label);
            let orbits = if view == "overview" {
                [20_000, 62_500, 250_000, BUDGET]
                    .map(|cap| orbit(&mut rig, cap))
                    .to_vec()
            } else {
                Vec::new()
            };
            if view == "overview" && !adaptive {
                // Eye-dome lighting's share of the frame.
                rig.engine
                    .set_edl(nebula_render::EdlSettings {
                        enabled: false,
                        ..Default::default()
                    })
                    .unwrap();
                report["edl_off_sweep"] = cost_sweep(&mut rig, &out, "edl_off");
            }
            eprintln!("{label}: load {:.1} s done", load["settled_s"]);
            report[label] = json!({ "load": load, "cost_sweep": sweep, "orbit": orbits });
        }
    }
    std::fs::write(
        out.join("visual_metrics.json"),
        serde_json::to_string_pretty(&report).unwrap(),
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}
