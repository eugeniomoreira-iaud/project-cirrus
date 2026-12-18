//! Geometric labels for detected planes: Wall, Floor, Ceiling or Roof, by
//! tilt and by what lies above and below each level plane.

use crate::planes::DetectedPlane;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Label {
    Wall,
    Floor,
    Ceiling,
    Roof,
}

impl Label {
    pub const ALL: [Label; 4] = [Label::Wall, Label::Floor, Label::Ceiling, Label::Roof];

    pub fn name(self) -> &'static str {
        match self {
            Label::Wall => "Wall",
            Label::Floor => "Floor",
            Label::Ceiling => "Ceiling",
            Label::Roof => "Roof",
        }
    }
}

/// Tilt over this is a wall, degrees.
pub const WALL_TILT: f64 = 80.0;
/// Tilt from this is a roof, degrees.
pub const ROOF_TILT: f64 = 10.0;
/// A hull vertex this far over a level plane covers it, m.
pub const COVER: f64 = 0.5;
/// A level plane this far over another is a ceiling, m.
pub const STOREY: f64 = 1.8;
/// Footprints overlap when they share more than this in x and y, m.
pub const OVERLAP: f64 = 0.1;

const EPS: f64 = 1e-9;

/// Tilt in degrees, 0 level, 90 vertical.
pub fn tilt(plane: &DetectedPlane) -> f64 {
    plane.plane.normal[2].abs().min(1.0).acos().to_degrees()
}

/// Plan bounding rectangle of the hull: `[x0, x1, y0, y1]`.
fn footprint(p: &DetectedPlane) -> [f64; 4] {
    let mut r = [f64::MAX, f64::MIN, f64::MAX, f64::MIN];
    for v in &p.hull {
        r = [
            r[0].min(v[0]),
            r[1].max(v[0]),
            r[2].min(v[1]),
            r[3].max(v[1]),
        ];
    }
    r
}

fn overlap(a: &[f64; 4], b: &[f64; 4]) -> bool {
    a[1].min(b[1]) - a[0].max(b[0]) > OVERLAP && a[3].min(b[3]) - a[2].max(b[2]) > OVERLAP
}

