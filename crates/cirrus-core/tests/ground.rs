//! Cloth simulation over synthetic planes.

mod common;

use std::sync::atomic::AtomicBool;
use std::sync::Arc;

use cirrus_core::ground::cloth;
use cirrus_core::{Error, NodeData};
use common::synth::octree;

fn all(_: &str, data: &NodeData) -> Vec<bool> {
    vec![true; data.len()]
}

/// Jittered 0.1 m grid over [0, 40]^2 with height `z(x, y, noise)`.
fn plane(z: impl Fn(f64, f64, f64) -> f64) -> Vec<[f64; 3]> {
    let mut rng = common::Rng::new(7);
    let mut points = Vec::new();
    for i in 0..400 {
        for j in 0..400 {
            let x = i as f64 * 0.1 + 0.02 * rng.next_unit();
            let y = j as f64 * 0.1 + 0.02 * rng.next_unit();
            points.push([x, y, z(x, y, rng.next_unit() - 0.5)]);
        }
    }
    points
}

fn run(
    points: &[[f64; 3]],
    rigidness: u32,
    cell: f64,
) -> cirrus_core::Result<(
    cirrus_core::ground::Terrain,
    cirrus_core::ground::ClothStats,
)> {
    let (_dir, octree) = octree(points, 0.5);
    cloth(
        &octree,
        rigidness,
        cell,
        0.2,
        &all,
        &Arc::new(AtomicBool::new(false)),
        &|_, _| {},
    )
}

#[test]
fn cloth_settles_on_a_flat_plane() {
    let (terrain, stats) = run(&plane(|_, _, n| 5.0 + 0.01 * n), 3, 0.5).unwrap();
    assert!(terrain.z.iter().all(|&z| (z - 5.0).abs() < 0.02));
    assert!(stats.iterations < 500, "{}", stats.iterations);
}

#[test]
fn cloth_follows_a_tilted_plane() {
    let (terrain, _) = run(&plane(|x, _, _| 0.1 * x), 1, 0.5).unwrap();
    for r in 2..terrain.rows - 2 {
        for c in 2..terrain.cols - 2 {
            let x = terrain.origin[0] + c as f64 * terrain.cell;
            let z = terrain.z[r * terrain.cols + c] as f64;
            assert!((z - 0.1 * x).abs() < 0.05, "({c}, {r}): {z} vs {}", 0.1 * x);
        }
    }
}

#[test]
fn cloth_refuses_more_than_16m_cells() {
    let Err(Error::Invalid(message)) = run(&plane(|_, _, _| 5.0), 3, 0.005) else {
        panic!("expected Invalid");
    };
    assert!(
        message.contains("16 M") && message.contains("0.01 m"),
        "{message}"
    );
}

mod scene {
    use super::*;
    use std::collections::HashSet;

    use cirrus_core::edits::{default_filter, run_filter, FilterSpec, Members, TILE_POINTS};
    use cirrus_core::ground::{set_terrain, Terrain};
    use cirrus_core::Octree;
    use common::synth::{ground_scene, terrain_z};

    fn cancel() -> Arc<AtomicBool> {
        Arc::new(AtomicBool::new(false))
    }

    fn ground() -> FilterSpec {
        FilterSpec::Ground {
            rigidness: 2,
            cell: 0.5,
            max_distance: 0.2,
        }
    }

    fn find(octree: &Octree, eligible: &(dyn Fn(&str, &NodeData) -> Vec<bool> + Sync)) -> Members {
        run_filter(
            octree,
            &ground(),
            eligible,
            TILE_POINTS,
            &cancel(),
            &|_, _| {},
        )
        .unwrap()
    }

    /// Every point as `(global position, is a member)`.
    fn tagged(octree: &Octree, members: &Members) -> Vec<([f64; 3], bool)> {
        let offset = octree.metadata().offset;
        let mut out = Vec::new();
        let mut stack = vec![octree.root()];
        while let Some(id) = stack.pop() {
            stack.extend(octree.try_children(id).unwrap());
            let data = octree.read_node(id).unwrap();
            let hit = members.get(&octree.node_name(id));
            for (i, p) in data.positions.iter().enumerate() {
                let global = [
                    p[0] as f64 + offset[0],
                    p[1] as f64 + offset[1],
                    p[2] as f64 + offset[2],
                ];
                out.push((global, hit.is_some_and(|h| h.contains(i as u32))));
            }
        }
        out
    }

