mod common;

use std::collections::HashMap;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

use cirrus_core::c2c::C2cCloud;
use cirrus_core::edits::{tiles, Members};
use cirrus_core::features::{features, Feature, FeatureStats};
use cirrus_core::{convert, ConvertOptions, Error, NormalsMode, Octree, Result};
use common::{random_cloud, write_las};

type Written = HashMap<(Feature, String, u32), f32>;

fn translation(t: [f64; 3]) -> [[f64; 4]; 4] {
    [
        [1.0, 0.0, 0.0, 0.0],
        [0.0, 1.0, 0.0, 0.0],
        [0.0, 0.0, 1.0, 0.0],
        [t[0], t[1], t[2], 1.0],
    ]
}

/// Name, local positions and intensities of every node.
fn nodes(octree: &Octree) -> Vec<(String, Vec<[f64; 3]>, Vec<u16>)> {
    let mut out = Vec::new();
    let mut stack = vec![octree.root()];
    while let Some(id) = stack.pop() {
        let data = octree.read_node(id).unwrap();
        let positions = data.positions.iter().map(|p| p.map(f64::from)).collect();
        out.push((
            octree.node_name(id),
            positions,
            data.intensity.unwrap_or_default(),
        ));
        stack.extend(octree.try_children(id).unwrap());
    }
    out
}

fn all(octree: &Octree) -> Members {
    let mut m = Members::default();
    for (name, positions, _) in nodes(octree) {
        let n = positions.len() as u32;
        m.insert(&name, n, (0..n).collect());
    }
    m
}

/// 12 000 random points with random intensity in a 4 x 4 x 0.5 m box (the
/// converter splits nodes only past about 10 000 points).
fn fixture() -> (tempfile::TempDir, Octree) {
    let directory = tempfile::tempdir().unwrap();
    let input = directory.path().join("in.las");
    let bbox = cirrus_core::Aabb::new([0.0; 3], [4.0, 4.0, 0.5]);
    write_las(&input, &random_cloud(12_000, 7, bbox));
    let output = directory.path().join("out.octree");
    let options = ConvertOptions {
        inputs: vec![input],
        output: output.clone(),
        spacing: Some(1.0),
        memory_budget: None,
        threads: Some(2),
        force: false,
        normals: NormalsMode::Off,
    };
    convert(&options, &|_| {}, &Arc::new(AtomicBool::new(false))).unwrap();
    (directory, Octree::open(&output).unwrap())
}

const RADIUS: f64 = 0.15;

fn run(octree: &Octree, tile_points: u64, cancel: bool) -> (Result<FeatureStats>, Written) {
    let mut out = Written::new();
    let cloud = C2cCloud {
        octree,
        local_to_world: translation(octree.metadata().offset),
    };
    let r = features(
        &cloud,
        &all(octree),
        RADIUS,
        &Feature::ALL,
        [1.0, 1.0, 10.0],
        tile_points,
        &Arc::new(AtomicBool::new(cancel)),
        &|_| {},
        &mut |f, node, start, values| {
            for (i, &v) in values.iter().enumerate() {
                out.insert((f, node.to_owned(), start + i as u32), v);
            }
            Ok(())
        },
    );
    (r, out)
}

/// Descending eigenvalues of a symmetric 3x3 (closed form).
fn eigenvalues(a: [[f64; 3]; 3]) -> [f64; 3] {
    let p1 = a[0][1].powi(2) + a[0][2].powi(2) + a[1][2].powi(2);
    let q = (a[0][0] + a[1][1] + a[2][2]) / 3.0;
    let p2 = (0..3).map(|i| (a[i][i] - q).powi(2)).sum::<f64>() + 2.0 * p1;
    let p = (p2 / 6.0).sqrt();
    if p == 0.0 {
        return [q; 3];
    }
    let b: [[f64; 3]; 3] = std::array::from_fn(|i| {
        std::array::from_fn(|j| (a[i][j] - if i == j { q } else { 0.0 }) / p)
    });
    let det = b[0][0] * (b[1][1] * b[2][2] - b[1][2] * b[2][1])
        - b[0][1] * (b[1][0] * b[2][2] - b[1][2] * b[2][0])
        + b[0][2] * (b[1][0] * b[2][1] - b[1][1] * b[2][0]);
    let phi = (det / 2.0).clamp(-1.0, 1.0).acos() / 3.0;
    let l1 = q + 2.0 * p * phi.cos();
    let l3 = q + 2.0 * p * (phi + 2.0 * std::f64::consts::PI / 3.0).cos();
    [l1, 3.0 * q - l1 - l3, l3]
}

