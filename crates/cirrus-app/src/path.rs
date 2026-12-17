//! Camera path interpolation: the timeline over the saved views and the
//! state of every frame between them.

use cirrus_core::Aabb;
use cirrus_render::quality::Look;
use cirrus_render::{Camera, ClassStyle, ClipBox, CloudView, ColorMode};
use glam::DVec3;

use crate::cloud_tree::FolderId;
use crate::looks::AutoInputs;
use crate::scene::{color_availability, color_supported, Scene};
use crate::views::ViewDto;

/// Shorter than this, two points are the same.
const NEAR: f64 = 1e-9;
/// Chord samples per step for the arc-length table.
const ARC_SAMPLES: usize = 64;

/// Where a time falls on the path.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Moment {
    /// Resting on a view.
    Hold(usize),
    /// Travelling from `views[from]` to `views[from + 1]`; `u` is eased.
    Step { from: usize, u: f64 },
}

/// Key start times, holds and step durations of a list of views.
pub struct Timeline {
    starts: Vec<f64>,
    holds: Vec<f64>,
    /// Seconds travelling into each key; 0 for the first.
    steps: Vec<f64>,
    total: f64,
}

fn seconds(value: f32) -> f64 {
    f64::from(value).max(0.0)
}

impl Timeline {
    pub fn new(views: &[ViewDto]) -> Self {
        let holds: Vec<f64> = views.iter().map(|view| seconds(view.hold_s)).collect();
        let steps: Vec<f64> = views
            .iter()
            .enumerate()
            .map(|(i, view)| if i == 0 { 0.0 } else { seconds(view.step_s) })
            .collect();
        let mut starts = Vec::with_capacity(views.len());
        let mut time = 0.0;
        for (step, hold) in steps.iter().zip(&holds) {
            time += step;
            starts.push(time);
            time += hold;
        }
        Self {
            starts,
            holds,
            steps,
            total: time,
        }
    }

    /// Σ holds + Σ step durations into views 1 and on.
    pub fn total(&self) -> f64 {
        self.total
    }

    pub fn frames(&self, fps: u32) -> u32 {
        (self.total * f64::from(fps) + 1e-9).floor() as u32 + 1
    }

    /// Start of each key's hold.
    pub fn key_times(&self) -> Vec<f64> {
        self.starts.clone()
    }

    /// The held key, or the step `views[from]` → `views[from + 1]` with its
    /// eased progress (R116).
    pub fn at(&self, t: f64) -> Moment {
        let last = self.starts.len().saturating_sub(1);
        for i in 0..self.starts.len() {
            let rest_end = self.starts[i] + self.holds[i];
            if t < rest_end {
                return Moment::Hold(i);
            }
            if i < last && t < rest_end + self.steps[i + 1] {
                let stop_start = i == 0 || self.holds[i] > 0.0;
                let stop_end = i + 1 == last || self.holds[i + 1] > 0.0;
                let u = (t - rest_end) / self.steps[i + 1];
                return Moment::Step {
                    from: i,
                    u: ease(u, stop_start, stop_end),
                };
            }
        }
        Moment::Hold(last)
    }
}

/// R116: smoothstep when both ends stop, eased in or out at one stopping
/// end, linear when the camera passes through both keys.
pub fn ease(u: f64, stop_start: bool, stop_end: bool) -> f64 {
    let u = u.clamp(0.0, 1.0);
    match (stop_start, stop_end) {
        (true, true) => u * u * (3.0 - 2.0 * u),
        (true, false) => u * u * (2.0 - u),
        (false, true) => 1.0 - (1.0 - u).powi(2) * (1.0 + u),
        (false, false) => u,
    }
}

