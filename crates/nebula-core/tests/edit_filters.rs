//! Filter tiles and regions over a converted multi-level octree.

mod common;

use std::collections::{HashMap, HashSet};
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

use common::{random_cloud, write_las, TestPoint};
use nebula_core::convert::{convert, ConvertOptions};
use nebula_core::edits::{region, run_filter, tiles, FilterSpec, Members, Tile, TILE_POINTS};
use nebula_core::{Aabb, CancelToken, Error, Octree};

fn cancel() -> CancelToken {
    Arc::new(AtomicBool::new(false))
}

/// Converts `points` with `spacing` into an octree.
fn fixture(points: &[TestPoint], spacing: f64) -> (tempfile::TempDir, Octree) {
    let directory = tempfile::tempdir().unwrap();
    let input = directory.path().join("in.las");
    write_las(&input, points);
    let output = directory.path().join("out.octree");
    let options = ConvertOptions {
        inputs: vec![input],
        output: output.clone(),
        spacing: Some(spacing),
        memory_budget: None,
        threads: Some(2),
        force: false,
        normals: Default::default(),
    };
    convert(&options, &|_| {}, &cancel()).unwrap();
    (directory, Octree::open(&output).unwrap())
}

fn all(_: &str, data: &nebula_core::NodeData) -> Vec<bool> {
    vec![true; data.len()]
}

/// Owned `(node, index)` pairs over all tiles; panics on a duplicate.
fn assert_owned_once(octree: &Octree, max_points: u64) -> Vec<Tile> {
    let tiles = tiles(octree, max_points).unwrap();
    let mut owned = HashSet::new();
    for tile in &tiles {
        for p in region(octree, tile, 0.0, &all, &cancel()).unwrap() {
            if p.owned {
                assert!(owned.insert((p.node, p.index)), "owned twice");
            }
        }
    }
    assert_eq!(owned.len() as u64, octree.metadata().points);
    tiles
}

fn cube(edge: f64) -> Aabb {
    Aabb::new([0.0; 3], [edge; 3])
}

/// 20 000 points in one octant of a 20 m cube, so the octree has depth 2+.
fn deep_cloud(seed: u64) -> Vec<TestPoint> {
    let mut points = random_cloud(20_000, seed, cube(10.0));
    points.push(TestPoint {
        xyz: [20.0; 3],
        ..points[0]
    });
    points
}

#[test]
fn every_point_is_owned_once() {
    let (_dir, octree) = fixture(&deep_cloud(7), 4.0);
    assert!(assert_owned_once(&octree, 1_000).len() > 8);
}

#[test]
fn ancestor_points_in_empty_octants_are_owned() {
    let mut points = random_cloud(12_000, 3, Aabb::new([0.0; 3], [1.0; 3]));
    points.extend(random_cloud(6, 4, cube(100.0)));
    let (_dir, octree) = fixture(&points, 20.0);
    assert!(assert_owned_once(&octree, 1_000).len() > 1);
}

#[test]
fn region_holds_the_margin() {
    let (_dir, octree) = fixture(&deep_cloud(11), 4.0);
    let tiles = tiles(&octree, 1_000).unwrap();
    let tile = &tiles[tiles.len() / 2];
    let margin = 0.5;
    let found = region(&octree, tile, margin, &all, &cancel()).unwrap();
    let have: HashSet<_> = found.iter().map(|p| (p.node.clone(), p.index)).collect();
    let mut everything = Vec::new();
    octree.traverse(|node| {
        let name: Arc<str> = octree.node_name(node.id).into();
        for (index, position) in octree
            .read_node(node.id)
            .unwrap()
            .positions
            .iter()
            .enumerate()
        {
            everything.push((name.clone(), index as u32, position.map(f64::from)));
        }
        nebula_core::Descend::Yes
    });
    let owned: Vec<_> = found
        .iter()
        .filter(|p| p.owned)
        .map(|p| p.position)
        .collect();
    assert!(!owned.is_empty());
    for (node, index, position) in everything {
        let near = owned.iter().any(|o| {
            (o[0] - position[0]).abs() <= margin
                && (0..3).map(|a| (o[a] - position[a]).powi(2)).sum::<f64>() <= margin * margin
        });
        assert!(
            !near || have.contains(&(node, index)),
            "margin point missing"
        );
    }
}

