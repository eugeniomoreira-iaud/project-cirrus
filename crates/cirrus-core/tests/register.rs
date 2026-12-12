//! Registration engine over synthetic octrees.

mod common;

use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};

use cirrus_core::register::{load, CloudInput, Event, Similarity};
use cirrus_core::{Aabb, CancelToken, NodeData, Octree};
use common::synth;

fn cancel() -> CancelToken {
    Arc::new(AtomicBool::new(false))
}

fn everything() -> Aabb {
    Aabb::new([-1e9; 3], [1e9; 3])
}

fn all(_: &str, data: &NodeData) -> Vec<bool> {
    vec![true; data.len()]
}

/// Points of the nodes of `octree` per level.
fn points_per_level(octree: &Octree) -> Vec<u64> {
    let mut per_level = Vec::new();
    octree.traverse(|node| {
        let level = node.level as usize;
        per_level.resize(per_level.len().max(level + 1), 0);
        per_level[level] += u64::from(node.num_points);
        cirrus_core::Descend::Yes
    });
    per_level
}

#[test]
fn load_picks_the_finest_level_within_the_sample() {
    let points = synth::building_tls(60_000, [10.0, -10.0, 1.5], 0.005, 1);
    let (_dir, octree) = synth::octree(&points, 1.0);
    let matrix = Similarity {
        scale: 1.5,
        ..Similarity::IDENTITY
    }
    .matrix();
    let input = CloudInput {
        octree: &octree,
        local_to_world: matrix,
        eligible: &all,
    };
    let per_level = points_per_level(&octree);
    let mut levels = Vec::new();
    // 20 000 is the plan's case; the others move the cut to each level.
    for sample in [20_000, 30_000, 40_000, 60_000] {
        let loaded = load(&input, &everything(), sample, &cancel(), &|_| {}).unwrap();
        let read = loaded.levels_read as usize;
        let within: u64 = per_level[..read].iter().sum();
        assert!(within <= sample, "{within} points in the levels read");
        assert!(per_level
            .get(read)
            .is_none_or(|next| within + next > sample));
        assert_eq!(loaded.points.len() as u64, within);
        let level_spacing = octree.metadata().level_spacing(loaded.levels_read - 1);
        assert!((loaded.spacing - level_spacing * 1.5).abs() < 1e-12);
        assert_eq!(loaded.local_to_world, matrix);
        levels.push(read);
    }
    assert!(levels.windows(2).all(|w| w[0] < w[1]), "{levels:?}");
}

#[test]
fn load_keeps_only_eligible_points() {
    let points = synth::building_tls(20_000, [10.0, -10.0, 1.5], 0.005, 2);
    let (_dir, octree) = synth::octree(&points, 1.0);
    // Local z is relative to the octree offset; 4 m above the scene floor.
    let limit = (4.0 - octree.metadata().offset[2]) as f32;
    let low =
        move |_: &str, data: &NodeData| data.positions.iter().map(|p| p[2] <= limit).collect();
    let load_with = |eligible: &(dyn Fn(&str, &NodeData) -> Vec<bool> + Sync)| {
        let input = CloudInput {
            octree: &octree,
            local_to_world: Similarity::IDENTITY.matrix(),
            eligible,
        };
        load(&input, &everything(), 1_000_000, &cancel(), &|_| {}).unwrap()
    };
    let (kept, every) = (load_with(&low), load_with(&all));
    assert!(kept.points.iter().all(|p| p[2] <= f64::from(limit) + 1e-6));
    assert!(!kept.points.is_empty() && kept.points.len() < every.points.len());
}

#[test]
fn load_reads_only_nodes_touching_the_box() {
    let points = synth::building_tls(20_000, [10.0, -10.0, 1.5], 0.005, 3);
    let (_dir, octree) = synth::octree(&points, 1.0);
    let input = CloudInput {
        octree: &octree,
        local_to_world: Similarity::IDENTITY.matrix(),
        eligible: &all,
    };
    let events = Mutex::new(Vec::new());
    let left = Aabb::new([-1e9; 3], [5.0, 1e9, 1e9]);
    let partial = load(&input, &left, 1_000_000, &cancel(), &|e| {
        events.lock().unwrap().push(e)
    })
    .unwrap();
    let full = load(&input, &everything(), 1_000_000, &cancel(), &|_| {}).unwrap();
    assert!(!partial.points.is_empty() && partial.points.len() < full.points.len());
    let events = events.into_inner().unwrap();
    let Some(&Event::Read { done, total }) = events.last() else {
        panic!("no read events");
    };
    assert_eq!(done, total);
    assert_eq!(total, partial.points.len() as u64);
}

#[test]
fn load_stops_when_cancelled() {
    let (_dir, octree) = synth::octree(&synth::trees(500, 1), 1.0);
    let input = CloudInput {
        octree: &octree,
        local_to_world: Similarity::IDENTITY.matrix(),
        eligible: &all,
    };
    let stop: CancelToken = Arc::new(AtomicBool::new(true));
    let result = load(&input, &everything(), 1_000, &stop, &|_| {});
    assert!(matches!(result, Err(cirrus_core::Error::Cancelled)));
}

#[test]
fn synthetic_views_are_deterministic() {
    let station = [10.0, -10.0, 1.5];
    let a = synth::building_tls(5_000, station, 0.005, 7);
    assert_eq!(a.len(), 5_000);
    assert_eq!(a, synth::building_tls(5_000, station, 0.005, 7));
    assert_ne!(a, synth::building_tls(5_000, station, 0.005, 8));

    let b = synth::building_drone(5_000, 0.005, 7);
    assert_eq!(b.len(), 5_000);
    assert_eq!(b, synth::building_drone(5_000, 0.005, 7));
    assert_ne!(b, synth::building_drone(5_000, 0.005, 8));

    let t = synth::trees(300, 7);
    assert_eq!(t.len(), 300);
    assert_eq!(t, synth::trees(300, 7));
    assert_ne!(t, synth::trees(300, 8));

    // Façades start at 3 m. Ground at the wall foot is not a façade, so z 0 is skipped.
    let walls = synth::building_drone(20_000, 0.0, 9);
    let near = |p: &[f64; 3], axis: usize, at: f64, along: usize, extent: f64| {
        (p[axis] - at).abs() < 0.1 && (0.0..=extent).contains(&p[along]) && p[2] > 0.05
    };
    let on_wall = walls
        .iter()
        .filter(|p| {
            near(p, 0, 0.0, 1, 12.0)
                || near(p, 0, 20.0, 1, 12.0)
                || near(p, 1, 0.0, 0, 20.0)
                || near(p, 1, 12.0, 0, 20.0)
        })
        .collect::<Vec<_>>();
    assert!(on_wall.len() > 100);
    assert!(on_wall.iter().all(|p| p[2] > 2.9));
}
