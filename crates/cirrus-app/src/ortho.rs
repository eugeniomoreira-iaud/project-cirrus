//! Orthophoto export: tile layout, assembly, hole fill and coverage.

use std::f64::consts::FRAC_PI_2;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::time::Duration;

use cirrus_core::section::world_file;
use cirrus_core::{Aabb, CancelToken, Error};
use cirrus_render::{Camera, ClipBox, CloudView, Projection};
use glam::{DQuat, DVec3};

use crate::report::OperationReport;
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
    /// px (Euclidean, at most 127); the mask is unchanged. Sources are
    /// covered pixels, which the fill never writes. `Err(Cancelled)` when
    /// `cancel` is set.
    pub fn fill_holes(&mut self, radius: u32, cancel: &CancelToken) -> cirrus_core::Result<()> {
        let r = radius.min(127) as usize;
        if r == 0 {
            return Ok(());
        }
        let (w, h) = (self.rect.w as usize, self.rect.h as usize);
        // Per pixel, the column offset of the nearest covered pixel in its
        // row within r, or i8::MIN: one byte a pixel.
        let mut near = vec![i8::MIN; w * h];
        for (row, out) in self.mask.chunks(w).zip(near.chunks_mut(w)) {
            let mut last = None;
            for x in 0..w {
                if row[x] != 0 {
                    last = Some(x);
                }
                if let Some(l) = last.filter(|&l| x - l <= r) {
                    out[x] = -((x - l) as i8);
                }
            }
            let mut next = None;
            for x in (0..w).rev() {
                if row[x] != 0 {
                    next = Some(x);
                }
                if let Some(n) = next.filter(|&n| n - x <= r) {
                    if out[x] == i8::MIN || n - x < out[x].unsigned_abs() as usize {
                        out[x] = (n - x) as i8;
                    }
                }
            }
        }
        // ponytail: O(r) rows per empty pixel; a full distance transform if
        // large radii get slow.
        let r2 = (r * r) as i64;
        for y in 0..h {
            if cancel.load(Ordering::Relaxed) {
                return Err(Error::Cancelled);
            }
            for x in 0..w {
                let i = y * w + x;
                if self.mask[i] != 0 {
                    continue;
                }
                let mut best: Option<(i64, usize)> = None;
                for ny in y.saturating_sub(r)..(y + r + 1).min(h) {
                    let o = near[ny * w + x];
                    let dy = ny as i64 - y as i64;
                    let d = i64::from(o).pow(2) + dy * dy;
                    if o != i8::MIN && d <= r2 && best.is_none_or(|(b, _)| d < b) {
                        best = Some((d, ny * w + (x as i64 + i64::from(o)) as usize));
                    }
                }
                if let Some((_, s)) = best {
                    self.rgb.copy_within(s * 3..s * 3 + 3, i * 3);
                }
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

    /// ceil(extent / gsd) per axis, less float noise (0.1 / 0.01 is not 11).
    pub fn size_px(&self) -> [u32; 2] {
        let a = self.area;
        [(a[2] - a[0]) / self.gsd, (a[3] - a[1]) / self.gsd].map(|n| (n - 1e-9).ceil() as u32)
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
            dolly_below: 0.0,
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

/// One orthophoto to write.
#[derive(Clone, Debug)]
pub struct OrthoRequest {
    pub frame: OrthoFrame,
    pub split: bool,
    pub gaps: u32,
    pub png: PathBuf,
    /// The report folder, `<stem>-report`.
    pub report: Option<PathBuf>,
    /// EPSG code for the report.
    pub crs: Option<u32>,
}

impl OrthoRequest {
    /// True when the request writes split tiles (asked for, or forced).
    pub fn splits(&self) -> bool {
        let [w, h] = self.frame.size_px();
        self.split || must_split(w, h)
    }

    pub fn outputs(&self) -> Vec<PixelRect> {
        let [w, h] = self.frame.size_px();
        output_tiles(w, h, self.splits())
    }

    /// `""`, or `_<row>_<col>` (1-based) for a split tile.
    fn suffix(&self, tile: PixelRect) -> String {
        if self.splits() {
            format!("_{}_{}", tile.y / SPLIT_TILE + 1, tile.x / SPLIT_TILE + 1)
        } else {
            String::new()
        }
    }

    /// The PNG of output tile `tile`.
    pub fn tile_png(&self, tile: PixelRect) -> PathBuf {
        let stem = self.png.file_stem().unwrap_or_default().to_string_lossy();
        self.png
            .with_file_name(format!("{stem}{}.png", self.suffix(tile)))
    }

    /// The coverage mask of output tile `tile`, in the report folder.
    pub fn tile_coverage(&self, tile: PixelRect) -> Option<PathBuf> {
        let report = self.report.as_ref()?;
        Some(report.join(format!("coverage{}.png", self.suffix(tile))))
    }
}

/// `<stem>-report` next to `png`.
pub fn report_folder(png: &Path) -> PathBuf {
    let stem = png.file_stem().unwrap_or_default().to_string_lossy();
    png.with_file_name(format!("{stem}-report"))
}

/// (png, pgw) per output tile, plus the report folder when `report`.
pub fn ortho_files(request: &OrthoRequest) -> Vec<PathBuf> {
    let mut files: Vec<PathBuf> = request
        .outputs()
        .into_iter()
        .flat_map(|tile| {
            let png = request.tile_png(tile);
            [png.clone(), png.with_extension("pgw")]
        })
        .collect();
    files.extend(request.report.clone());
    files
}

/// The first that already exists.
pub fn ortho_conflict(files: &[PathBuf]) -> Option<PathBuf> {
    files.iter().find(|path| path.exists()).cloned()
}

/// The clash message for `path`.
pub fn clash_text(path: &Path) -> String {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    format!("{name} already exists there. Choose another file.")
}

fn create_new(path: &Path) -> cirrus_core::Result<std::fs::File> {
    std::fs::File::create_new(path).map_err(|error| {
        if error.kind() == std::io::ErrorKind::AlreadyExists {
            Error::Invalid(clash_text(path))
        } else {
            error.into()
        }
    })
}

fn write_png(
    path: &Path,
    pixels: &[u8],
    rect: PixelRect,
    color: image::ExtendedColorType,
) -> cirrus_core::Result<()> {
    use image::ImageEncoder as _;
    let mut out = std::io::BufWriter::new(create_new(path)?);
    image::codecs::png::PngEncoder::new(&mut out)
        .write_image(pixels, rect.w, rect.h, color)
        .map_err(|error| Error::Invalid(error.to_string()))?;
    out.flush()?;
    Ok(())
}

/// Fills, writes `png` and its world file with create_new; returns covered
/// pixels. Removes what it wrote on any error.
pub fn write_output(
    mut raster: Raster,
    frame: &OrthoFrame,
    png: &Path,
    gaps: u32,
    coverage: Option<&Path>,
    cancel: &CancelToken,
) -> cirrus_core::Result<u64> {
    let covered = raster.covered();
    raster.fill_holes(gaps, cancel)?;
    let pgw = png.with_extension("pgw");
    let mut created: Vec<&Path> = Vec::new();
    let mut write = || -> cirrus_core::Result<()> {
        write_png(
            png,
            &raster.rgb,
            raster.rect,
            image::ExtendedColorType::Rgb8,
        )?;
        created.push(png);
        create_new(&pgw)?.write_all(frame.world_file(raster.rect).as_bytes())?;
        created.push(&pgw);
        if let Some(coverage) = coverage {
            let mask: Vec<u8> = raster.mask.iter().map(|&m| m * 255).collect();
            write_png(coverage, &mask, raster.rect, image::ExtendedColorType::L8)?;
        }
        Ok(())
    };
    let result = write();
    if result.is_err() {
        for path in created {
            let _ = std::fs::remove_file(path);
        }
    }
    result.map(|()| covered)
}

#[derive(Clone, Debug, Default)]
pub struct OrthoStats {
    pub points: u64,
    pub covered: u64,
    pub reduced_tiles: u32,
    /// Cloud name, level and its spacing (metres).
    pub levels: Vec<(String, u32, f64)>,
    /// Render, fill, write.
    pub timings: [Duration; 3],
}

/// Millimetres with up to 2 decimals, trailing zeros trimmed.
pub fn mm_text(metres: f64) -> String {
    let s = format!("{:.2}", metres * 1000.0);
    s.trim_end_matches('0').trim_end_matches('.').to_owned()
}

/// View, Plane, Frame, GSD, Level, Points, Size, Coverage, Tiles below
/// full detail, Render, Fill, Write.
pub fn ortho_report(request: &OrthoRequest, stats: &OrthoStats) -> OperationReport {
    let frame = &request.frame;
    let seconds = |d: Duration| format!("{:.2} s", d.as_secs_f64());
    let (view, plane) = match &frame.view {
        OrthoView::Top => ("Top plan".to_owned(), "—".to_owned()),
        OrthoView::Section { section, beyond } => (
            format!(
                "{} · {}",
                section.name,
                if *beyond {
                    "Beyond the plane"
                } else {
                    "Slab only"
                }
            ),
            section.plane_text(),
        ),
    };
    let [w, h] = frame.size_px();
    let total = (u64::from(w) * u64::from(h)).max(1);
    let levels = stats
        .levels
        .iter()
        .map(|(name, level, spacing)| format!("{name}: {level} ({} mm)", mm_text(*spacing)))
        .collect::<Vec<_>>()
        .join(", ");
    let mut metadata: Vec<(String, String)> = [
        ("View", view),
        ("Plane", plane),
        ("Frame", frame.frame_text()),
        ("GSD", format!("{} mm/px", mm_text(frame.gsd))),
        ("Level", levels),
        ("Points", crate::app::format_count(stats.points)),
        (
            "Size",
            format!(
                "{} x {} px",
                crate::app::format_count(u64::from(w)),
                crate::app::format_count(u64::from(h))
            ),
        ),
        (
            "Coverage",
            format!("{:.1} %", stats.covered as f64 * 100.0 / total as f64),
        ),
        ("Tiles below full detail", stats.reduced_tiles.to_string()),
        ("Render", seconds(stats.timings[0])),
        ("Fill", seconds(stats.timings[1])),
        ("Write", seconds(stats.timings[2])),
    ]
    .into_iter()
    .map(|(key, value)| (key.to_owned(), value))
    .collect();
    metadata.splice(3..3, crate::report::crs_row(request.crs));
    let title = request
        .png
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned();
    OperationReport {
        title,
        metadata,
        blocks: Vec::new(),
    }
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
    fn size_px_ignores_float_noise() {
        let f = OrthoFrame {
            view: OrthoView::Top,
            area: [1.0, 0.0, 1.1, 0.07],
            gsd: 0.01,
        };
        assert_eq!(f.size_px(), [10, 7]);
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

    #[test]
    fn fill_radius_is_euclidean() {
        let mut r = Raster::new(rect(3, 3));
        put(&mut r, 0, [0, 0, 255]);
        r.fill_holes(2, &token()).unwrap();
        for (x, y, filled) in [(2, 0, true), (1, 1, true), (2, 1, false), (2, 2, false)] {
            let i = (y * 3 + x) * 3;
            assert_eq!(r.rgb[i] == 0, filled, "({x}, {y})");
        }
    }

    fn request(dir: &Path, frame: OrthoFrame, split: bool) -> OrthoRequest {
        let png = dir.join("plan.png");
        OrthoRequest {
            frame,
            split,
            gaps: 0,
            report: Some(report_folder(&png)),
            png,
            crs: None,
        }
    }

    #[test]
    fn write_output_writes_png_pgw_and_coverage() {
        let dir = tempfile::tempdir().unwrap();
        let frame = top_frame();
        let mut raster = Raster::new(rect(3, 2));
        put(&mut raster, 4, [10, 20, 30]);
        let (png, coverage) = (dir.path().join("plan.png"), dir.path().join("coverage.png"));
        let covered = write_output(raster, &frame, &png, 0, Some(&coverage), &token()).unwrap();
        assert_eq!(covered, 1);
        let image = image::open(&png).unwrap();
        assert_eq!(image.color(), image::ColorType::Rgb8);
        assert_eq!((image.width(), image.height()), (3, 2));
        assert_eq!(
            std::fs::read_to_string(dir.path().join("plan.pgw")).unwrap(),
            frame.world_file(rect(3, 2))
        );
        let mask = image::open(&coverage).unwrap();
        assert_eq!(mask.color(), image::ColorType::L8);
        let bytes = mask.into_luma8().into_raw();
        assert_eq!(bytes.iter().filter(|&&b| b == 255).count(), 1);
        assert_eq!(bytes[4], 255);
    }

    #[test]
    fn write_output_refuses_an_existing_png() {
        let dir = tempfile::tempdir().unwrap();
        let png = dir.path().join("plan.png");
        std::fs::write(&png, "").unwrap();
        let error = write_output(
            Raster::new(rect(3, 2)),
            &top_frame(),
            &png,
            0,
            None,
            &token(),
        )
        .unwrap_err();
        assert_eq!(
            error.to_string(),
            "plan.png already exists there. Choose another file."
        );
        assert!(!dir.path().join("plan.pgw").exists());
    }

    #[test]
    fn ortho_files_name_split_tiles() {
        let dir = Path::new("out");
        let frame = OrthoFrame {
            view: OrthoView::Top,
            area: [0.0, 0.0, 20_000.0, 9_000.0],
            gsd: 1.0,
        };
        let names: Vec<String> = ortho_files(&request(dir, frame, true))
            .iter()
            .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
            .collect();
        let mut want = Vec::new();
        for row in 1..=2 {
            for col in 1..=3 {
                want.push(format!("plan_{row}_{col}.png"));
                want.push(format!("plan_{row}_{col}.pgw"));
            }
        }
        want.push("plan-report".to_owned());
        assert_eq!(names, want);
    }

    #[test]
    fn report_states_coverage() {
        let frame = OrthoFrame {
            view: OrthoView::Top,
            area: [0.0, 0.0, 250.0, 4.0],
            gsd: 1.0,
        };
        let stats = OrthoStats {
            covered: 942,
            ..Default::default()
        };
        let report = ortho_report(&request(Path::new("out"), frame, false), &stats);
        let coverage = report.metadata.iter().find(|(k, _)| k == "Coverage");
        assert_eq!(coverage.map(|(_, v)| v.as_str()), Some("94.2 %"));
    }

    #[test]
    fn ortho_report_states_the_crs() {
        let frame = OrthoFrame {
            view: OrthoView::Top,
            area: [0.0, 0.0, 4.0, 4.0],
            gsd: 1.0,
        };
        let request = OrthoRequest {
            crs: Some(25829),
            ..request(Path::new("out"), frame, false)
        };
        let report = ortho_report(&request, &OrthoStats::default());
        let keys: Vec<_> = report.metadata.iter().map(|(k, _)| k.as_str()).collect();
        let at = keys.iter().position(|k| *k == "Frame").unwrap();
        assert_eq!(
            report.metadata[at + 1],
            ("CRS".to_owned(), "EPSG:25829".to_owned())
        );
    }
}