type Key = (Arc<str>, u32);

/// Every point of the octree, positions local.
fn everything(octree: &Octree) -> Vec<(Key, [f64; 3])> {
    let mut out = Vec::new();
    octree.traverse(|node| {
        let name: Arc<str> = octree.node_name(node.id).into();
        let data = octree.read_node(node.id).unwrap();
        for (index, position) in data.positions.iter().enumerate() {
            out.push(((name.clone(), index as u32), position.map(f64::from)));
        }
        nebula_core::Descend::Yes
    });
    out
}

fn keys(members: &Members) -> HashSet<Key> {
    let mut out = HashSet::new();
    for node in members.nodes() {
        for index in members.get(node).unwrap().iter() {
            out.insert((Arc::from(node), index));
        }
    }
    out
}

fn distance2(p: [f64; 3], q: [f64; 3]) -> f64 {
    let d = [p[0] - q[0], p[1] - q[1], p[2] - q[2]];
    d[0] * d[0] + d[1] * d[1] + d[2] * d[2]
}

/// 2 000 points in a 10 m cube plus 20 outliers scattered 10 to 30 m away.
fn noisy_cloud() -> Vec<TestPoint> {
    let mut points = random_cloud(2_000, 21, cube(10.0));
    points.extend(random_cloud(20, 22, Aabb::new([20.0; 3], [40.0; 3])));
    points
}

fn filter(octree: &Octree, spec: &FilterSpec, tile_points: u64) -> HashSet<Key> {
    keys(&run_filter(octree, spec, &all, tile_points, &cancel(), &|_, _| {}).unwrap())
}

fn brute_ror(points: &[(Key, [f64; 3])], radius: f64, min: u32) -> HashSet<Key> {
    points
        .iter()
        .enumerate()
        .filter(|&(i, (_, p))| {
            let near = points
                .iter()
                .enumerate()
                .filter(|&(j, (_, q))| j != i && distance2(*p, *q) <= radius * radius)
                .count();
            near < min as usize
        })
        .map(|(_, (key, _))| key.clone())
        .collect()
}

fn brute_sor(points: &[(Key, [f64; 3])], k: usize, n: f64) -> HashSet<Key> {
    let means: Vec<Option<f64>> = (0..points.len())
        .map(|i| {
            let mut d: Vec<f64> = (0..points.len())
                .filter(|&j| j != i)
                .map(|j| distance2(points[i].1, points[j].1).sqrt())
                .collect();
            if d.len() > k {
                d.select_nth_unstable_by(k, f64::total_cmp);
                d.truncate(k);
            }
            d.sort_by(f64::total_cmp);
            (!d.is_empty()).then(|| d.iter().sum::<f64>() / d.len() as f64)
        })
        .collect();
    let known: Vec<f64> = means.iter().flatten().copied().collect();
    let count = known.len() as f64;
    let mu = known.iter().sum::<f64>() / count;
    let sigma = (known.iter().map(|m| m * m).sum::<f64>() / count - mu * mu)
        .max(0.0)
        .sqrt();
    points
        .iter()
        .zip(&means)
        .filter(|(_, mean)| mean.is_none_or(|m| m > mu + n * sigma))
        .map(|((key, _), _)| key.clone())
        .collect()
}

const ROR: FilterSpec = FilterSpec::RadiusOutlier {
    radius: 0.8,
    min_neighbours: 4,
};
const SOR: FilterSpec = FilterSpec::StatisticalOutlier { k: 6, n: 1.0 };
const CLUSTER: FilterSpec = FilterSpec::SmallCluster {
    voxel: 0.3,
    min_points: 4,
};

