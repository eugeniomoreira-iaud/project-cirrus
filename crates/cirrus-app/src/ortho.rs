//! Orthophoto export: tile layout, assembly, hole fill and coverage.

use std::sync::atomic::Ordering;

use std::f64::consts::FRAC_PI_2;

use cirrus_core::section::world_file;
use cirrus_core::{Aabb, CancelToken, Error};
use cirrus_render::{Camera, ClipBox, CloudView, Projection};
use glam::{DQuat, DVec3};

use crate::scene::Scene;
use crate::section::{Section, SectionKind};

pub const RENDER_TILE: u32 = 2048;
pub const SPLIT_TILE: u32 = 8192;
pub const MAX_PIXELS: u64 = 200_000_000;

/// Pixel rectangle: x, y of the top-left pixel, width, height.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PixelRect {
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
}

/// True above `MAX_PIXELS`.
pub fn must_split(width: u32, height: u32) -> bool {
    u64::from(width) * u64::from(height) > MAX_PIXELS
}

fn grid(width: u32, height: u32, step: u32, origin: [u32; 2]) -> Vec<PixelRect> {
    let mut out = Vec::new();
    for y in (0..height).step_by(step as usize) {
        for x in (0..width).step_by(step as usize) {
            out.push(PixelRect {
                x: origin[0] + x,
                y: origin[1] + y,
                w: step.min(width - x),
                h: step.min(height - y),
            });
        }
    }
    out
}

/// Output images, row-major from the top: one when `!split`, else
/// `SPLIT_TILE` squares cut at the edges.
pub fn output_tiles(width: u32, height: u32, split: bool) -> Vec<PixelRect> {
    if split {
        grid(width, height, SPLIT_TILE, [0, 0])
    } else {
        vec![PixelRect {
            x: 0,
            y: 0,
            w: width,
            h: height,
        }]
    }
}

/// Render tiles (`RENDER_TILE` squares, top-left origins) covering `out`.
pub fn render_tiles(out: PixelRect) -> Vec<PixelRect> {
    grid(out.w, out.h, RENDER_TILE, [out.x, out.y])
        .into_iter()
        .map(|t| PixelRect {
            w: RENDER_TILE,
            h: RENDER_TILE,
            ..t
        })
        .collect()
}

/// An output image being assembled: RGB plus the coverage mask (1 = data).
pub struct Raster {
    pub rect: PixelRect,
    pub rgb: Vec<u8>,
    pub mask: Vec<u8>,
}

impl Raster {
    pub fn new(rect: PixelRect) -> Raster {
        let n = rect.w as usize * rect.h as usize;
        Raster {
            rect,
            rgb: vec![255; n * 3],
            mask: vec![0; n],
        }
    }

    /// Copies the part of an RGBA render tile at `tile` that lies inside
    /// `self.rect`; pixels with alpha 0 stay as they are.
    pub fn blit(&mut self, tile: PixelRect, rgba: &[u8]) {
        let (x0, x1) = (
            tile.x.max(self.rect.x),
            (tile.x + tile.w).min(self.rect.x + self.rect.w),
        );
        let (y0, y1) = (
            tile.y.max(self.rect.y),
            (tile.y + tile.h).min(self.rect.y + self.rect.h),
        );
        for y in y0..y1 {
            for x in x0..x1 {
                let s = ((y - tile.y) * tile.w + (x - tile.x)) as usize * 4;
                if rgba[s + 3] == 0 {
                    continue;
                }
                let d = ((y - self.rect.y) * self.rect.w + (x - self.rect.x)) as usize;
                self.rgb[d * 3..d * 3 + 3].copy_from_slice(&rgba[s..s + 3]);
                self.mask[d] = 1;
            }
        }
    }

    /// Pixels with data, before any fill.
    pub fn covered(&self) -> u64 {
        self.mask.iter().map(|&m| u64::from(m)).sum()
    }

