//! Synthetic point-cloud fixture writers shared by the integration tests.
//! Each test binary uses a subset, so unused items are expected here.
#![allow(dead_code)]

use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::Path;

use e57::{E57Writer, Quaternion, Record, RecordValue, Transform};
use nebula_core::Aabb;

pub mod synth;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TestPoint {
    pub xyz: [f64; 3],
    pub rgb: [u16; 3],
    pub intensity: u16,
}

pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Rng {
        Rng(if seed == 0 {
            0x9E37_79B9_7F4A_7C15
        } else {
            seed
        })
    }

    fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    pub fn next_unit(&mut self) -> f64 {
        (self.next_u64() >> 11) as f64 / (1u64 << 53) as f64
    }
}

pub fn random_cloud(n: usize, seed: u64, bbox: Aabb) -> Vec<TestPoint> {
    let mut rng = Rng::new(seed);
    let size = bbox.size();
    let mut pts = Vec::with_capacity(n);
    for _ in 0..n {
        let xyz = [
            bbox.min[0] + rng.next_unit() * size[0],
            bbox.min[1] + rng.next_unit() * size[1],
            bbox.min[2] + rng.next_unit() * size[2],
        ];
        let rgb = [
            (rng.next_u64() & 0xFFFF) as u16,
            (rng.next_u64() & 0xFFFF) as u16,
            (rng.next_u64() & 0xFFFF) as u16,
        ];
        let intensity = (rng.next_u64() & 0xFFFF) as u16;
        pts.push(TestPoint {
            xyz,
            rgb,
            intensity,
        });
    }
    pts
}

pub fn bbox_of(pts: &[TestPoint]) -> ([f64; 3], [f64; 3]) {
    let mut min = [f64::INFINITY; 3];
    let mut max = [f64::NEG_INFINITY; 3];
    for p in pts {
        for a in 0..3 {
            if p.xyz[a] < min[a] {
                min[a] = p.xyz[a];
            }
            if p.xyz[a] > max[a] {
                max[a] = p.xyz[a];
            }
        }
    }
    (min, max)
}

pub fn write_las(path: &Path, pts: &[TestPoint]) {
    write_las_impl(path, pts, false);
}

pub fn write_laz(path: &Path, pts: &[TestPoint]) {
    write_las_impl(path, pts, true);
}

fn write_las_impl(path: &Path, pts: &[TestPoint], compressed: bool) {
    let (min, _max) = bbox_of(pts);
    let mut builder = las::Builder::from((1, 4));
    builder.point_format = las::point::Format::new(2).expect("las point format 2");
    builder.point_format.is_compressed = compressed;
    builder.transforms = las::Vector {
        x: las::Transform {
            scale: 0.001,
            offset: min[0],
        },
        y: las::Transform {
            scale: 0.001,
            offset: min[1],
        },
        z: las::Transform {
            scale: 0.001,
            offset: min[2],
        },
    };
    let header = builder.into_header().expect("las header");
    let mut writer = las::Writer::from_path(path, header).expect("open las writer");
    for p in pts {
        let point = las::Point {
            x: p.xyz[0],
            y: p.xyz[1],
            z: p.xyz[2],
            intensity: p.intensity,
            color: Some(las::Color {
                red: p.rgb[0],
                green: p.rgb[1],
                blue: p.rgb[2],
            }),
            ..Default::default()
        };
        writer.write_point(point).expect("write las point");
    }
    writer.close().expect("close las writer");
}

pub fn write_e57(path: &Path, pts: &[TestPoint], pose: Option<Transform>) {
    let mut writer = E57Writer::from_file(path, "nebula-test-file").expect("open e57 writer");
    write_e57_scan(&mut writer, pts, pose, "nebula-test-scan-0");
    writer.finalize().expect("finalize e57 file");
}

pub fn write_e57_two_scans(path: &Path, a: &[TestPoint], b: &[TestPoint]) {
    let mut writer = E57Writer::from_file(path, "nebula-test-file").expect("open e57 writer");
    write_e57_scan(&mut writer, a, None, "nebula-test-scan-0");
    write_e57_scan(&mut writer, b, None, "nebula-test-scan-1");
    writer.finalize().expect("finalize e57 file");
}

fn write_e57_scan(
    writer: &mut E57Writer<File>,
    pts: &[TestPoint],
    pose: Option<Transform>,
    guid: &str,
) {
    let prototype = vec![
        Record::CARTESIAN_X_F64,
        Record::CARTESIAN_Y_F64,
        Record::CARTESIAN_Z_F64,
        Record::COLOR_RED_U8,
        Record::COLOR_GREEN_U8,
        Record::COLOR_BLUE_U8,
        Record::INTENSITY_U16,
    ];
    let mut pcw = writer
        .add_pointcloud(guid, prototype)
        .expect("add e57 pointcloud");
    pcw.set_transform(pose.clone());
    for p in pts {
        let local = match &pose {
            Some(t) => inverse_pose(t, p.xyz),
            None => p.xyz,
        };
        pcw.add_point(vec![
            RecordValue::Double(local[0]),
            RecordValue::Double(local[1]),
            RecordValue::Double(local[2]),
            RecordValue::Integer((p.rgb[0] >> 8) as i64),
            RecordValue::Integer((p.rgb[1] >> 8) as i64),
            RecordValue::Integer((p.rgb[2] >> 8) as i64),
            RecordValue::Integer(p.intensity as i64),
        ])
        .expect("add e57 point");
    }
    pcw.finalize().expect("finalize e57 pointcloud");
}

