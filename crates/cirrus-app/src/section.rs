//! Sections: a horizontal or vertical slab that clips the view.

use cirrus_core::section::Segment;
use cirrus_core::Aabb;
use cirrus_render::ClipBox;
use glam::DVec3;
use serde::{Deserialize, Serialize};

pub const MIN_THICKNESS: f64 = 0.001;
pub const DEFAULT_TOLERANCE: f64 = 0.01;
pub const DEFAULT_MIN_LENGTH: f64 = 0.20;

fn default_tolerance() -> f64 {
    DEFAULT_TOLERANCE
}

fn default_min_length() -> f64 {
    DEFAULT_MIN_LENGTH
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SectionKind {
    Horizontal,
    Vertical,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Section {
    pub id: u64,
    pub name: String,
    /// Unix seconds, UTC.
    pub created: i64,
    pub kind: SectionKind,
    /// Horizontal: a point on the plane (z = height). Vertical: pick A.
    pub origin: [f64; 3],
    /// Vertical: direction A to B about Z, radians. 0 for horizontal.
    pub yaw: f64,
    pub thickness: f64,
    /// Vertical: |AB|. 0 for horizontal.
    pub length: f64,
    pub flip: bool,
    pub applied: bool,
    /// Last extracted point count; `None` until it is extracted.
    #[serde(default)]
    pub points: Option<u64>,
    /// Lines fitted to the last extraction, in the drawing frame (`uv_rows`).
    #[serde(default)]
    pub lines: Vec<Segment>,
    /// Line fit tolerance, metres.
    #[serde(default = "default_tolerance")]
    pub tolerance: f64,
    /// Shortest fitted line kept, metres.
    #[serde(default = "default_min_length")]
    pub min_length: f64,
}

impl Section {
    pub fn horizontal(point: DVec3, thickness: f64) -> Section {
        Section {
            id: 0,
            name: String::new(),
            created: 0,
            kind: SectionKind::Horizontal,
            origin: point.to_array(),
            yaw: 0.0,
            thickness,
            length: 0.0,
            flip: false,
            applied: false,
            points: None,
            lines: Vec::new(),
            tolerance: DEFAULT_TOLERANCE,
            min_length: DEFAULT_MIN_LENGTH,
        }
    }

    /// `None` when A and B are less than 1 mm apart in plan.
    pub fn vertical(a: DVec3, b: DVec3, thickness: f64) -> Option<Section> {
        let (dx, dy) = (b.x - a.x, b.y - a.y);
        let length = dx.hypot(dy);
        if length.is_nan() || length < 0.001 {
            return None;
        }
        Some(Section {
            kind: SectionKind::Vertical,
            origin: a.to_array(),
            yaw: dy.atan2(dx),
            length,
            ..Section::horizontal(a, thickness)
        })
    }

    /// Unit normal toward the view side.
    pub fn normal(&self) -> DVec3 {
        match self.kind {
            SectionKind::Horizontal => DVec3::Z,
            SectionKind::Vertical => {
                let normal = DVec3::new(-self.yaw.sin(), self.yaw.cos(), 0.0);
                if self.flip {
                    -normal
                } else {
                    normal
                }
            }
        }
    }

    /// The slab as a world-frame box over `scene`, grown by 1 m.
    pub fn clip_box(&self, scene: Aabb) -> ClipBox {
        let grown = |axis: usize| (scene.min[axis] - 1.0, scene.max[axis] + 1.0);
        let half = self.thickness / 2.0;
        let (min, max) = match self.kind {
            SectionKind::Horizontal => {
                let (x0, x1) = grown(0);
                let (y0, y1) = grown(1);
                let z = self.origin[2];
                ([x0, y0, z - half], [x1, y1, z + half])
            }
            SectionKind::Vertical => {
                let origin = DVec3::from_array(self.origin);
                let along = DVec3::new(self.yaw.cos(), self.yaw.sin(), 0.0);
                let (z0, z1) = grown(2);
                let centre = origin + along * (self.length / 2.0);
                let centre = DVec3::new(centre.x, centre.y, (z0 + z1) / 2.0);
                let half = DVec3::new(self.length / 2.0, half, (z1 - z0) / 2.0);
                ((centre - half).to_array(), (centre + half).to_array())
            }
        };
        ClipBox {
            bounds: Aabb::new(min, max),
            yaw: self.yaw,
            keep_inside: true,
            active: true,
            shown: false,
            fade: 1.0,
        }
    }

    /// Vertical frame origin and u axis: u runs left to right as seen from the
    /// view side, so the origin is A when flipped, else B.
    fn frame(&self) -> (DVec3, DVec3) {
        let (sin, cos) = self.yaw.sin_cos();
        let along = DVec3::new(cos, sin, 0.0);
        let a = DVec3::from_array(self.origin);
        if self.flip {
            (a, along)
        } else {
            (a + along * self.length, -along)
        }
    }

    /// Rows mapping world to the drawing frame (u, v): horizontal u = x,
    /// v = y; vertical u = distance along the line from the end on the left
    /// as seen from the view side (A when flipped, else B), v = z.
    pub fn uv_rows(&self) -> [[f64; 4]; 2] {
        match self.kind {
            SectionKind::Horizontal => [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0]],
            SectionKind::Vertical => {
                let (o, d) = self.frame();
                [[d.x, d.y, 0.0, -d.dot(o)], [0.0, 0.0, 1.0, 0.0]]
            }
        }
    }

    /// The world point of `uv`; a horizontal section puts it at its height.
    pub fn uv_to_world(&self, uv: [f64; 2]) -> DVec3 {
        match self.kind {
            SectionKind::Horizontal => DVec3::new(uv[0], uv[1], self.origin[2]),
            SectionKind::Vertical => {
                let (o, d) = self.frame();
                DVec3::new(o.x + d.x * uv[0], o.y + d.y * uv[0], uv[1])
            }
        }
    }

    /// The drawing frame (spec 7.1), as the report and DXF comments state it.
    pub fn frame_text(&self) -> String {
        match self.kind {
            SectionKind::Horizontal => "u = world X, v = world Y".to_owned(),
            SectionKind::Vertical => {
                let (o, d) = self.frame();
                let end = if self.flip { 'A' } else { 'B' };
                let (x, y, z) = (o.x, o.y, self.origin[2]);
                let (dx, dy) = (d.x + 0.0, d.y + 0.0); // +0.0 turns -0 into 0
                format!(
                    "u = distance along the line from {end} ({x:.3}, {y:.3}, {z:.3}) towards ({dx:.3}, {dy:.3}, 0), left to right from the view side, v = world Z"
                )
            }
        }
    }

    /// Everything on the far side of the plane: horizontal, z from the scene
    /// minimum - 1 m to the plane; vertical, from the plane away from the view
    /// side to the scene bounds, along A..B, z over the grown scene.
    pub fn beyond_box(&self, scene: Aabb) -> ClipBox {
        let grown = |axis: usize| (scene.min[axis] - 1.0, scene.max[axis] + 1.0);
        let (min, max) = match self.kind {
            SectionKind::Horizontal => {
                let (x0, x1) = grown(0);
                let (y0, y1) = grown(1);
                ([x0, y0, scene.min[2] - 1.0], [x1, y1, self.origin[2]])
            }
            SectionKind::Vertical => {
                let origin = DVec3::from_array(self.origin);
                let along = DVec3::new(self.yaw.cos(), self.yaw.sin(), 0.0);
                let side = DVec3::new(-self.yaw.sin(), self.yaw.cos(), 0.0);
                // Depth along `side`, from the plane to the far scene corner.
                let depths = (0..8).map(|i| {
                    let corner = DVec3::new(
                        scene.min[0] + (scene.max[0] - scene.min[0]) * f64::from(i & 1),
                        scene.min[1] + (scene.max[1] - scene.min[1]) * f64::from((i >> 1) & 1),
                        0.0,
                    );
                    side.dot(corner - origin)
                });
                let (lo, hi) =
                    depths.fold((0.0_f64, 0.0_f64), |(lo, hi), d| (lo.min(d), hi.max(d)));
                // `side` points to the view side unless flipped.
                let (d0, d1) = if self.flip {
                    (0.0, hi + 1.0)
                } else {
                    (lo - 1.0, 0.0)
                };
                let (z0, z1) = grown(2);
                let centre = origin + along * (self.length / 2.0) + side * ((d0 + d1) / 2.0);
                let centre = DVec3::new(centre.x, centre.y, (z0 + z1) / 2.0);
                let half = DVec3::new(self.length / 2.0, (d1 - d0) / 2.0, (z1 - z0) / 2.0);
                ((centre - half).to_array(), (centre + half).to_array())
            }
        };
        ClipBox {
            bounds: Aabb::new(min, max),
            yaw: self.yaw,
            keep_inside: true,
            active: true,
            shown: false,
            fade: 1.0,
        }
    }

    /// "z = 3.200 m" or "A (x, y, z), direction (dx, dy, 0), length L m".
    pub fn plane_text(&self) -> String {
        let [x, y, z] = self.origin;
        match self.kind {
            SectionKind::Horizontal => format!("z = {z:.3} m"),
            SectionKind::Vertical => {
                let (dy, dx) = self.yaw.sin_cos();
                format!(
                    "A ({x:.3}, {y:.3}, {z:.3}), direction ({dx:.3}, {dy:.3}, 0), length {:.3} m",
                    self.length
                )
            }
        }
    }

    /// A copy with the plane moved along its normal.
    pub fn moved(&self, distance: f64) -> Section {
        let mut moved = self.clone();
        moved.origin = (DVec3::from_array(self.origin) + self.normal() * distance).to_array();
        moved
    }

    pub fn check(&self) -> Result<(), String> {
        let finite = self.origin.iter().all(|v| v.is_finite())
            && self.yaw.is_finite()
            && self.thickness.is_finite()
            && self.length.is_finite()
            && self.tolerance.is_finite()
            && self.min_length.is_finite();
        if !finite {
            return Err("a value is not finite".to_owned());
        }
        if self.thickness <= 0.0 {
            return Err("thickness must be above 0".to_owned());
        }
        if self.length < 0.0 {
            return Err("length must not be negative".to_owned());
        }
        if self.tolerance <= 0.0 {
            return Err("tolerance must be above 0".to_owned());
        }
        if self.min_length < 0.0 {
            return Err("min length must not be negative".to_owned());
        }
        Ok(())
    }
}

/// `count` copies of `first`, each `step` further along its normal.
pub fn series(first: &Section, step: f64, count: u32) -> Vec<Section> {
    (0..count)
        .map(|i| first.moved(f64::from(i) * step))
        .collect()
}

/// `Section N` with the lowest unused N.
pub fn next_section_name(sections: &[Section]) -> String {
    let number = (1..)
        .find(|n| !sections.iter().any(|s| s.name == format!("Section {n}")))
        .unwrap_or(1);
    format!("Section {number}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f64::consts::FRAC_PI_2;

    fn near(a: f64, b: f64) {
        assert!((a - b).abs() < 1e-9, "{a} != {b}");
    }

    #[test]
    fn series_steps_along_the_normal() {
        let flat = series(
            &Section::horizontal(DVec3::new(0.0, 0.0, 1.0), 0.05),
            0.5,
            3,
        );
        for (s, z) in flat.iter().zip([1.0, 1.5, 2.0]) {
            near(s.origin[2], z);
        }
        let mut v = Section::vertical(DVec3::ZERO, DVec3::X, 0.05).unwrap();
        v.flip = true;
        for (s, y) in series(&v, 0.5, 3).iter().zip([0.0, -0.5, -1.0]) {
            near(s.origin[1], y);
        }
    }

    #[test]
    fn section_clip_box_spans_the_scene() {
        let scene = Aabb::new([0.0; 3], [10.0, 4.0, 3.0]);
        let flat = Section::horizontal(DVec3::new(5.0, 2.0, 1.2), 0.05).clip_box(scene);
        for (got, want) in flat.bounds.min.iter().zip([-1.0, -1.0, 1.175]) {
            near(*got, want);
        }
        for (got, want) in flat.bounds.max.iter().zip([11.0, 5.0, 1.225]) {
            near(*got, want);
        }
        assert_eq!(flat.yaw, 0.0);
        assert!(flat.keep_inside && flat.active && !flat.shown);
        let upright = Section::vertical(DVec3::new(1.0, 1.0, 0.0), DVec3::new(1.0, 5.0, 0.0), 0.05)
            .unwrap()
            .clip_box(scene);
        near(upright.yaw, FRAC_PI_2);
        let b = upright.bounds;
        for axis in 0..3 {
            let centre = (b.min[axis] + b.max[axis]) / 2.0;
            let half = (b.max[axis] - b.min[axis]) / 2.0;
            near(centre, [1.0, 3.0, 1.5][axis]);
            near(half, [2.0, 0.025, 2.5][axis]);
        }
    }

    #[test]
    fn beyond_box_starts_at_the_plane() {
        let scene = Aabb::new([-5.0, -5.0, 0.0], [5.0, 5.0, 3.0]);
        let flat = Section::horizontal(DVec3::new(0.0, 0.0, 1.0), 0.05).beyond_box(scene);
        near(flat.bounds.min[2], -1.0);
        near(flat.bounds.max[2], 1.0);
        let keeps = |b: &ClipBox, p: [f64; 3]| {
            let c = [0, 1, 2].map(|i| (b.bounds.min[i] + b.bounds.max[i]) / 2.0);
            {
                let (s, co) = b.yaw.sin_cos();
                let (dx, dy) = (p[0] - c[0], p[1] - c[1]);
                let local = [co * dx + s * dy, -s * dx + co * dy, p[2] - c[2]];
                (0..3).all(|i| local[i].abs() <= (b.bounds.max[i] - b.bounds.min[i]) / 2.0)
            }
        };
        let upright = Section::vertical(DVec3::ZERO, DVec3::new(4.0, 0.0, 0.0), 0.05).unwrap();
        let b = upright.beyond_box(scene);
        assert!(keeps(&b, [2.0, -2.0, 1.0]));
        assert!(!keeps(&b, [2.0, 0.5, 1.0]));
        assert!(!keeps(&b, [5.0, -2.0, 1.0]));
        let flipped = Section {
            flip: true,
            ..upright
        };
        let b = flipped.beyond_box(scene);
        assert!(keeps(&b, [2.0, 2.0, 1.0]));
        assert!(!keeps(&b, [2.0, -0.5, 1.0]));
    }

    #[test]
    fn vertical_normal_points_left_and_flips() {
        let (a, b) = (DVec3::ZERO, DVec3::X);
        let mut section = Section::vertical(a, b, 0.05).unwrap();
        assert!(section.normal().abs_diff_eq(DVec3::Y, 1e-12));
        section.flip = true;
        assert!(section.normal().abs_diff_eq(-DVec3::Y, 1e-12));
        assert!(Section::vertical(a, a, 0.05).is_none());
    }

    #[test]
    fn uv_rows_follow_the_drawing_frame() {
        let uv = |s: &Section, p: [f64; 3]| {
            s.uv_rows()
                .map(|r| r[0] * p[0] + r[1] * p[1] + r[2] * p[2] + r[3])
        };
        let upright =
            Section::vertical(DVec3::new(1.0, 1.0, 0.0), DVec3::new(1.0, 5.0, 0.0), 0.05).unwrap();
        near(uv(&upright, [1.0, 4.0, 0.0])[0], 1.0);
        let [u, v] = uv(&upright, [1.0, 3.0, 2.0]);
        near(u, 2.0);
        near(v, 2.0);
        assert!(upright
            .uv_to_world([1.0, 0.0])
            .abs_diff_eq(DVec3::new(1.0, 4.0, 0.0), 1e-12));
        let mut flipped = upright.clone();
        flipped.flip = true;
        near(uv(&flipped, [1.0, 4.0, 0.0])[0], 3.0);
        let flat = Section::horizontal(DVec3::new(0.0, 0.0, 1.2), 0.05);
        assert_eq!(uv(&flat, [4.0, 5.0, 6.0]), [4.0, 5.0]);
        assert_eq!(flat.uv_to_world([4.0, 5.0]), DVec3::new(4.0, 5.0, 1.2));
    }

    #[test]
    fn old_sections_load_with_fit_defaults() {
        let json = r#"{"id":1,"name":"Section 1","created":0,"kind":"horizontal",
            "origin":[0.0,0.0,1.0],"yaw":0.0,"thickness":0.05,"length":0.0,
            "flip":false,"applied":false}"#;
        let mut section: Section = serde_json::from_str(json).unwrap();
        assert!(section.lines.is_empty());
        assert_eq!(section.tolerance, 0.01);
        assert_eq!(section.min_length, 0.20);
        assert!(section.check().is_ok());
        section.tolerance = 0.0;
        assert!(section.check().is_err());
    }

    #[test]
    fn frame_text_states_the_frame() {
        let horizontal = Section::horizontal(DVec3::ZERO, 0.1);
        assert_eq!(horizontal.frame_text(), "u = world X, v = world Y");
        let a = DVec3::new(1.0, 2.0, 3.0);
        let vertical = Section::vertical(a, a + DVec3::X, 0.1).unwrap();
        assert!(vertical
            .frame_text()
            .contains("from B (2.000, 2.000, 3.000) towards (-1.000, 0.000, 0)"));
        let flipped = Section {
            flip: true,
            ..vertical
        };
        assert!(flipped
            .frame_text()
            .contains("from A (1.000, 2.000, 3.000) towards (1.000, 0.000, 0)"));
    }

    #[test]
    fn frame_reads_left_to_right_from_the_view_side() {
        for yaw in [0.0_f64, 1.0, -2.5] {
            for flip in [false, true] {
                let a = DVec3::new(1.0, 2.0, 3.0);
                let b = a + DVec3::new(yaw.cos(), yaw.sin(), 0.0) * 4.0;
                let s = Section {
                    flip,
                    ..Section::vertical(a, b, 0.1).unwrap()
                };
                let n = s.normal();
                let yc = n.y.atan2(n.x);
                let right = DVec3::new(-yc.sin(), yc.cos(), 0.0);
                let step = s.uv_to_world([1.0, 0.0]) - s.uv_to_world([0.0, 0.0]);
                assert!((right.dot(step) - 1.0).abs() < 1e-12, "{yaw} {flip}");
            }
        }
    }

    #[test]
    fn next_section_name_takes_the_lowest_free_number() {
        let named = |name: &str| Section {
            name: name.to_owned(),
            ..Section::horizontal(DVec3::ZERO, 0.05)
        };
        assert_eq!(next_section_name(&[]), "Section 1");
        let list = [named("Section 1"), named("Section 3")];
        assert_eq!(next_section_name(&list), "Section 2");
    }
}