/// Components of occupied `v` voxels (26-connected), by flood fill over
/// points; hits are the points of components with fewer than `min` points.
fn brute_clusters(points: &[(Key, [f64; 3])], v: f64, min: usize) -> HashSet<Key> {
    let cells: Vec<[i64; 3]> = points
        .iter()
        .map(|(_, p)| p.map(|c| (c / v).floor() as i64))
        .collect();
    let mut grid = HashMap::<[i64; 3], Vec<usize>>::new();
    for (i, c) in cells.iter().enumerate() {
        grid.entry(*c).or_default().push(i);
    }
    let mut seen = vec![false; points.len()];
    let mut hits = HashSet::new();
    for start in 0..points.len() {
        if seen[start] {
            continue;
        }
        seen[start] = true;
        let mut component = vec![start];
        let mut next = 0;
        while next < component.len() {
            let c = cells[component[next]];
            next += 1;
            for d in 0..27i64 {
                let n = [c[0] + d % 3 - 1, c[1] + d / 3 % 3 - 1, c[2] + d / 9 - 1];
                for &j in grid.get(&n).into_iter().flatten() {
                    if !seen[j] {
                        seen[j] = true;
                        component.push(j);
                    }
                }
            }
        }
        if component.len() < min {
            hits.extend(component.iter().map(|&i| points[i].0.clone()));
        }
    }
    hits
}

#[test]
fn ror_matches_brute_force() {
    let (_dir, octree) = fixture(&noisy_cloud(), 4.0);
    let expected = brute_ror(&everything(&octree), 0.8, 4);
    assert!(expected.len() > 20 && expected.len() < 1_000);
    assert_eq!(filter(&octree, &ROR, 200), expected);
}

#[test]
fn sor_matches_brute_force() {
    let (_dir, octree) = fixture(&noisy_cloud(), 4.0);
    let expected = brute_sor(&everything(&octree), 6, 1.0);
    assert!(expected.len() >= 20 && expected.len() < 1_000);
    assert_eq!(filter(&octree, &SOR, 200), expected);
}

#[test]
fn small_clusters_match_brute_force() {
    // Two dense 3 m blobs and five 3-point clusters, all far apart.
    let mut points = random_cloud(500, 41, Aabb::new([0.0; 3], [3.0; 3]));
    points.extend(random_cloud(500, 42, Aabb::new([10.0; 3], [13.0; 3])));
    for i in 0..5 {
        let at = 20.0 + 5.0 * i as f64;
        points.extend(random_cloud(3, 50 + i, Aabb::new([at; 3], [at + 0.2; 3])));
    }
    let (_dir, octree) = fixture(&points, 4.0);
    let spec = FilterSpec::SmallCluster {
        voxel: 1.0,
        min_points: 10,
    };
    let expected = brute_clusters(&everything(&octree), 1.0, 10);
    assert_eq!(expected.len(), 15);
    assert_eq!(filter(&octree, &spec, 200), expected);
    assert_eq!(filter(&octree, &spec, TILE_POINTS), expected);
}

#[test]
fn small_clusters_vary_with_tile_cuts() {
    // Over 10 000 points so the root splits; sparse enough for many small
    // components of mixed size.
    let points = random_cloud(11_000, 23, Aabb::new([0.0; 3], [5.0, 20.0, 20.0]));
    let (_dir, octree) = fixture(&points, 4.0);
    assert!(tiles(&octree, 100).unwrap().len() >= 8);
    let expected = brute_clusters(&everything(&octree), 0.3, 4);
    assert!(expected.len() > 300 && expected.len() < 5_000);
    assert_eq!(filter(&octree, &CLUSTER, 100), expected);
}

#[test]
fn huge_parameters_finish() {
    let (_dir, octree) = fixture(&random_cloud(50, 61, cube(10.0)), 4.0);
    let edge = octree.metadata().cube_edge();
    let specs = [
        FilterSpec::SmallCluster {
            voxel: edge,
            min_points: 1_000_000,
        },
        FilterSpec::RadiusOutlier {
            radius: edge,
            min_neighbours: 1000,
        },
    ];
    for spec in specs {
        assert_eq!(filter(&octree, &spec, 10).len(), 50, "{spec:?}");
    }
}