/// Centripetal Catmull-Rom (alpha 0.5) between `p[1]` and `p[2]`. An end
/// point equal to its neighbour (a duplicated end key) is reflected so the
/// curve leaves straight; coincident `p[1]` and `p[2]` fall back to a lerp.
pub fn catmull_rom(p: [DVec3; 4], s: f64) -> DVec3 {
    let [p0, p1, p2, p3] = p;
    let span = p2 - p1;
    if span.length() < NEAR {
        return p1 + span * s;
    }
    // Relative to p1 so large world coordinates keep their precision.
    let a = if (p1 - p0).length() < NEAR {
        -span
    } else {
        p0 - p1
    };
    let (b, c) = (DVec3::ZERO, span);
    let d = if (p3 - p2).length() < NEAR {
        span * 2.0
    } else {
        p3 - p1
    };
    let knot = |x: DVec3, y: DVec3| (y - x).length().sqrt();
    let t1 = knot(a, b);
    let t2 = t1 + knot(b, c);
    let t3 = t2 + knot(c, d);
    let t = t1 + s * (t2 - t1);
    let mix = |x: DVec3, y: DVec3, from: f64, to: f64| {
        x * ((to - t) / (to - from)) + y * ((t - from) / (to - from))
    };
    let a1 = mix(a, b, 0.0, t1);
    let a2 = mix(b, c, t1, t2);
    let a3 = mix(c, d, t2, t3);
    let b1 = mix(a1, a2, 0.0, t2);
    let b2 = mix(a2, a3, t1, t3);
    p1 + mix(b1, b2, t1, t2)
}