#[test]
fn matches_brute_force_across_tile_borders() {
    let (_dir, octree) = fixture();
    assert!(octree.layout().intensity.is_some());
    let tile_points = 100;
    assert!(tiles(&octree, tile_points).unwrap().len() >= 8);
    let (stats, got) = run(&octree, tile_points, false);
    let stats = stats.unwrap();
    assert_eq!(stats.points, 12_000);

    let mut points: Vec<(String, u32, [f64; 3], u16)> = nodes(&octree)
        .into_iter()
        .flat_map(|(name, positions, intensity)| {
            positions
                .into_iter()
                .zip(intensity)
                .enumerate()
                .map(move |(i, (p, v))| (name.clone(), i as u32, p, v))
        })
        .collect();
    // Sorted by x, so each search scans only the slab |dx| <= RADIUS.
    points.sort_by(|a, b| a.2[0].total_cmp(&b.2[0]));
    let volume = 4.0 / 3.0 * std::f64::consts::PI * RADIUS.powi(3);
    let close = |f: Feature, node: &str, i: u32, want: f64, tolerance: f64| {
        let v = got[&(f, node.to_owned(), i)];
        assert!(
            (f64::from(v) - want).abs() <= tolerance * want.abs().max(1.0),
            "{f:?} {node}:{i}: {v} vs {want}"
        );
    };
    let mut checked = 0;
    for (k, (node, i, p, own)) in points.iter().enumerate() {
        let lo = points.partition_point(|q| q.2[0] < p[0] - RADIUS);
        let hi = points.partition_point(|q| q.2[0] <= p[0] + RADIUS);
        let near: Vec<&(String, u32, [f64; 3], u16)> = (lo..hi)
            .filter(|&j| j != k)
            .map(|j| &points[j])
            .filter(|q| (0..3).map(|a| (q.2[a] - p[a]).powi(2)).sum::<f64>() <= RADIUS * RADIUS)
            .collect();
        close(
            Feature::Density,
            node,
            *i,
            (near.len() + 1) as f64 / volume,
            1e-5,
        );
        if near.len() < 3 {
            continue;
        }
        let mut hood: Vec<[f64; 3]> = near.iter().map(|q| q.2).collect();
        hood.push(*p);
        let n = hood.len() as f64;
        let mean: [f64; 3] = std::array::from_fn(|a| hood.iter().map(|q| q[a]).sum::<f64>() / n);
        let cov = std::array::from_fn(|a| {
            std::array::from_fn(|b| {
                hood.iter()
                    .map(|q| (q[a] - mean[a]) * (q[b] - mean[b]))
                    .sum::<f64>()
                    / n
            })
        });
        let [l1, l2, l3] = eigenvalues(cov);
        close(Feature::Linearity, node, *i, (l1 - l2) / l1, 1e-4);
        close(Feature::Planarity, node, *i, (l2 - l3) / l1, 1e-4);
        close(Feature::Sphericity, node, *i, l3 / l1, 1e-4);
        close(
            Feature::SurfaceVariation,
            node,
            *i,
            l3 / (l1 + l2 + l3),
            1e-4,
        );
        let spacing = near
            .iter()
            .map(|q| (0..3).map(|a| (q.2[a] - p[a]).powi(2)).sum::<f64>().sqrt())
            .fold(f64::INFINITY, f64::min);
        close(Feature::PointSpacing, node, *i, spacing * 1000.0, 1e-5);
        let mut ints: Vec<u16> = near.iter().map(|q| q.3).collect();
        ints.push(*own);
        ints.sort_unstable();
        let m = ints.len();
        let median = if m % 2 == 1 {
            f64::from(ints[m / 2])
        } else {
            (f64::from(ints[m / 2 - 1]) + f64::from(ints[m / 2])) / 2.0
        };
        close(
            Feature::IntensityAnomaly,
            node,
            *i,
            f64::from(*own) - median,
            1e-6,
        );
        checked += 1;
    }
    assert!(checked > 9000, "{checked} points with 3 neighbours");

    // One tile on one thread gives the same bits.
    let pool = rayon::ThreadPoolBuilder::new()
        .num_threads(1)
        .build()
        .unwrap();
    let (_, single) = pool.install(|| run(&octree, u64::MAX, false));
    assert_eq!(single.len(), got.len());
    for (k, v) in &got {
        assert_eq!(v.to_bits(), single[k].to_bits(), "{k:?}");
    }
}

#[test]
fn cancel_returns_cancelled() {
    let (_dir, octree) = fixture();
    let (r, written) = run(&octree, 300, true);
    assert!(matches!(r, Err(Error::Cancelled)));
    assert!(written.is_empty());
}