#[test]
fn clamped_margin_covers_a_split_cloud() {
    // A big cloud with a 3-point and a 60-point island far away: M * v * sqrt 3
    // exceeds the cloud, so every tile's region is clamped to all of it.
    let mut points = random_cloud(11_000, 23, Aabb::new([0.0; 3], [5.0, 20.0, 20.0]));
    points.extend(random_cloud(
        3,
        71,
        Aabb::new([19.0, 10.0, 10.0], [19.5, 10.5, 10.5]),
    ));
    points.extend(random_cloud(
        60,
        72,
        Aabb::new([19.0, 1.0, 1.0], [19.5, 1.5, 1.5]),
    ));
    let (_dir, octree) = fixture(&points, 4.0);
    assert!(tiles(&octree, 100).unwrap().len() >= 8);
    let voxel = octree.metadata().cube_edge() / 8.0;
    let spec = FilterSpec::SmallCluster {
        voxel,
        min_points: 50,
    };
    assert!(50.0 * voxel * 3f64.sqrt() > octree.metadata().cube_edge());
    let expected = brute_clusters(&everything(&octree), voxel, 50);
    assert!(!expected.is_empty() && expected.len() < 100);
    assert_eq!(filter(&octree, &spec, 100), expected);
}

#[test]
fn hidden_points_do_not_bridge_clusters() {
    // Two 3-point groups, one voxel apart with a hidden point between: bridged
    // they hold 7 points (M = 5), apart they are both small.
    let point = |x: f64, y: f64, intensity: u16| TestPoint {
        xyz: [x, y, 10.0],
        intensity,
        ..random_cloud(1, 81, cube(1.0))[0]
    };
    let mut points = Vec::new();
    for i in 0..3 {
        let d = 0.05 * i as f64;
        points.push(point(10.3 + d, 10.0 + d, 1));
        points.push(point(12.4 + d, 10.0 + d, 1));
    }
    points.push(point(11.35, 10.0, 0));
    let (_dir, octree) = fixture(&points, 4.0);
    let spec = FilterSpec::SmallCluster {
        voxel: 1.0,
        min_points: 5,
    };
    let seen = |hide: bool| {
        move |_: &str, data: &nebula_core::NodeData| -> Vec<bool> {
            data.intensity
                .as_ref()
                .unwrap()
                .iter()
                .map(|&i| i != 0 || !hide)
                .collect()
        }
    };
    let run = |keep| keys(&run_filter(&octree, &spec, &keep, 100, &cancel(), &|_, _| {}).unwrap());
    assert!(
        run(seen(false)).is_empty(),
        "bridge does not join the groups"
    );
    assert_eq!(run(seen(true)).len(), 6);
}

#[test]
fn results_do_not_depend_on_tile_size() {
    // Over 10 000 points, so the root splits and tile faces cut the cloud;
    // three outliers far from it need a grown SOR margin.
    let mut points = random_cloud(11_000, 23, Aabb::new([0.0; 3], [5.0, 20.0, 20.0]));
    for xyz in [[19.5, 10.5, 10.5], [19.5, 9.5, 10.5], [19.5, 10.5, 9.5]] {
        points.push(TestPoint { xyz, ..points[0] });
    }
    let (_dir, octree) = fixture(&points, 4.0);
    assert!(tiles(&octree, 100).unwrap().len() >= 8);
    for spec in [ROR, SOR, CLUSTER] {
        assert_eq!(
            filter(&octree, &spec, 100),
            filter(&octree, &spec, TILE_POINTS)
        );
    }
}