fn inverse_pose(t: &Transform, global: [f64; 3]) -> [f64; 3] {
    let d = [
        global[0] - t.translation.x,
        global[1] - t.translation.y,
        global[2] - t.translation.z,
    ];
    let conj = Quaternion {
        w: t.rotation.w,
        x: -t.rotation.x,
        y: -t.rotation.y,
        z: -t.rotation.z,
    };
    rotate(&conj, d)
}

fn rotate(q: &Quaternion, v: [f64; 3]) -> [f64; 3] {
    let (w, x, y, z) = (q.w, q.x, q.y, q.z);
    let ux = 2.0 * (y * v[2] - z * v[1]);
    let uy = 2.0 * (z * v[0] - x * v[2]);
    let uz = 2.0 * (x * v[1] - y * v[0]);
    [
        v[0] + w * ux + (y * uz - z * uy),
        v[1] + w * uy + (z * ux - x * uz),
        v[2] + w * uz + (x * uy - y * ux),
    ]
}

fn ply_header(format_line: &str, n: usize) -> String {
    format!(
        "ply\n\
         format {format_line}\n\
         comment nebula-core synthetic fixture\n\
         element vertex {n}\n\
         property double x\n\
         property double y\n\
         property double z\n\
         property uchar red\n\
         property uchar green\n\
         property uchar blue\n\
         property ushort intensity\n\
         element face 0\n\
         property list uchar int vertex_indices\n\
         end_header\n"
    )
}

pub fn write_ply_binary(path: &Path, pts: &[TestPoint]) {
    let file = File::create(path).expect("create ply file");
    let mut w = BufWriter::new(file);
    w.write_all(ply_header("binary_little_endian 1.0", pts.len()).as_bytes())
        .expect("write ply header");
    for p in pts {
        for v in p.xyz {
            w.write_all(&v.to_le_bytes()).expect("write ply xyz");
        }
        for c in p.rgb {
            w.write_all(&[(c >> 8) as u8]).expect("write ply rgb");
        }
        w.write_all(&p.intensity.to_le_bytes())
            .expect("write ply intensity");
    }
    w.flush().expect("flush ply file");
}

pub fn write_ply_ascii(path: &Path, pts: &[TestPoint]) {
    let file = File::create(path).expect("create ply file");
    let mut w = BufWriter::new(file);
    w.write_all(ply_header("ascii 1.0", pts.len()).as_bytes())
        .expect("write ply header");
    for p in pts {
        writeln!(
            w,
            "{} {} {} {} {} {} {}",
            p.xyz[0],
            p.xyz[1],
            p.xyz[2],
            p.rgb[0] >> 8,
            p.rgb[1] >> 8,
            p.rgb[2] >> 8,
            p.intensity
        )
        .expect("write ply vertex line");
    }
    w.flush().expect("flush ply file");
}

pub fn assert_same_points(a: &[[f64; 3]], b: &[[f64; 3]], tol: f64) {
    use std::collections::HashMap;

    assert_eq!(a.len(), b.len(), "point counts differ");
    let cell = (tol * 2.0).max(1e-6);
    let key = |p: &[f64; 3]| -> (i64, i64, i64) {
        (
            (p[0] / cell).floor() as i64,
            (p[1] / cell).floor() as i64,
            (p[2] / cell).floor() as i64,
        )
    };

    let mut grid: HashMap<(i64, i64, i64), Vec<usize>> = HashMap::new();
    for (i, p) in b.iter().enumerate() {
        grid.entry(key(p)).or_default().push(i);
    }
    let mut used = vec![false; b.len()];

    for (ai, p) in a.iter().enumerate() {
        let (kx, ky, kz) = key(p);
        let mut found = None;
        'search: for dx in -1..=1 {
            for dy in -1..=1 {
                for dz in -1..=1 {
                    let Some(candidates) = grid.get(&(kx + dx, ky + dy, kz + dz)) else {
                        continue;
                    };
                    for &bi in candidates {
                        if used[bi] {
                            continue;
                        }
                        let q = &b[bi];
                        if (p[0] - q[0]).abs() <= tol
                            && (p[1] - q[1]).abs() <= tol
                            && (p[2] - q[2]).abs() <= tol
                        {
                            found = Some(bi);
                            break 'search;
                        }
                    }
                }
            }
        }
        match found {
            Some(bi) => used[bi] = true,
            None => panic!("no unmatched point within {tol} of a[{ai}] = {p:?}"),
        }
    }
}