    fn key(p: &[f64; 3]) -> [i64; 3] {
        p.map(|v| (v * 1000.0).round() as i64)
    }

    #[test]
    fn ground_scene_error_under_5_percent() {
        let (_dir, octree) = octree(&ground_scene(400_000, 7), 0.05);
        let members = find(&octree, &all);
        let points = tagged(&octree, &members);
        let (mut wrong, mut roof_hits) = (0usize, 0usize);
        for (p, hit) in &points {
            let over = p[2] - terrain_z(p[0], p[1]);
            wrong += (*hit != (over.abs() < 0.05)) as usize;
            roof_hits += (*hit && over > 4.0) as usize;
        }
        let error = wrong as f64 / points.len() as f64;
        println!("total error {error:.4}");
        assert!(error < 0.05, "{error}");
        assert_eq!(roof_hits, 0);
    }

    #[test]
    #[ignore = "10 M points, slow"]
    fn ground_10m_meets_accuracy() {
        let (_dir, octree) = octree(&ground_scene(10_000_000, 3), 0.05);
        let start = std::time::Instant::now();
        let members = find(&octree, &all);
        let secs = start.elapsed().as_secs_f64();
        let points = tagged(&octree, &members);
        let wrong = points
            .iter()
            .filter(|(p, hit)| *hit != ((p[2] - terrain_z(p[0], p[1])).abs() < 0.05))
            .count();
        let error = wrong as f64 / points.len() as f64;
        println!(
            "10m: error {error:.4}, {secs:.1} s, {:.1} M pts/s",
            points.len() as f64 / secs / 1e6
        );
        assert!(error < 0.05, "{error}");
    }

    #[test]
    fn ground_results_do_not_depend_on_tile_size() {
        let (_dir, octree) = octree(&ground_scene(60_000, 3), 0.1);
        let run = |tile| run_filter(&octree, &ground(), &all, tile, &cancel(), &|_, _| {}).unwrap();
        assert_eq!(run(TILE_POINTS), run(50_000));
    }

    #[test]
    fn ineligible_points_are_ignored() {
        let scene = ground_scene(200_000, 5);
        let (_dir, full) = octree(&scene, 0.1);
        let offset = full.metadata().offset;
        let left = move |_: &str, data: &NodeData| -> Vec<bool> {
            data.positions
                .iter()
                .map(|p| (p[0] as f64 + offset[0]) < 50.0)
                .collect()
        };
        let masked = tagged(&full, &find(&full, &left));
        assert!(masked.iter().all(|(p, hit)| !hit || p[0] < 50.0));
        let cut: Vec<_> = scene.iter().copied().filter(|p| p[0] < 50.0).collect();
        let (_dir2, half) = octree(&cut, 0.1);
        let reference: HashSet<_> = tagged(&half, &find(&half, &all))
            .iter()
            .filter(|(_, hit)| *hit)
            .map(|(p, _)| key(p))
            .collect();
        let found: HashSet<_> = masked
            .iter()
            .filter(|(_, hit)| *hit)
            .map(|(p, _)| key(p))
            .collect();
        // The two conversions quantise a point up to a millimetre apart.
        let near = |set: &HashSet<[i64; 3]>, k: &[i64; 3]| {
            (-1..=1).any(|a| {
                (-1..=1).any(|b| (-1..=1).any(|c| set.contains(&[k[0] + a, k[1] + b, k[2] + c])))
            })
        };
        let differ = found.iter().filter(|k| !near(&reference, k)).count()
            + reference.iter().filter(|k| !near(&found, k)).count();
        assert!(differ * 200 < cut.len(), "{differ} of {}", cut.len());
    }

    fn terrain() -> Arc<Terrain> {
        let cols = 201;
        let z = (0..cols * cols)
            .map(|i| terrain_z((i % cols) as f64 * 0.5, (i / cols) as f64 * 0.5) as f32)
            .collect();
        Arc::new(Terrain {
            origin: [0.0, 0.0],
            cell: 0.5,
            cols,
            rows: cols,
            z,
        })
    }