fn to_linear(c: f32) -> f32 {
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

fn to_srgb(c: f32) -> f32 {
    if c <= 0.003_130_8 {
        c * 12.92
    } else {
        1.055 * c.powf(1.0 / 2.4) - 0.055
    }
}

fn lerp(a: f32, b: f32, u: f32) -> f32 {
    a + (b - a) * u
}

fn lerp64(a: f64, b: f64, u: f64) -> f64 {
    a + (b - a) * u
}

/// Mixes two sRGB colours in linear RGB.
pub fn srgb_lerp(a: [f32; 3], b: [f32; 3], u: f32) -> [f32; 3] {
    std::array::from_fn(|i| to_srgb(lerp(to_linear(a[i]), to_linear(b[i]), u)))
}

/// Degrees, along the shorter arc; not wrapped.
pub fn yaw_lerp(a: f64, b: f64, u: f64) -> f64 {
    a + ((b - a + 180.0).rem_euclid(360.0) - 180.0) * u
}

/// Numbers lerp, the sun turns the short way, mode and tone map snap at 0.5.
pub fn lerp_look(a: &Look, b: &Look, u: f32) -> Look {
    let f = |x: f32, y: f32| lerp(x, y, u);
    let c = |x: [f32; 3], y: [f32; 3]| -> [f32; 3] { std::array::from_fn(|i| f(x[i], y[i])) };
    let near = if u < 0.5 { a } else { b };
    Look {
        point_size: f(a.point_size, b.point_size),
        mode: near.mode,
        opacity: f(a.opacity, b.opacity),
        density: f(a.density, b.density),
        edl_strength: f(a.edl_strength, b.edl_strength),
        edl_radius: f(a.edl_radius, b.edl_radius),
        edge_strength: f(a.edge_strength, b.edge_strength),
        edge_thickness: f(a.edge_thickness, b.edge_thickness),
        edge_colour: c(a.edge_colour, b.edge_colour),
        edge_sensitivity: f(a.edge_sensitivity, b.edge_sensitivity),
        aperture: f(a.aperture, b.aperture),
        focus_distance: match (a.focus_distance, b.focus_distance) {
            (Some(x), Some(y)) => Some(f(x, y)),
            _ => near.focus_distance,
        },
        fog: f(a.fog, b.fog),
        fog_colour: c(a.fog_colour, b.fog_colour),
        exposure: f(a.exposure, b.exposure),
        contrast: f(a.contrast, b.contrast),
        saturation: f(a.saturation, b.saturation),
        tone_map: near.tone_map,
        background: c(a.background, b.background),
        lighting: f(a.lighting, b.lighting),
        sun_azimuth: yaw_lerp(
            f64::from(a.sun_azimuth),
            f64::from(b.sun_azimuth),
            f64::from(u),
        )
        .rem_euclid(360.0) as f32,
        sun_elevation: f(a.sun_elevation, b.sun_elevation),
        sun_intensity: f(a.sun_intensity, b.sun_intensity),
        sun_colour: c(a.sun_colour, b.sun_colour),
        sky_intensity: f(a.sky_intensity, b.sky_intensity),
        sky_colour: c(a.sky_colour, b.sky_colour),
        shadow_strength: f(a.shadow_strength, b.shadow_strength),
        shadow_softness: f(a.shadow_softness, b.shadow_softness),
        shadow_area: f(a.shadow_area, b.shadow_area),
        occlusion_strength: f(a.occlusion_strength, b.occlusion_strength),
        occlusion_radius: f(a.occlusion_radius, b.occlusion_radius),
    }
}

/// Everything one path frame renders with.
pub struct FrameState {
    pub camera: Camera,
    /// From the live views, fades set.
    pub clouds: Vec<CloudView>,
    pub classes: Vec<ClassStyle>,
    pub look: Look,
    /// Mode cross-fade: the other mode's look and its weight, 0..1.
    pub cross: Option<(Look, f32)>,
}

/// The views of a path, resolved once.
pub struct PathFrames {
    pub timeline: Timeline,
    views: Vec<ViewDto>,
    cameras: Vec<Camera>,
    looks: Vec<Look>,
    /// Per step: cumulative chord length at `ARC_SAMPLES + 1` even curve
    /// parameters of the eye curve, or of the target curve when the eye
    /// does not move.
    arcs: Vec<Vec<f64>>,
}

/// Neighbouring keys of step `from` → `from + 1`, ends duplicated.
fn points(cameras: &[Camera], from: usize, at: impl Fn(&Camera) -> DVec3) -> [DVec3; 4] {
    let last = cameras.len() - 1;
    [from.saturating_sub(1), from, from + 1, (from + 2).min(last)].map(|i| at(&cameras[i]))
}

fn arc(p: [DVec3; 4]) -> Vec<f64> {
    let mut lengths = vec![0.0];
    let mut previous = catmull_rom(p, 0.0);
    for k in 1..=ARC_SAMPLES {
        let next = catmull_rom(p, k as f64 / ARC_SAMPLES as f64);
        lengths.push(lengths[k - 1] + (next - previous).length());
        previous = next;
    }
    lengths
}

/// A view's clouds and class styles over the live scene, like `apply_view`
/// would leave them, with neutral fades.
fn key_state(scene: &Scene, view: &ViewDto) -> (Vec<CloudView>, Vec<ClassStyle>) {
    let mut tree = scene.tree.clone();
    for &(id, visible) in &view.folders {
        if let Some(folder) = tree.folder_mut(FolderId(id)) {
            folder.visible = visible;
        }
    }
    let mut classes = scene.classes.clone();
    for saved in &view.classes {
        if let Some(entry) = classes.entry_mut(saved.index) {
            entry.color = saved.color;
            entry.visible = saved.visible;
        }
    }
    let scene_clip = view.scene_clip.as_ref().map(ClipBox::from);
    let clouds = scene
        .clouds
        .iter()
        .zip(scene.cloud_views())
        .map(|(cloud, mut out)| {
            let mut visible = cloud.view.visible;
            let id = cloud.persistent_cloud_id;
            if let Some(saved) = view.clouds.iter().find(|saved| saved.id == id) {
                let available = color_availability(&cloud.metadata.attributes);
                let color = ColorMode::from(saved.color);
                let live = scene.analysis.shown.get(&id).map(|s| s.field);
                // shortcut: the cloud's one overlay holds the live shown field,
                // so a key showing another field (or none live) falls back to
                // its saved colour; swap overlays per key to lift this.
                if let Some(shown) = saved.scalar.filter(|s| live == Some(s.field)) {
                    out.color = shown.color();
                } else if color_supported(color, available.rgb, available.intensity) {
                    out.color = color;
                }
                visible = saved.visible;
                out.point_size = saved.point_size;
                out.clip = saved.clip.as_ref().map(ClipBox::from);
            }
            out.visible = visible && !tree.hidden_by_folder(id);
            out.scene_clip = scene_clip;
            out.fade = 1.0;
            out.color_from = None;
            out
        })
        .collect();
    (clouds, classes.styles())
}

fn shown(visible: bool) -> f32 {
    if visible {
        1.0
    } else {
        0.0
    }
}

/// A box present or clipping at one key only fades its strength in or out.
fn mix_clip(a: Option<ClipBox>, b: Option<ClipBox>, u: f32) -> Option<ClipBox> {
    let (a, b) = match (a, b) {
        (None, None) => return None,
        (Some(a), None) => (
            a,
            ClipBox {
                active: false,
                shown: false,
                ..a
            },
        ),
        (None, Some(b)) => (
            ClipBox {
                active: false,
                shown: false,
                ..b
            },
            b,
        ),
        (Some(a), Some(b)) => (a, b),
    };
    let strength = |clip: &ClipBox| shown(clip.active) * clip.fade;
    let near = if u < 0.5 { a } else { b };
    let w = f64::from(u);
    let corner =
        |x: [f64; 3], y: [f64; 3]| -> [f64; 3] { std::array::from_fn(|i| lerp64(x[i], y[i], w)) };
    Some(ClipBox {
        bounds: Aabb {
            min: corner(a.bounds.min, b.bounds.min),
            max: corner(a.bounds.max, b.bounds.max),
        },
        yaw: yaw_lerp(a.yaw.to_degrees(), b.yaw.to_degrees(), w).to_radians(),
        keep_inside: near.keep_inside,
        active: a.active || b.active,
        shown: near.shown,
        fade: lerp(strength(&a), strength(&b), u),
    })
}

fn mix_cloud(a: CloudView, b: CloudView, u: f32) -> CloudView {
    CloudView {
        visible: a.visible || b.visible,
        fade: lerp(shown(a.visible), shown(b.visible), u),
        point_size: lerp(a.point_size, b.point_size, u),
        color_from: (a.color != b.color).then_some((a.color, u)),
        pane: None,
        clip: mix_clip(a.clip, b.clip, u),
        scene_clip: mix_clip(a.scene_clip, b.scene_clip, u),
        ..b
    }
}

fn mix_class(a: &ClassStyle, b: &ClassStyle, u: f32) -> ClassStyle {
    let unit = |c: [u8; 3]| c.map(|v| f32::from(v) / 255.0);
    let color = srgb_lerp(unit(a.color), unit(b.color), u);
    ClassStyle {
        color: color.map(|v| (v * 255.0).round().clamp(0.0, 255.0) as u8),
        visible: a.visible || b.visible,
        highlight: a.highlight,
        fade: lerp(shown(a.visible), shown(b.visible), u),
    }
}

impl PathFrames {
    /// Resolves each key's look with `auto(key camera)`; Auto shadow area
    /// becomes the max over keys (R114).
    pub fn new(views: &[ViewDto], auto: impl Fn(&Camera) -> AutoInputs) -> Self {
        let cameras: Vec<Camera> = views
            .iter()
            .map(|view| Camera::from(&view.camera))
            .collect();
        let mut looks: Vec<Look> = views
            .iter()
            .zip(&cameras)
            .map(|(view, camera)| view.look.resolve(&auto(camera)))
            .collect();
        let auto_area = |view: &ViewDto| view.look.shadow_area.is_none();
        let area = views
            .iter()
            .zip(&looks)
            .filter(|(view, _)| auto_area(view))
            .map(|(_, look)| look.shadow_area)
            .fold(0.0, f32::max);
        for (view, look) in views.iter().zip(&mut looks) {
            if auto_area(view) {
                look.shadow_area = area;
            }
        }
        let arcs = (0..views.len().saturating_sub(1))
            .map(|from| {
                let eye = arc(points(&cameras, from, Camera::origin));
                if eye[ARC_SAMPLES] < NEAR {
                    arc(points(&cameras, from, |camera| camera.target))
                } else {
                    eye
                }
            })
            .collect();
        Self {
            timeline: Timeline::new(views),
            views: views.to_vec(),
            cameras,
            looks,
            arcs,
        }
    }

    pub fn state(&self, t: f64, scene: &Scene) -> FrameState {
        let (from, u) = match self.timeline.at(t) {
            Moment::Hold(i) => {
                let (clouds, classes) = key_state(scene, &self.views[i]);
                return FrameState {
                    camera: self.cameras[i].clone(),
                    clouds,
                    classes,
                    look: self.looks[i].clone(),
                    cross: None,
                };
            }
            Moment::Step { from, u } => (from, u),
        };
        let weight = u as f32;
        let (a_clouds, a_classes) = key_state(scene, &self.views[from]);
        let (b_clouds, b_classes) = key_state(scene, &self.views[from + 1]);
        let (a, b) = (&self.looks[from], &self.looks[from + 1]);
        let look = lerp_look(a, b, weight);
        let (look, cross) = if a.mode == b.mode {
            (look, None)
        } else {
            let cross = Look {
                mode: b.mode,
                ..look.clone()
            };
            (
                Look {
                    mode: a.mode,
                    ..look
                },
                Some((cross, weight)),
            )
        };
        FrameState {
            camera: self.camera(from, u),
            clouds: a_clouds
                .into_iter()
                .zip(b_clouds)
                .map(|(a, b)| mix_cloud(a, b, weight))
                .collect(),
            classes: a_classes
                .iter()
                .zip(&b_classes)
                .map(|(a, b)| mix_class(a, b, weight))
                .collect(),
            look,
            cross,
        }
    }

    /// Eased `u` is a share of the step's arc length, so the camera keeps a
    /// steady speed inside a step.
    fn camera(&self, from: usize, u: f64) -> Camera {
        let arc = &self.arcs[from];
        let total = arc[ARC_SAMPLES];
        let s = if total < NEAR {
            u
        } else {
            let goal = u * total;
            let k = arc
                .partition_point(|&length| length <= goal)
                .clamp(1, ARC_SAMPLES);
            let (low, high) = (arc[k - 1], arc[k]);
            let part = if high > low {
                ((goal - low) / (high - low)).clamp(0.0, 1.0)
            } else {
                0.0
            };
            ((k - 1) as f64 + part) / ARC_SAMPLES as f64
        };
        let eye = catmull_rom(points(&self.cameras, from, Camera::origin), s);
        let target = catmull_rom(points(&self.cameras, from, |camera| camera.target), s);
        let (a, b) = (&self.cameras[from], &self.cameras[from + 1]);
        let offset = target - eye;
        let distance = offset.length();
        let (yaw, pitch, distance) = if distance > NEAR {
            let forward = offset / distance;
            (
                (-forward.y).atan2(-forward.x),
                (-forward.z).clamp(-1.0, 1.0).asin(),
                distance,
            )
        } else {
            (
                yaw_lerp(a.yaw.to_degrees(), b.yaw.to_degrees(), u).to_radians(),
                lerp64(a.pitch, b.pitch, u),
                lerp64(a.distance, b.distance, u),
            )
        };
        Camera {
            target,
            yaw,
            pitch,
            distance,
            vertical_fov: lerp64(a.vertical_fov, b.vertical_fov, u),
            ortho_height: lerp64(a.ortho_height, b.ortho_height, u),
            dolly_below: a.dolly_below,
            projection: if u < 0.5 { a.projection } else { b.projection },
        }
    }
}

#[cfg(test)]
mod tests {
    use cirrus_render::quality::{LookMode, ToneMap};
    use cirrus_render::Projection;

    use crate::looks::{LookDto, LookModeDto, ToneMapDto};
    use crate::scene::tests::two_cloud_scene;
    use crate::views::capture_view;

    use super::*;

    fn key(scene: &Scene, step_s: f32, hold_s: f32) -> ViewDto {
        ViewDto {
            step_s,
            hold_s,
            ..capture_view(scene, &LookDto::default(), "v")
        }
    }

    fn auto(camera: &Camera) -> AutoInputs {
        AutoInputs {
            target_distance: camera.distance as f32,
            ..Default::default()
        }
    }

    fn finite(camera: &Camera) -> bool {
        camera.target.is_finite()
            && [
                camera.yaw,
                camera.pitch,
                camera.distance,
                camera.vertical_fov,
                camera.ortho_height,
            ]
            .iter()
            .all(|v| v.is_finite())
    }

    #[test]
    fn timeline_counts_holds_and_steps() {
        let scene = two_cloud_scene();
        let views = [
            key(&scene, 9.0, 1.0),
            key(&scene, 2.0, 0.0),
            key(&scene, 3.0, 2.0),
        ];
        let timeline = Timeline::new(&views);
        assert_eq!(timeline.total(), 8.0);
        assert_eq!(timeline.frames(30), 241);
        assert_eq!(timeline.key_times(), vec![0.0, 3.0, 6.0]);
        assert_eq!(timeline.at(0.5), Moment::Hold(0));
        assert_eq!(timeline.at(7.0), Moment::Hold(2));
    }

    #[test]
    fn ease_stops_where_asked() {
        let h = 1e-6;
        for stop_start in [false, true] {
            for stop_end in [false, true] {
                let e = |u| ease(u, stop_start, stop_end);
                assert_eq!((e(0.0), e(1.0)), (0.0, 1.0));
                let start = e(h) / h;
                let end = (1.0 - e(1.0 - h)) / h;
                assert!((start - shown(!stop_start) as f64).abs() < 1e-3, "{start}");
                assert!((end - shown(!stop_end) as f64).abs() < 1e-3, "{end}");
            }
        }
    }

    #[test]
    fn catmull_rom_passes_through_keys_and_is_centripetal() {
        let p = [
            DVec3::new(1.0, 2.0, 3.0),
            DVec3::new(4.0, -1.0, 0.5),
            DVec3::new(7.0, 3.0, -2.0),
            DVec3::new(9.0, 9.0, 9.0),
        ];
        assert!((catmull_rom(p, 0.0) - p[1]).length() < 1e-12);
        assert!((catmull_rom(p, 1.0) - p[2]).length() < 1e-12);
        // A uniform spline overshoots the short middle span of these.
        let line = [0.0, 10.0, 11.0, 21.0].map(|x| DVec3::new(x, 0.0, 0.0));
        let mut previous = 10.0;
        for k in 0..=100 {
            let at = catmull_rom(line, f64::from(k) / 100.0);
            assert_eq!((at.y, at.z), (0.0, 0.0));
            assert!(at.x >= previous - 1e-12 && at.x <= 11.0 + 1e-12, "{at}");
            previous = at.x;
        }
    }

    #[test]
    fn coincident_keys_give_finite_cameras() {
        let scene = two_cloud_scene();
        let mut far = key(&scene, 1.0, 0.0);
        far.camera.target[0] += 5.0;
        far.camera.yaw += 1.0;
        let views = [key(&scene, 1.0, 0.0), key(&scene, 1.0, 0.0), far];
        let path = PathFrames::new(&views, auto);
        let frames = path.timeline.frames(30);
        for frame in 0..frames {
            let state = path.state(f64::from(frame) / 30.0, &scene);
            assert!(finite(&state.camera), "frame {frame}");
        }
        let first = path.state(0.1, &scene).camera;
        for t in [0.3, 0.5, 0.9] {
            assert_eq!(path.state(t, &scene).camera, first);
        }
    }

    #[test]
    fn speed_is_constant_inside_a_moving_step() {
        // Four keys: the middle step passes through both of its keys (R130).
        let scene = two_cloud_scene();
        let views: Vec<ViewDto> = [(0.0, 0.0), (10.0, 5.0), (25.0, -5.0), (30.0, 0.0)]
            .iter()
            .map(|&(x, y)| {
                let mut view = key(&scene, 1.0, 0.0);
                view.camera.target = [x, y, 0.0];
                view
            })
            .collect();
        let path = PathFrames::new(&views, auto);
        let eyes: Vec<DVec3> = (30..=60)
            .map(|frame| path.state(f64::from(frame) / 30.0, &scene).camera.origin())
            .collect();
        let steps: Vec<f64> = eyes.windows(2).map(|w| (w[1] - w[0]).length()).collect();
        let inner = &steps[6..24];
        let (low, high) = inner
            .iter()
            .fold((f64::MAX, 0.0f64), |(lo, hi), &v| (lo.min(v), hi.max(v)));
        assert!(high / low < 1.05, "{low} .. {high}");
    }

    #[test]
    fn yaw_takes_the_shortest_arc() {
        let yaw = yaw_lerp(350.0, 10.0, 0.5).rem_euclid(360.0);
        assert!(yaw.min(360.0 - yaw) < 1e-9, "{yaw}");
    }

    #[test]
    fn srgb_lerp_is_linear() {
        let mid = srgb_lerp([0.0; 3], [1.0; 3], 0.5);
        assert!(mid.iter().all(|c| (c - 0.735).abs() < 1e-3), "{mid:?}");
    }

    #[test]
    fn fades_follow_visibility() {
        let mut scene = two_cloud_scene();
        scene.classes.register_histogram(&[1, 1, 1]);
        let folder = scene.tree.new_folder("F", &[1]);
        let a = key(&scene, 1.0, 0.0);
        scene.tree.folder_mut(folder).unwrap().visible = false;
        scene.clouds[1].view.visible = false;
        scene.classes.entry_mut(2).unwrap().visible = false;
        scene.scene_clip = Some(ClipBox::new(Aabb::new([0.0; 3], [1.0; 3]), true));
        let b = key(&scene, 1.0, 0.0);
        let path = PathFrames::new(&[a, b], auto);
        let u = ease(0.25, true, true) as f32;
        let state = path.state(0.25, &scene);
        for cloud in &state.clouds {
            assert!(cloud.visible && (cloud.fade - (1.0 - u)).abs() < 1e-6);
            let clip = cloud.scene_clip.unwrap();
            assert!(clip.active && (clip.fade - u).abs() < 1e-6);
        }
        let class = state.classes[2];
        assert!(class.visible && (class.fade - (1.0 - u)).abs() < 1e-6);
    }

    #[test]
    fn snaps_happen_at_the_midpoint() {
        let mut scene = two_cloud_scene();
        scene.scene_clip = Some(ClipBox::new(Aabb::new([0.0; 3], [1.0; 3]), true));
        let mut a = key(&scene, 1.0, 0.0);
        a.look.tone_map = ToneMapDto::Filmic;
        let mut b = key(&scene, 1.0, 0.0);
        b.camera.projection = crate::scene_file::ProjectionDto::Orthographic;
        b.scene_clip.as_mut().unwrap().keep_inside = false;
        b.look.tone_map = ToneMapDto::None;
        let path = PathFrames::new(&[a, b], auto);
        let before = path.state(0.49, &scene);
        let after = path.state(0.51, &scene);
        assert_eq!(before.camera.projection, Projection::Perspective);
        assert_eq!(after.camera.projection, Projection::Orthographic);
        assert!(before.clouds[0].scene_clip.unwrap().keep_inside);
        assert!(!after.clouds[0].scene_clip.unwrap().keep_inside);
        assert_eq!(before.look.tone_map, ToneMap::Filmic);
        assert_eq!(after.look.tone_map, ToneMap::None);
    }

    #[test]
    fn mode_change_cross_fades() {
        let scene = two_cloud_scene();
        let a = key(&scene, 1.0, 0.0);
        let mut b = key(&scene, 1.0, 0.0);
        b.look.mode = LookModeDto::SeeThrough;
        let see_through = b.look.resolve(&auto(&Camera::from(&b.camera)));
        let path = PathFrames::new(&[a, b], auto);
        let Moment::Step { u, .. } = path.timeline.at(0.25) else {
            panic!("not a step");
        };
        let state = path.state(0.25, &scene);
        assert_eq!(state.look.mode, LookMode::Solid);
        assert_eq!(state.cross, Some((see_through, u as f32)));
    }

    #[test]
    fn auto_shadow_area_is_fixed_for_the_path() {
        let scene = two_cloud_scene();
        let mut a = key(&scene, 1.0, 0.5);
        a.camera.distance = 10.0;
        let mut b = key(&scene, 1.0, 0.5);
        b.camera.distance = 20.0;
        let path = PathFrames::new(&[a, b], auto);
        for frame in 0..path.timeline.frames(30) {
            let state = path.state(f64::from(frame) / 30.0, &scene);
            assert_eq!(state.look.shadow_area, 160.0, "frame {frame}");
        }
    }
}