/// One label per plane: wall over 80°, roof 10–80° or nothing above,
/// ceiling 1.8 m or more over the level below, otherwise floor.
pub fn label_planes(planes: &[DetectedPlane]) -> Vec<Label> {
    let tilts: Vec<f64> = planes.iter().map(tilt).collect();
    let rects: Vec<[f64; 4]> = planes.iter().map(footprint).collect();
    let level: Vec<bool> = tilts.iter().map(|&t| t < ROOF_TILT).collect();
    // ponytail: O(n²) over all pairs, a plan grid if 10k-plane runs appear.
    (0..planes.len())
        .map(|i| {
            if tilts[i] > WALL_TILT {
                return Label::Wall;
            }
            if !level[i] {
                return Label::Roof;
            }
            let z = planes[i].plane.centre[2];
            let mut covered = false;
            let mut below = f64::MIN;
            for j in (0..planes.len()).filter(|&j| j != i && tilts[j] <= WALL_TILT) {
                if !overlap(&rects[i], &rects[j]) {
                    continue;
                }
                covered |= planes[j].hull.iter().any(|v| v[2] > z + COVER + EPS);
                let zj = planes[j].plane.centre[2];
                if level[j] && zj < z {
                    below = below.max(zj);
                }
            }
            if !covered {
                Label::Roof
            } else if below > f64::MIN && z - below >= STOREY - EPS {
                Label::Ceiling
            } else {
                Label::Floor
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plane::Plane;

    /// Rectangle `[x0, x1] × [y0, y1]` at height `z`, level.
    fn level(z: f64, x: [f64; 2], y: [f64; 2]) -> DetectedPlane {
        let hull = vec![
            [x[0], y[0], z],
            [x[1], y[0], z],
            [x[1], y[1], z],
            [x[0], y[1], z],
        ];
        plane(
            [(x[0] + x[1]) / 2.0, (y[0] + y[1]) / 2.0, z],
            [0.0, 0.0, 1.0],
            hull,
        )
    }

    fn plane(centre: [f64; 3], normal: [f64; 3], hull: Vec<[f64; 3]>) -> DetectedPlane {
        DetectedPlane {
            plane: Plane {
                centre,
                normal,
                axes: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
                spread: [1.0, 1.0],
                rms: 0.0,
                count: 100,
            },
            hull,
            box_centre: centre,
            half: [1.0; 3],
            area: 1.0,
        }
    }

    /// Plane tilted `deg` about the x axis, footprint 2 × 2 at the origin.
    fn tilted(deg: f64) -> DetectedPlane {
        let (s, c) = deg.to_radians().sin_cos();
        let hull = vec![[-1.0, -1.0, 0.0], [1.0, -1.0, 0.0], [1.0, 1.0, 0.0]];
        plane([0.0; 3], [0.0, -s, c], hull)
    }

    fn wall(x: f64, y: [f64; 2], top: f64) -> DetectedPlane {
        let hull = vec![
            [x, y[0], 0.0],
            [x, y[1], 0.0],
            [x, y[1], top],
            [x, y[0], top],
        ];
        plane([x, (y[0] + y[1]) / 2.0, top / 2.0], [1.0, 0.0, 0.0], hull)
    }

    #[test]
    fn tilt_bounds() {
        let got = label_planes(&[tilted(81.0), tilted(79.0), tilted(11.0), tilted(9.0)]);
        assert_eq!(got, [Label::Wall, Label::Roof, Label::Roof, Label::Roof]);
    }

    #[test]
    fn storey_gap() {
        let (x, y) = ([0.0, 4.0], [0.0, 4.0]);
        let top = |gap| [level(0.0, x, y), level(gap, x, y), level(gap + 1.0, x, y)];
        assert_eq!(label_planes(&top(1.79))[..2], [Label::Floor, Label::Floor]);
        assert_eq!(label_planes(&top(1.8))[..2], [Label::Floor, Label::Ceiling]);
    }

    #[test]
    fn roof_clearance() {
        let (x, y) = ([0.0, 4.0], [0.0, 4.0]);
        let got = label_planes(&[level(0.0, x, y), level(0.5, x, y)]);
        assert_eq!(got[0], Label::Roof);
        let got = label_planes(&[level(0.0, x, y), level(0.6, x, y)]);
        assert_ne!(got[0], Label::Roof);
    }

    #[test]
    fn walls_do_not_cover() {
        let slab = level(0.0, [0.0, 4.0], [0.0, 4.0]);
        let planes = [
            slab,
            wall(0.0, [0.0, 4.0], 3.0),
            wall(4.0, [0.0, 4.0], 3.0),
            wall(2.0, [0.0, 4.0], 3.0),
            wall(1.0, [0.0, 4.0], 3.0),
        ];
        assert_eq!(label_planes(&planes)[0], Label::Roof);
    }

    #[test]
    fn small_overlap_is_none() {
        let got = label_planes(&[
            level(0.0, [0.0, 4.0], [0.0, 4.0]),
            level(3.0, [3.95, 8.0], [0.0, 4.0]),
        ]);
        assert_eq!(got, [Label::Roof, Label::Roof]);
    }

    #[test]
    fn thousand_planes_quickly() {
        let mut planes = Vec::new();
        for i in 0..10 {
            for j in 0..10 {
                for k in 0..10 {
                    let (x, y) = (i as f64 * 2.0, j as f64 * 2.0);
                    planes.push(level(k as f64 * 3.0, [x, x + 1.0], [y, y + 1.0]));
                }
            }
        }
        let t = std::time::Instant::now();
        let got = label_planes(&planes);
        let seconds = t.elapsed().as_secs_f64();
        eprintln!("label_planes: 1000 planes in {:.1} ms", seconds * 1e3);
        assert!(seconds < 1.0);
        assert_eq!(got.iter().filter(|&&l| l == Label::Roof).count(), 100);
    }
}