    fn hag(model: i64, to_ground: Option<[[f64; 4]; 4]>) -> FilterSpec {
        FilterSpec::HeightAboveGround {
            model,
            low: 0.5,
            high: 2.0,
            to_ground,
        }
    }

    fn run(octree: &Octree, spec: &FilterSpec) -> cirrus_core::Result<Members> {
        run_filter(octree, spec, &all, TILE_POINTS, &cancel(), &|_, _| {})
    }

    #[test]
    fn hag_is_within_a_centimetre() {
        set_terrain(1, Some(terrain()));
        let (_dir, octree) = octree(&ground_scene(200_000, 4), 0.1);
        let members = run(&octree, &hag(1, None)).unwrap();
        let (mut hits, mut sure) = (0, 0);
        for (p, hit) in tagged(&octree, &members) {
            let over = p[2] - terrain_z(p[0], p[1]);
            if hit {
                hits += 1;
                assert!((0.49..=2.01).contains(&over), "{over}");
            } else {
                assert!(!(0.51..=1.99).contains(&over), "{over}");
            }
            sure += (0.51..=1.99).contains(&over) as usize;
        }
        assert!(hits >= sure && sure > 0);
    }

    #[test]
    fn unregistered_model_is_refused() {
        let (_dir, octree) = octree(&ground_scene(20_000, 1), 0.2);
        let Err(Error::Invalid(message)) = run(&octree, &hag(99, None)) else {
            panic!("expected Invalid");
        };
        assert!(message.contains("Run Ground first"), "{message}");
    }

    #[test]
    fn hag_maps_other_clouds_through_world() {
        set_terrain(2, Some(terrain()));
        let scene = ground_scene(100_000, 6);
        let (_a, first) = octree(&scene, 0.1);
        let shifted: Vec<_> = scene
            .iter()
            .map(|p| [p[0] + 10.0, p[1], p[2] + 5.0])
            .collect();
        let (_b, second) = octree(&shifted, 0.1);
        let offset = second.metadata().offset;
        let mut m = [[0.0; 4]; 4];
        for (i, column) in m.iter_mut().enumerate() {
            column[i] = 1.0;
        }
        m[3] = [offset[0] - 10.0, offset[1], offset[2] - 5.0, 1.0];
        let count = |octree: &Octree, spec| {
            let members = run(octree, spec).unwrap();
            tagged(octree, &members).iter().filter(|t| t.1).count()
        };
        let (want, got) = (
            count(&first, &hag(2, None)),
            count(&second, &hag(2, Some(m))),
        );
        assert!(want > 0 && want.abs_diff(got) * 200 <= want, "{want} {got}");
    }

    #[test]
    fn bad_hag_parameters_are_rejected() {
        let (_dir, octree) = octree(&ground_scene(20_000, 1), 0.2);
        for (low, high) in [(2.0, 0.5), (0.5, 2000.0)] {
            let spec = FilterSpec::HeightAboveGround {
                model: 1,
                low,
                high,
                to_ground: None,
            };
            assert!(
                matches!(run(&octree, &spec), Err(Error::Invalid(_))),
                "{spec:?}"
            );
        }
    }

    #[test]
    fn cancel_stops_the_ground_filter() {
        let (_dir, octree) = octree(&ground_scene(20_000, 1), 0.2);
        let stop: Arc<AtomicBool> = Arc::new(AtomicBool::new(true));
        let result = run_filter(&octree, &ground(), &all, TILE_POINTS, &stop, &|_, _| {});
        assert!(matches!(result, Err(Error::Cancelled)));
    }

    #[test]
    fn bad_ground_parameters_are_rejected() {
        let (_dir, octree) = octree(&ground_scene(20_000, 1), 0.2);
        for (rigidness, cell) in [(0, 0.5), (2, 0.01)] {
            let spec = FilterSpec::Ground {
                rigidness,
                cell,
                max_distance: 0.2,
            };
            let result = run_filter(&octree, &spec, &all, TILE_POINTS, &cancel(), &|_, _| {});
            assert!(matches!(result, Err(Error::Invalid(_))), "{spec:?}");
        }
        assert!(default_filter(3, octree.metadata()).is_valid(octree.metadata().cube_edge()));
    }
}