#[test]
fn hidden_points_are_not_neighbours() {
    let mut points = random_cloud(500, 5, cube(10.0));
    for point in &mut points {
        point.intensity = 1;
    }
    let outlier = TestPoint {
        xyz: [30.0; 3],
        ..points[0]
    };
    let hidden = TestPoint {
        xyz: [30.1, 30.0, 30.0],
        intensity: 0,
        ..points[0]
    };
    points.extend([outlier, hidden]);
    let (_dir, octree) = fixture(&points, 4.0);
    let spec = FilterSpec::RadiusOutlier {
        radius: 0.5,
        min_neighbours: 1,
    };
    let visible = |_: &str, data: &nebula_core::NodeData| {
        data.intensity
            .as_ref()
            .unwrap()
            .iter()
            .map(|&i| i != 0)
            .collect()
    };
    let hits = keys(&run_filter(&octree, &spec, &visible, 100, &cancel(), &|_, _| {}).unwrap());
    let offset = octree.metadata().offset;
    let at = |xyz: [f64; 3]| {
        let local = [xyz[0] - offset[0], xyz[1] - offset[1], xyz[2] - offset[2]];
        everything(&octree)
            .into_iter()
            .find(|(_, p)| distance2(*p, local) < 1e-6)
            .unwrap()
            .0
    };
    assert!(hits.contains(&at(outlier.xyz)), "outlier not hit");
    assert!(!hits.contains(&at(hidden.xyz)), "hidden point hit");
    assert!(!filter(&octree, &spec, 100).contains(&at(outlier.xyz)));
}

#[test]
fn tiny_clouds_finish() {
    let one = random_cloud(1, 8, cube(10.0));
    let (_dir, octree) = fixture(&one, 4.0);
    assert_eq!(filter(&octree, &SOR, TILE_POINTS).len(), 1);
    let three = random_cloud(3, 9, cube(10.0));
    let (_dir, octree) = fixture(&three, 4.0);
    filter(&octree, &SOR, TILE_POINTS);
}

#[test]
fn cancel_stops_the_filter() {
    let (_dir, octree) = fixture(&noisy_cloud(), 4.0);
    let cancelled = Arc::new(AtomicBool::new(true));
    for spec in [ROR, SOR] {
        let error = run_filter(&octree, &spec, &all, 200, &cancelled, &|_, _| {}).unwrap_err();
        assert!(matches!(error, Error::Cancelled));
    }
}

#[test]
fn bad_parameters_are_rejected() {
    let (_dir, octree) = fixture(&random_cloud(50, 31, cube(10.0)), 4.0);
    let bad = [
        FilterSpec::StatisticalOutlier { k: 0, n: 1.0 },
        FilterSpec::StatisticalOutlier { k: 6, n: f64::NAN },
        FilterSpec::RadiusOutlier {
            radius: 0.0,
            min_neighbours: 4,
        },
        FilterSpec::RadiusOutlier {
            radius: f64::INFINITY,
            min_neighbours: 4,
        },
        FilterSpec::RadiusOutlier {
            radius: 1.0,
            min_neighbours: 0,
        },
        FilterSpec::SmallCluster {
            voxel: 1.0,
            min_points: 1,
        },
    ];
    for spec in bad {
        let error = run_filter(&octree, &spec, &all, TILE_POINTS, &cancel(), &|_, _| {});
        assert!(matches!(error, Err(Error::Invalid(_))), "{spec:?}");
    }
}

#[test]
fn ror_counts_neighbours_at_exactly_r() {
    // A 5 x 5 x 5 lattice of spacing r: the 27 inner points have six
    // neighbours at exactly r, every other point fewer.
    let mut points = Vec::new();
    for i in 0..125 {
        let xyz = [(i % 5) as f64, (i / 5 % 5) as f64, (i / 25) as f64];
        points.push(TestPoint {
            xyz,
            ..random_cloud(1, 32, cube(1.0))[0]
        });
    }
    let (_dir, octree) = fixture(&points, 4.0);
    let spec = FilterSpec::RadiusOutlier {
        radius: 1.0,
        min_neighbours: 6,
    };
    assert_eq!(filter(&octree, &spec, TILE_POINTS).len(), 125 - 27);
}

#[test]
fn overlap_hits_are_not_computed() {
    let (_dir, octree) = fixture(&random_cloud(50, 61, cube(10.0)), 4.0);
    let spec = FilterSpec::Overlap { voxel: 0.1, run: 1 };
    let error = run_filter(&octree, &spec, &all, TILE_POINTS, &cancel(), &|_, _| {});
    assert!(matches!(error, Err(Error::Invalid(_))));
}