    /// Fills each empty pixel from the nearest covered one within `radius`
    /// px (Euclidean); the mask is unchanged. `Err(Cancelled)` when `cancel`
    /// is set.
    pub fn fill_holes(&mut self, radius: u32, cancel: &CancelToken) -> cirrus_core::Result<()> {
        if radius == 0 {
            return Ok(());
        }
        let (w, h) = (self.rect.w as i64, self.rect.h as i64);
        const NONE: u32 = u32::MAX;
        let mut src: Vec<u32> = self
            .mask
            .iter()
            .enumerate()
            .map(|(i, &m)| if m != 0 { i as u32 } else { NONE })
            .collect();
        let dist = |i: i64, s: u32| -> i64 {
            let (dx, dy) = (i % w - i64::from(s) % w, i / w - i64::from(s) / w);
            dx * dx + dy * dy
        };
        // Forward over top-left neighbours, then backward over bottom-right.
        for pass in 0..2 {
            let rows: Vec<i64> = if pass == 0 {
                (0..h).collect()
            } else {
                (0..h).rev().collect()
            };
            let sign = if pass == 0 { -1 } else { 1 };
            let neighbours = [(-1, 0), (-1, sign), (0, sign), (1, sign)];
            for y in rows {
                if cancel.load(Ordering::Relaxed) {
                    return Err(Error::Cancelled);
                }
                let xs: Vec<i64> = if pass == 0 {
                    (0..w).collect()
                } else {
                    (0..w).rev().collect()
                };
                for x in xs {
                    let i = y * w + x;
                    let mut best = src[i as usize];
                    for (dx, dy) in neighbours {
                        // The in-row neighbour is the one scanned just before.
                        let dx = if dy == 0 { sign } else { dx };
                        let (nx, ny) = (x + dx, y + dy);
                        if nx < 0 || ny < 0 || nx >= w || ny >= h {
                            continue;
                        }
                        let s = src[(ny * w + nx) as usize];
                        if s != NONE && (best == NONE || dist(i, s) < dist(i, best)) {
                            best = s;
                        }
                    }
                    src[i as usize] = best;
                }
            }
        }
        let r2 = i64::from(radius) * i64::from(radius);
        for i in 0..(w * h) as usize {
            let s = src[i];
            if self.mask[i] == 0 && s != NONE && dist(i as i64, s) <= r2 {
                let s = s as usize;
                self.rgb.copy_within(s * 3..s * 3 + 3, i * 3);
            }
        }
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum OrthoView {
    Top,
    Section { section: Section, beyond: bool },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum OrthoArea {
    #[default]
    Visible,
    Current,
}

/// The image in the drawing frame: area [u0, v0, u1, v1] (metres) and GSD.
/// Image right is +u and image up is +v for every view.
#[derive(Clone, Debug, PartialEq)]
pub struct OrthoFrame {
    pub view: OrthoView,
    pub area: [f64; 4],
    pub gsd: f64,
}

fn box_corners(b: &ClipBox) -> impl Iterator<Item = DVec3> {
    let (min, max) = (
        DVec3::from_array(b.bounds.min),
        DVec3::from_array(b.bounds.max),
    );
    let (centre, turn) = ((min + max) / 2.0, DQuat::from_rotation_z(b.yaw));
    (0..8).map(move |i| {
        let pick = |bit: usize, axis: usize| {
            if i >> bit & 1 == 1 {
                max[axis]
            } else {
                min[axis]
            }
        };
        centre + turn * (DVec3::new(pick(0, 0), pick(1, 1), pick(2, 2)) - centre)
    })
}

fn aabb_corners(a: Aabb) -> impl Iterator<Item = DVec3> {
    box_corners(&ClipBox::new(a, true))
}

impl OrthoView {
    fn section(&self) -> Option<&Section> {
        match self {
            OrthoView::Top => None,
            OrthoView::Section { section, .. } => Some(section),
        }
    }

    fn uv(&self, p: DVec3) -> [f64; 2] {
        match self.section() {
            None => [p.x, p.y],
            Some(s) => s
                .uv_rows()
                .map(|r| r[0] * p.x + r[1] * p.y + r[2] * p.z + r[3]),
        }
    }

    /// The slab or beyond box over `scene`.
    fn clip(&self, scene: Aabb) -> Option<ClipBox> {
        match self {
            OrthoView::Top => None,
            OrthoView::Section { section, beyond } => Some(if *beyond {
                section.beyond_box(scene)
            } else {
                section.clip_box(scene)
            }),
        }
    }

    fn orientation(&self) -> (f64, f64) {
        match self.section() {
            Some(s) if s.kind == SectionKind::Vertical => {
                let n = s.normal();
                (n.y.atan2(n.x), 0.0)
            }
            _ => (-FRAC_PI_2, FRAC_PI_2),
        }
    }
}

impl OrthoFrame {
    /// `None` when the area is empty or not finite. `saved` is the user's
    /// camera and viewport, for Current view.
    pub fn new(
        scene: &Scene,
        view: OrthoView,
        area: OrthoArea,
        gsd: f64,
        saved: (&Camera, [u32; 2]),
    ) -> Option<OrthoFrame> {
        let bounds = scene.all_bounds()?;
        if !(gsd.is_finite() && gsd > 0.0) {
            return None;
        }
        let area = match area {
            OrthoArea::Visible => {
                if let Some(s) = view.section() {
                    // The plane must reach the scene: depth range against the slab.
                    let n = s.normal();
                    let o = DVec3::from_array(s.origin);
                    let depths = aabb_corners(bounds).map(|p| n.dot(p - o));
                    let (lo, hi) =
                        depths.fold((f64::MAX, f64::MIN), |(l, h), d| (l.min(d), h.max(d)));
                    let reach = match &view {
                        OrthoView::Section { beyond: true, .. } => lo <= 0.0,
                        _ => lo <= s.thickness / 2.0 && hi >= -s.thickness / 2.0,
                    };
                    if !reach {
                        return None;
                    }
                }
                let mut clips: Vec<ClipBox> = scene
                    .scene_clip
                    .iter()
                    .filter(|c| c.active && c.keep_inside)
                    .cloned()
                    .collect();
                clips.extend(view.clip(bounds));
                let mut rect = [f64::MIN, f64::MIN, f64::MAX, f64::MAX];
                let corners = std::iter::once(aabb_corners(bounds).collect::<Vec<_>>())
                    .chain(clips.iter().map(|c| box_corners(c).collect()));
                for set in corners {
                    let uvs: Vec<[f64; 2]> = set.into_iter().map(|p| view.uv(p)).collect();
                    let min = |i: usize| uvs.iter().map(|p| p[i]).fold(f64::MAX, f64::min);
                    let max = |i: usize| uvs.iter().map(|p| p[i]).fold(f64::MIN, f64::max);
                    rect = [
                        rect[0].max(min(0)),
                        rect[1].max(min(1)),
                        rect[2].min(max(0)),
                        rect[3].min(max(1)),
                    ];
                }
                rect
            }
            OrthoArea::Current => {
                let (camera, viewport) = saved;
                let height = match camera.projection {
                    Projection::Perspective => {
                        2.0 * camera.distance * (camera.vertical_fov / 2.0).tan()
                    }
                    Projection::Orthographic => camera.ortho_height,
                };
                let width = height * f64::from(viewport[0]) / f64::from(viewport[1].max(1));
                let [u, v] = view.uv(camera.target);
                [
                    u - width / 2.0,
                    v - height / 2.0,
                    u + width / 2.0,
                    v + height / 2.0,
                ]
            }
        };
        let ok = area.iter().all(|x| x.is_finite()) && area[2] > area[0] && area[3] > area[1];
        ok.then_some(OrthoFrame { view, area, gsd })
    }

    /// ceil(extent / gsd) per axis.
    pub fn size_px(&self) -> [u32; 2] {
        let a = self.area;
        [(a[2] - a[0]) / self.gsd, (a[3] - a[1]) / self.gsd].map(|n| n.ceil() as u32)
    }

    fn camera(&self, uv: [f64; 2], height: f64, scene: Aabb) -> Camera {
        let (yaw, pitch) = self.view.orientation();
        let target = match self.view.section() {
            None => DVec3::new(uv[0], uv[1], (scene.min[2] + scene.max[2]) / 2.0),
            Some(s) => s.uv_to_world(uv),
        };
        let diagonal = (DVec3::from_array(scene.max) - DVec3::from_array(scene.min)).length();
        Camera {
            target,
            yaw,
            pitch,
            distance: diagonal + 1.0,
            vertical_fov: std::f64::consts::FRAC_PI_4,
            ortho_height: height,
            projection: Projection::Orthographic,
        }
    }

    /// Orthographic camera over `tile` (a RENDER_TILE square), viewport RENDER_TILE².
    pub fn tile_camera(&self, tile: PixelRect, scene: Aabb) -> Camera {
        let half = f64::from(RENDER_TILE) / 2.0;
        let u = self.area[0] + (f64::from(tile.x) + half) * self.gsd;
        let v = self.area[3] - (f64::from(tile.y) + half) * self.gsd;
        self.camera([u, v], f64::from(RENDER_TILE) * self.gsd, scene)
    }

    /// Camera filling a viewport of `aspect` with the whole area, for the preview.
    pub fn preview_camera(&self, aspect: f64, scene: Aabb) -> Camera {
        let a = self.area;
        let height = (a[3] - a[1]).max((a[2] - a[0]) / aspect);
        self.camera([(a[0] + a[2]) / 2.0, (a[1] + a[3]) / 2.0], height, scene)
    }

    /// World segments of the area's outline, for the preview.
    pub fn outline(&self) -> Vec<[DVec3; 2]> {
        let a = self.area;
        let world = |u: f64, v: f64| match self.view.section() {
            None => DVec3::new(u, v, 0.0),
            Some(s) => s.uv_to_world([u, v]),
        };
        let c = [
            world(a[0], a[1]),
            world(a[2], a[1]),
            world(a[2], a[3]),
            world(a[0], a[3]),
        ];
        std::array::from_fn::<_, 4, _>(|i| [c[i], c[(i + 1) % 4]]).to_vec()
    }

    /// World file text of `out` (an `output_tiles` rect).
    pub fn world_file(&self, out: PixelRect) -> String {
        let u = self.area[0] + (f64::from(out.x) + 0.5) * self.gsd;
        let v = self.area[3] - (f64::from(out.y) + 0.5) * self.gsd;
        world_file(self.gsd, self.gsd, [u, v])
    }

    /// "u = world X, v = world Y" or the section's frame text.
    pub fn frame_text(&self) -> String {
        match self.view.section() {
            None => "u = world X, v = world Y".to_owned(),
            Some(s) => s.frame_text(),
        }
    }
}

/// `scene.cloud_views()` for the export: point size 1; Top drops the section
/// clip; Section sets `section_clip` to the slab or beyond box; dim off.
pub fn ortho_cloud_views(scene: &Scene, view: &OrthoView) -> Vec<CloudView> {
    let clip = scene.all_bounds().and_then(|b| view.clip(b));
    let mut views = scene.cloud_views();
    for v in &mut views {
        v.point_size = 1.0;
        v.section_clip = clip;
        v.section_dim = false;
    }
    views
}

/// The first level whose spacing is at most gsd / 2, and that spacing.
pub fn level_for(root_spacing: f64, gsd: f64) -> (u32, f64) {
    let (mut level, mut spacing) = (0, root_spacing);
    while spacing > gsd / 2.0 && level < 64 {
        spacing /= 2.0;
        level += 1;
    }
    (level, spacing)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{atomic::AtomicBool, Arc};

    fn token() -> CancelToken {
        Arc::new(AtomicBool::new(false))
    }

    fn rect(w: u32, h: u32) -> PixelRect {
        PixelRect { x: 0, y: 0, w, h }
    }

    fn put(r: &mut Raster, x: usize, rgb: [u8; 3]) {
        r.rgb[x * 3..x * 3 + 3].copy_from_slice(&rgb);
        r.mask[x] = 1;
    }

    use crate::scene::tests::two_cloud_scene;
    use glam::DVec4;

    fn ndc(camera: &Camera, p: DVec3) -> [f64; 2] {
        // The view matrix is relative to the camera origin.
        let p = p - camera.origin();
        let c = camera.view_projection([RENDER_TILE; 2]) * DVec4::new(p.x, p.y, p.z, 1.0);
        [c.x / c.w, c.y / c.w]
    }

    fn assert_corner(got: [f64; 2]) {
        let want = [-1.0 + 1.0 / 2048.0, 1.0 - 1.0 / 2048.0];
        assert!(
            (got[0] - want[0]).abs() < 1e-9 && (got[1] - want[1]).abs() < 1e-9,
            "{got:?}"
        );
    }

    fn top_frame() -> OrthoFrame {
        OrthoFrame {
            view: OrthoView::Top,
            area: [10.0, 20.0, 14.0, 23.0],
            gsd: 0.01,
        }
    }

    #[test]
    fn top_frame_world_file() {
        let f = top_frame();
        assert_eq!(f.size_px(), [400, 300]);
        assert_eq!(
            f.world_file(rect(400, 300)),
            world_file(0.01, 0.01, [10.005, 22.995])
        );
    }

    #[test]
    fn tile_camera_puts_pixel_centres_on_the_grid() {
        let scene = two_cloud_scene().all_bounds().unwrap();
        let camera = top_frame().tile_camera(rect(2048, 2048), scene);
        assert_corner(ndc(&camera, DVec3::new(10.005, 22.995, 0.5)));
    }

    #[test]
    fn vertical_section_tile_reads_left_to_right() {
        let scene = two_cloud_scene().all_bounds().unwrap();
        for flip in [false, true] {
            let section = Section {
                flip,
                ..Section::vertical(DVec3::ZERO, DVec3::new(4.0, 0.0, 0.0), 0.05).unwrap()
            };
            let frame = OrthoFrame {
                view: OrthoView::Section {
                    section: section.clone(),
                    beyond: false,
                },
                area: [0.0, 0.0, 4.0, 3.0],
                gsd: 0.01,
            };
            let camera = frame.tile_camera(rect(2048, 2048), scene);
            let p = section.uv_to_world([0.005, 2.995]);
            assert_corner(ndc(&camera, p));
            assert!(frame.world_file(rect(400, 300)).starts_with("0.010000\n"));
        }
    }

    #[test]
    fn empty_area_has_no_frame() {
        let scene = two_cloud_scene();
        let saved = (&scene.camera, [800, 600]);
        let far = |a: DVec3, b: DVec3| {
            let section = Section::vertical(a, b, 0.05).unwrap();
            let view = OrthoView::Section {
                section,
                beyond: false,
            };
            OrthoFrame::new(&scene, view, OrthoArea::Visible, 0.01, saved)
        };
        assert!(far(DVec3::new(1000.0, 0.0, 0.0), DVec3::new(1004.0, 0.0, 0.0)).is_none());
        assert!(far(DVec3::new(0.0, 500.0, 0.0), DVec3::new(2.0, 500.0, 0.0)).is_none());
        assert!(far(DVec3::new(0.0, 1.0, 0.0), DVec3::new(2.0, 1.0, 0.0)).is_some());
        let top = OrthoFrame::new(&scene, OrthoView::Top, OrthoArea::Visible, 0.01, saved).unwrap();
        assert_eq!(top.area, [-1.0, -1.0, 3.0, 3.0]);
    }

    #[test]
    fn level_for_halves_until_fine() {
        assert_eq!(level_for(0.064, 0.002), (6, 0.001));
        assert_eq!(level_for(0.001, 0.002), (0, 0.001));
    }

    #[test]
    fn cap_forces_split_above_200_mpx() {
        assert!(!must_split(14_142, 14_142));
        assert!(must_split(14_143, 14_143));
    }

    #[test]
    fn output_tiles_cut_at_the_edges() {
        let t = output_tiles(20_000, 9_000, true);
        assert_eq!(t.len(), 6);
        assert_eq!(
            t[0],
            PixelRect {
                x: 0,
                y: 0,
                w: 8192,
                h: 8192
            }
        );
        assert_eq!(
            t[5],
            PixelRect {
                x: 16384,
                y: 8192,
                w: 3616,
                h: 808
            }
        );
        assert_eq!(
            output_tiles(20_000, 9_000, false),
            vec![rect(20_000, 9_000)]
        );
    }

    #[test]
    fn render_tiles_cover_an_output_tile() {
        let t = render_tiles(PixelRect {
            x: 8192,
            y: 0,
            w: 8192,
            h: 8192,
        });
        assert_eq!(t.len(), 16);
        assert_eq!(
            t[0],
            PixelRect {
                x: 8192,
                y: 0,
                w: 2048,
                h: 2048
            }
        );
        assert_eq!(render_tiles(rect(3000, 100)).len(), 2);
    }

    #[test]
    fn blit_crops_and_keeps_alpha_zero() {
        let mut r = Raster::new(rect(4, 4));
        let mut rgba = vec![0u8; 2048 * 2048 * 4];
        rgba[..4].copy_from_slice(&[255, 0, 0, 255]);
        r.blit(
            PixelRect {
                x: 2,
                y: 2,
                w: 2048,
                h: 2048,
            },
            &rgba,
        );
        let i = 2 * 4 + 2;
        assert_eq!(r.rgb[i * 3..i * 3 + 3], [255, 0, 0]);
        assert_eq!(r.mask[i], 1);
        assert_eq!(r.covered(), 1);
        let j = 3 * 4 + 3;
        assert_eq!(r.rgb[j * 3..j * 3 + 3], [255, 255, 255]);
        assert_eq!(r.mask[j], 0);
    }

    #[test]
    fn fill_reaches_the_radius_and_no_further() {
        let mut r = Raster::new(rect(9, 1));
        put(&mut r, 0, [0, 0, 255]);
        r.fill_holes(3, &token()).unwrap();
        for x in 1..=3 {
            assert_eq!(r.rgb[x * 3..x * 3 + 3], [0, 0, 255]);
        }
        assert_eq!(r.rgb[12..15], [255, 255, 255]);
        assert_eq!(r.covered(), 1);
    }

    #[test]
    fn fill_takes_the_nearest_source() {
        let mut r = Raster::new(rect(5, 1));
        put(&mut r, 0, [255, 0, 0]);
        put(&mut r, 4, [0, 255, 0]);
        r.fill_holes(2, &token()).unwrap();
        assert_eq!(r.rgb[3..6], [255, 0, 0]);
        assert_eq!(r.rgb[9..12], [0, 255, 0]);
    }
}
