//! Registration engine over synthetic octrees.

mod common;

use std::sync::atomic::AtomicBool;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Instant;

use cirrus_core::edits::CloudClip;
use cirrus_core::register::{
    load, refine, refine_points, solve_pairs, CloudInput, CloudPoints, Direction, Event, Pair,
    PairOptions, PairSolve, Params, Refinement, Region, ResidualField, Setup, Similarity, Stop,
    Vec3, Which,
};
use cirrus_core::{Aabb, CancelToken, Error, NodeData, Octree};
use common::{synth, Rng};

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

fn quat(axis: Vec3, angle: f64) -> [f64; 4] {
    let n = axis.iter().map(|x| x * x).sum::<f64>().sqrt();
    let (s, c) = (angle / 2.0).sin_cos();
    [axis[0] * s / n, axis[1] * s / n, axis[2] * s / n, c]
}

fn rigid(axis: Vec3, angle: f64, translation: Vec3) -> Similarity {
    Similarity {
        rotation: quat(axis, angle),
        translation,
        scale: 1.0,
    }
}

fn shift(by: Vec3) -> Similarity {
    Similarity {
        translation: by,
        ..Similarity::IDENTITY
    }
}

fn inverse(t: &Similarity) -> Similarity {
    let [x, y, z, w] = t.rotation;
    let rotation = [-x, -y, -z, w];
    let back = Similarity {
        rotation,
        translation: [0.0; 3],
        scale: 1.0 / t.scale,
    };
    Similarity {
        translation: back.apply(t.translation).map(|c| -c),
        ..back
    }
}

fn distance(a: Vec3, b: Vec3) -> f64 {
    (0..3).map(|k| (a[k] - b[k]).powi(2)).sum::<f64>().sqrt()
}

/// Angle between two rotations, degrees.
fn angle_deg(a: [f64; 4], b: [f64; 4]) -> f64 {
    // The vector part of conj(a) * b.
    let (va, vb) = ([a[0], a[1], a[2]], [b[0], b[1], b[2]]);
    let cross = [
        va[1] * vb[2] - va[2] * vb[1],
        va[2] * vb[0] - va[0] * vb[2],
        va[0] * vb[1] - va[1] * vb[0],
    ];
    let v: Vec<f64> = (0..3)
        .map(|k| a[3] * vb[k] - b[3] * va[k] - cross[k])
        .collect();
    2.0 * v
        .iter()
        .map(|x| x * x)
        .sum::<f64>()
        .sqrt()
        .asin()
        .to_degrees()
}

/// The pair solve `transform` would give for `pairs`.
fn solve_of(transform: Similarity, pairs: &[Pair]) -> PairSolve {
    let errors: Vec<f64> = pairs
        .iter()
        .map(|p| distance(transform.apply(p.moving), p.target))
        .collect();
    let rmse = (errors.iter().map(|e| e * e).sum::<f64>() / errors.len() as f64).sqrt();
    PairSolve {
        transform,
        flagged: vec![false; errors.len()],
        errors,
        rmse,
        implied_tilt_deg: 0.0,
        implied_scale: 1.0,
    }
}

/// Two terrestrial scans of the building from opposite sides, overlapping in
/// x 7 to 13, with the truth, exact pairs at building corners and a start
/// 1 degree and a few centimetres off.
struct Scene {
    target: Vec<Vec3>,
    moving: Vec<Vec3>,
    /// Moving world to target world.
    truth: Similarity,
    pairs: Vec<Pair>,
    start: Similarity,
}

fn tls_scene(n: usize, offset: Vec3, moving_shift: Vec3) -> Scene {
    let truth_scene =
        rigid([0.0, 0.0, 1.0], 0.2, [0.0; 3]).then(&rigid([1.0, 0.0, 0.0], 0.01, [0.5, -0.3, 0.1]));
    let back = inverse(&truth_scene);
    let place = |p: Vec3, by: Vec3| -> Vec3 { std::array::from_fn(|k| p[k] + offset[k] + by[k]) };
    let target = synth::building_tls(n, [-8.0, -6.0, 1.5], 0.002, 1)
        .into_iter()
        .filter(|p| p[0] < 13.0)
        .map(|p| place(p, [0.0; 3]))
        .collect();
    let moving = synth::building_tls(n, [28.0, 18.0, 1.5], 0.002, 2)
        .into_iter()
        .filter(|p| p[0] > 7.0)
        .map(|p| place(back.apply(p), moving_shift))
        .collect();
    let pairs = [
        [0.0, 0.0, 0.0],
        [20.0, 0.0, 0.0],
        [0.0, 12.0, 0.0],
        [0.0, 0.0, 6.0],
    ]
    .map(|corner| Pair {
        moving: place(back.apply(corner), [0.0; 3]),
        target: place(corner, [0.0; 3]),
        sigma_moving: 0.002,
        sigma_target: 0.002,
    })
    .to_vec();
    let truth = shift(offset.map(|c| -c))
        .then(&truth_scene)
        .then(&shift(offset));
    let centre: Vec3 = std::array::from_fn(|k| offset[k] + [10.0, 6.0, 3.0][k]);
    let off = shift(centre.map(|c| -c))
        .then(&rigid(
            [1.0, 2.0, 3.0],
            1.0_f64.to_radians(),
            [0.03, -0.04, 0.0],
        ))
        .then(&shift(centre));
    Scene {
        target,
        moving,
        start: truth.then(&off),
        truth,
        pairs,
    }
}

impl Scene {
    fn setup(&self, params: Params) -> Setup {
        Setup {
            region: Default::default(),
            pairs: self.pairs.clone(),
            start: solve_of(self.start, &self.pairs),
            params,
        }
    }

    fn clouds(&self) -> (CloudPoints, CloudPoints) {
        (
            synth::cloud(self.moving.clone(), 0.1),
            synth::cloud(self.target.clone(), 0.1),
        )
    }

    /// How far `estimate` is from the truth: the largest displacement of the
    /// building box corners (in the moving cloud) and the rotation, degrees.
    fn error(&self, estimate: &Similarity, offset: Vec3) -> (f64, f64) {
        let back = inverse(&self.truth);
        let mut worst: f64 = 0.0;
        for x in [0.0, 20.0] {
            for y in [0.0, 12.0] {
                for z in [0.0, 9.0] {
                    let target: Vec3 = std::array::from_fn(|k| [x, y, z][k] + offset[k]);
                    let moving = back.apply(target);
                    worst = worst.max(distance(estimate.apply(moving), self.truth.apply(moving)));
                }
            }
        }
        (worst, angle_deg(estimate.rotation, self.truth.rotation))
    }
}

const OFFSET: Vec3 = [1e6, 2e6, 50.0];

fn params() -> Params {
    Params {
        keep_vertical: false,
        ..Params::default()
    }
}

/// The georeferenced scene, dense enough that every level of the default run
/// finds normals in the overlap (40 000 points a cloud runs out of overlap at
/// the second level).
fn scene() -> &'static Scene {
    static SCENE: OnceLock<Scene> = OnceLock::new();
    SCENE.get_or_init(|| tls_scene(300_000, OFFSET, [0.0; 3]))
}

fn run_scene(scene: &Scene, setup: &Setup) -> (Refinement, ResidualField) {
    let (moving, target) = scene.clouds();
    refine_points(&moving, &target, setup, &cancel(), &|_| {}).unwrap()
}

/// The default run on the georeferenced scene, shared by the tests below.
fn reference() -> &'static (Refinement, ResidualField) {
    static RUN: OnceLock<(Refinement, ResidualField)> = OnceLock::new();
    RUN.get_or_init(|| run_scene(scene(), &scene().setup(params())))
}

fn assert_recovered(refinement: &Refinement) {
    let (corners, angle) = scene().error(&refinement.refined, OFFSET);
    assert!(
        corners < 1e-3 && angle < 0.01,
        "{corners} m {angle} deg\n{:#?}",
        refinement.levels,
    );
}

#[test]
fn tls_pair_recovers_the_transform() {
    let scene = scene();
    let (start_error, start_angle) = scene.error(&scene.start, OFFSET);
    assert!(
        start_error > 0.1 && start_angle > 0.9,
        "{start_error} {start_angle}"
    );
    let refinement = &reference().0;
    assert_recovered(refinement);
    assert_eq!(refinement.offered, Which::Refined);
    assert_eq!(refinement.pair_result, scene.start);
    assert!(refinement.warnings.is_empty());
    assert!(refinement.levels.iter().all(|l| l.stop == Stop::Converged));
    assert_eq!(refinement.levels.len(), 3);
}

#[test]
fn keep_vertical_only_turns_about_z() {
    let scene = scene();
    let (refinement, _) = run_scene(scene, &scene.setup(Params::default()));
    assert_ne!(refinement.refined, refinement.pair_result);
    // refined = start, then a world rotation: its x and y parts are the tilt.
    let [sx, sy, sz, sw] = refinement.pair_result.rotation;
    let [rx, ry, rz, rw] = refinement.refined.rotation;
    let (cx, cy, cz) = (-sx, -sy, -sz);
    let x = rw * cx + rx * sw + ry * cz - rz * cy;
    let y = rw * cy - rx * cz + ry * sw + rz * cx;
    assert!(x.abs() < 1e-12 && y.abs() < 1e-12, "{x} {y}");
}

#[test]
fn refine_without_pairs_starts_at_max_start() {
    let scene = scene();
    let setup = Setup {
        region: Default::default(),
        pairs: vec![],
        start: PairSolve {
            transform: scene.truth.then(&shift([0.03, -0.02, 0.01])),
            errors: vec![],
            rmse: 0.0,
            flagged: vec![],
            implied_tilt_deg: 0.0,
            implied_scale: 1.0,
        },
        // Above 4 h_0, so the threshold shows where it comes from.
        params: Params {
            max_start: 10.0,
            ..params()
        },
    };
    let (refinement, _) = run_scene(scene, &setup);
    assert_eq!(refinement.log[0].threshold, 10.0);
    // Without anchors the building overlap fixes the pose to a few mm.
    let (corners, angle) = scene.error(&refinement.refined, OFFSET);
    assert!(corners < 5e-3 && angle < 0.02, "{corners} m {angle} deg");
    assert_eq!(refinement.quality_pairs.pair_rmse, 0.0);
}

#[test]
fn no_overlap_stops_with_pair_result() {
    let scene = scene();
    let (mut moving, target) = scene.clouds();
    moving.points.iter_mut().for_each(|p| p[0] += 50.0);
    let (refinement, _) =
        refine_points(&moving, &target, &scene.setup(params()), &cancel(), &|_| {}).unwrap();
    assert_eq!(refinement.levels.len(), 1);
    assert_eq!(refinement.levels[0].stop, Stop::TooLittleOverlap);
    assert_eq!(refinement.refined, refinement.pair_result);
    assert!(refinement.log.is_empty());
    assert_eq!(
        refinement.warnings,
        ["Too little overlap at level 1 of 3: stopped with the last good estimate."]
    );
    let json = serde_json::to_string(&refinement).unwrap();
    assert_eq!(
        serde_json::from_str::<Refinement>(&json).unwrap(),
        refinement
    );
}

/// Coarse voxels far above the threshold leave too few samples to match,
/// while the finer levels match; large clouds at the default sample do this.
#[test]
fn a_starved_coarse_level_goes_on_to_the_finer_ones() {
    let scene = scene();
    let (mut moving, mut target) = scene.clouds();
    (moving.spacing, target.spacing) = (0.35, 0.35);
    let (refinement, _) =
        refine_points(&moving, &target, &scene.setup(params()), &cancel(), &|_| {}).unwrap();
    assert_eq!(refinement.levels[0].stop, Stop::TooLittleOverlap);
    assert_eq!(refinement.levels.len(), 3, "{:#?}", refinement.levels);
    assert_ne!(refinement.levels[2].stop, Stop::TooLittleOverlap);
    assert_eq!(
        refinement.warnings,
        ["Too little overlap at level 1 of 3: went on to the next level."]
    );
}

#[test]
fn zero_precision_picks_stay_finite() {
    let scene = scene();
    let mut setup = scene.setup(params());
    setup.pairs.iter_mut().for_each(|p| {
        p.sigma_moving = 0.0;
        p.sigma_target = 0.0;
    });
    setup.pairs.push(setup.pairs[1]);
    setup.start = solve_of(scene.start, &setup.pairs);
    let (refinement, _) = run_scene(scene, &setup);
    for row in &refinement.log {
        let numbers = [
            row.h,
            row.threshold,
            row.rmse,
            row.overlap,
            row.rotation_step_deg,
            row.translation_step,
            row.scale,
        ];
        assert!(numbers.iter().all(|x| x.is_finite()), "{row:?}");
    }
    assert!(!refinement.log.is_empty());
    assert_recovered(&refinement);
}

#[test]
fn cancel_returns_cancelled() {
    let scene = scene();
    let (moving, target) = scene.clouds();
    let stop = cancel();
    let result = refine_points(&moving, &target, &scene.setup(params()), &stop, &|event| {
        if matches!(event, Event::Iteration(..)) {
            stop.store(true, Ordering::Release);
        }
    });
    assert!(matches!(result, Err(Error::Cancelled)));

    let small = tls_scene(30_000, [0.0; 3], [0.0; 3]);
    let (_a, moving) = synth::octree(&small.moving, 1.0);
    let (_b, target) = synth::octree(&small.target, 1.0);
    let stop = cancel();
    let result = refine(
        &octree_input(&moving),
        &octree_input(&target),
        &small.setup(Params {
            sample: 20_000,
            ..params()
        }),
        &stop,
        &|event| {
            if matches!(event, Event::Read { .. }) {
                stop.store(true, Ordering::Release);
            }
        },
    );
    assert!(matches!(result, Err(Error::Cancelled)));
}

fn octree_input(octree: &Octree) -> CloudInput<'_> {
    CloudInput {
        octree,
        local_to_world: shift(octree.metadata().offset).matrix(),
        eligible: &all,
    }
}

#[test]
fn refine_on_octrees_aligns_two_scans() {
    // 30 000 points a scan leave too little overlap with normals at the
    // second level and stop near 2.5 mm; 100 000 reach about 1 mm.
    let small = tls_scene(100_000, [0.0; 3], [0.0; 3]);
    let (_a, moving) = synth::octree(&small.moving, 0.5);
    let (_b, target) = synth::octree(&small.target, 0.5);
    let setup = small.setup(Params {
        sample: 50_000,
        levels: 2,
        ..params()
    });
    let events = Mutex::new(Vec::new());
    let (refinement, _) = refine(
        &octree_input(&moving),
        &octree_input(&target),
        &setup,
        &cancel(),
        &|event| events.lock().unwrap().push(event),
    )
    .unwrap();
    let events = events.into_inner().unwrap();
    assert!(matches!(events[0], Event::Read { .. }));
    let rows: Vec<_> = events
        .iter()
        .filter_map(|e| match e {
            Event::Iteration(row, estimate) => Some((*row, *estimate)),
            Event::Read { .. } => None,
        })
        .collect();
    assert!(!rows.is_empty(), "{:#?}", refinement);
    assert!(refinement.log.contains(&rows[0].0));
    assert_eq!(rows.len(), refinement.log.len());
    assert_eq!(rows.last().unwrap().1, refinement.refined);
    let names: Vec<&str> = refinement.timings.iter().map(|t| t.0.as_str()).collect();
    assert_eq!(names[..2], ["load moving", "load target"]);
    let (corners, angle) = small.error(&refinement.refined, [0.0; 3]);
    assert!(
        corners < 2e-3 && angle < 0.02,
        "{corners} m {angle} deg {:#?}",
        refinement.levels
    );
}

#[test]
fn refine_loads_the_moving_cloud_in_its_own_frame() {
    // The moving cloud sits 200 m from the target; the pair result brings it back.
    let far = [200.0, 0.0, 0.0];
    let small = tls_scene(100_000, [0.0; 3], [0.0; 3]);
    let (_a, moving) = synth::octree(&small.moving, 0.5);
    let (_b, target) = synth::octree(&small.target, 0.5);
    let pairs: Vec<Pair> = small
        .pairs
        .iter()
        .map(|p| Pair {
            moving: std::array::from_fn(|k| p.moving[k] + far[k]),
            ..*p
        })
        .collect();
    let setup = Setup {
        region: Default::default(),
        start: solve_of(shift(far.map(|c| -c)).then(&small.start), &pairs),
        pairs,
        params: Params {
            sample: 50_000,
            levels: 2,
            ..params()
        },
    };
    let offset = moving.metadata().offset;
    let moving_input = CloudInput {
        octree: &moving,
        local_to_world: shift(std::array::from_fn(|k| offset[k] + far[k])).matrix(),
        eligible: &all,
    };
    let (refinement, _) = refine(
        &moving_input,
        &octree_input(&target),
        &setup,
        &cancel(),
        &|_| {},
    )
    .unwrap();
    assert!(refinement.sampling[0].points_read > 0, "{refinement:#?}");
    let (corners, angle) = small.error(&shift(far).then(&refinement.refined), [0.0; 3]);
    assert!(
        corners < 2e-3 && angle < 0.02,
        "{corners} m {angle} deg {:#?}",
        refinement.levels
    );
}

#[test]
fn residuals_are_signed_and_missing_is_nan() {
    let (_, field) = reference();
    let matrix = shift(OFFSET).matrix();
    // Probes on the façade at x 0, pushed 5 mm either way along its normal.
    let wall = |dx: f64| -> Vec<[f32; 3]> {
        (0..21)
            .flat_map(|i| {
                (0..9).map(move |j| [dx as f32, 1.0 + 0.5 * i as f32, 1.0 + 0.5 * j as f32])
            })
            .collect()
    };
    // The median over the probes averages the 2 mm noise of the target samples.
    let median = |dx: f64| {
        let mut r: Vec<f32> = field
            .residuals(&wall(dx), &matrix)
            .into_iter()
            .filter(|r| r.is_finite())
            .collect();
        assert!(r.len() > 100, "{}", r.len());
        r.sort_by(f32::total_cmp);
        f64::from(r[r.len() / 2])
    };
    let (inside, outside) = (median(0.005), median(-0.005));
    assert!((inside.abs() - 0.005).abs() < 1e-3, "{inside}");
    assert!((outside.abs() - 0.005).abs() < 1e-3, "{outside}");
    assert!(inside * outside < 0.0, "{inside} {outside}");

    let far = field.residuals(&[[-10.0, 6.0, 3.0]], &matrix);
    assert!(far[0].is_nan());
    assert!(field.cutoff() > 0.0);
}

#[test]
fn guard_accepts_an_improvement() {
    let refinement = &reference().0;
    assert_eq!(refinement.offered, Which::Refined);
    let (pairs, refined) = (&refinement.quality_pairs, &refinement.quality_refined);
    assert!(
        refined.score < pairs.score,
        "{} {}",
        refined.score,
        pairs.score
    );
    assert_eq!(pairs.pair_errors.len(), 4);
    assert!(refined.pair_rmse <= pairs.pair_rmse.max(refinement.pair_slack));
    assert!(refinement.warnings.is_empty());
    assert!(refinement.refusal.is_none());
}

/// A corridor 0.5 m square and 30 m long along X (floor and two walls), with a
/// cross wall at x `cross`, on a 0.02 m lattice that keeps points off the
/// sampling cell edges.
fn corridor(cross: f64) -> Vec<Vec3> {
    let h = 0.02;
    let steps = |len: f64| -> Vec<f64> {
        (0..(len / h).round() as usize)
            .map(|i| (i as f64 + 0.37) * h)
            .collect()
    };
    let mut points = Vec::new();
    for x in steps(30.0) {
        for s in steps(0.5) {
            points.extend([[x, s, 0.0], [x, 0.0, s], [x, 0.5, s]]);
        }
    }
    for y in steps(0.5) {
        for z in steps(0.5) {
            points.push([cross, y, z]);
        }
    }
    points
}

#[test]
fn guard_rejects_a_drifting_corridor() {
    // Only the cross wall holds the corridor along X, and the two clouds
    // disagree on where it stands, so the refine slides 5 cm away from the
    // exact pairs.
    let target = synth::cloud(corridor(15.0), 0.02);
    let moving = synth::cloud(corridor(15.05), 0.02);
    let pairs: Vec<Pair> = [
        [2.0, 0.0, 0.25],
        [28.0, 0.0, 0.25],
        [2.0, 0.5, 0.25],
        [28.0, 0.5, 0.25],
    ]
    .map(|p| Pair {
        moving: p,
        target: p,
        sigma_moving: 0.002,
        sigma_target: 0.002,
    })
    .to_vec();
    let setup = Setup {
        region: Default::default(),
        start: solve_of(Similarity::IDENTITY, &pairs),
        pairs,
        params: Params {
            anchor_weight: 0.0,
            levels: 1,
            ..params()
        },
    };
    let (refinement, _) = refine_points(&moving, &target, &setup, &cancel(), &|_| {}).unwrap();
    let (pairs, refined) = (&refinement.quality_pairs, &refinement.quality_refined);
    assert_eq!(
        refinement.offered,
        Which::Pairs,
        "{:#?}",
        refinement.warnings
    );
    assert!(refined.score < pairs.score, "the score arm accepts it");
    assert!(
        refined.pair_rmse > refinement.pair_slack,
        "{} {}",
        refined.pair_rmse,
        refinement.pair_slack
    );
    // The thin corridor also rolls freely about its axis (weak about X).
    let refusals: Vec<_> = refinement
        .warnings
        .iter()
        .filter(|w| w.starts_with("Refine "))
        .collect();
    assert_eq!(refusals.len(), 1, "{:?}", refinement.warnings);
    let warning = refusals[0];
    assert_eq!(
        refinement.refusal.as_deref(),
        refinement.warnings.last().map(String::as_str)
    );
    assert!(warning.starts_with("Refine "));
    assert!(
        warning.starts_with(
            "Refine moved the pairs more than their pick precision (pair RMSE 0.0 mm to "
        ),
        "{warning}"
    );
    assert!(
        warning.ends_with(" mm). Keeping the current alignment.")
            && warning.contains(" mm, allowed "),
        "{warning}"
    );
}

fn range(rng: &mut Rng, low: f64, high: f64) -> f64 {
    low + (high - low) * rng.next_unit()
}

/// Uniform noise of standard deviation `sigma`.
fn noise(rng: &mut Rng, sigma: f64) -> f64 {
    sigma * 3f64.sqrt() * range(rng, -1.0, 1.0)
}

/// Side of the plates, metres.
const PLATE: f64 = 0.6;
/// Lift of the façade and wall plates, so no two plates touch.
const GAP: f64 = 0.3;

/// Three plates of the hall between x `a` and `b`: floor, façade and, when
/// `wall` lies between them, a wall facing X; `density` points per m², 2 mm
/// noise. The plates stand clear of each other (more than the evaluation
/// cutoff), so no point has a target on another plane within reach.
fn plates(rng: &mut Rng, (a, b): (f64, f64), wall: f64, density: f64) -> Vec<Vec3> {
    let side = (b - a) * PLATE;
    let area = 2.0 * side
        + if (a..=b).contains(&wall) {
            PLATE * PLATE
        } else {
            0.0
        };
    (0..(density * area) as usize)
        .map(|_| {
            let t = rng.next_unit() * area;
            let (u, v) = (rng.next_unit(), rng.next_unit());
            let p = if t < side {
                [a + u * (b - a), v * PLATE, 0.0]
            } else if t < 2.0 * side {
                [a + u * (b - a), 0.0, GAP + v * PLATE]
            } else {
                [wall, GAP + u * PLATE, GAP + v * PLATE]
            };
            p.map(|c| c + noise(rng, 0.002))
        })
        .collect()
}

/// The moving cloud, the target and the setup of one random case: a yaw of up
/// to 3 degrees and a shift of up to 10 cm between the clouds, picks with 1 to
/// 5 mm of error, an overlap of 10 to 80 % of the scene along X (the region
/// clips to it and holds an X wall), the target 1 to 50 times denser.
fn random_case(seed: u64) -> (CloudPoints, CloudPoints, Setup) {
    let mut rng = Rng::new(seed + 1);
    let yaw = range(&mut rng, -3.0, 3.0).to_radians();
    let by = [(); 3].map(|_| range(&mut rng, -0.057, 0.057));
    let sigma = range(&mut rng, 0.001, 0.005);
    let ratio = range(&mut rng, 1.0, 50.0);
    let spacing = range(&mut rng, 0.035, 0.045);

    // The scene is 1.5 m long; the target sees its left part, the moving cloud
    // the right one.
    let width = 1.5 * range(&mut rng, 0.1, 0.8);
    let wall = range(&mut rng, 0.3, 1.2);
    let low = (wall - rng.next_unit() * width).clamp(0.0, 1.5 - width);
    let high = low + width;
    let density = 1.0 / (spacing * spacing);
    let moving = plates(&mut rng, (low, 1.5), wall, density);
    let target = plates(&mut rng, (0.0, high), wall, density * ratio);
    // `back` takes the scene to the moving cloud's frame.
    let back = inverse(&rigid([0.0, 0.0, 1.0], yaw, by));
    let moving: Vec<Vec3> = moving.iter().map(|&p| back.apply(p)).collect();

    // A pick's 3-D error has standard deviation `sigma`.
    let mut jitter = |p: Vec3| -> Vec3 { p.map(|c| c + noise(&mut rng, sigma / 3f64.sqrt())) };
    let pairs: Vec<Pair> = [
        [low, 0.0, 0.0],
        [high, 0.0, 0.0],
        [low, PLATE, 0.0],
        [low, 0.0, GAP + PLATE],
    ]
    .map(|c| Pair {
        moving: jitter(back.apply(c)),
        target: jitter(c),
        sigma_moving: sigma,
        sigma_target: sigma,
    })
    .to_vec();
    let options = PairOptions {
        keep_vertical: true,
        estimate_scale: false,
    };
    let setup = Setup {
        region: Region {
            ops: Vec::new(),
            clip: Some(CloudClip {
                min: [low, -1.0, -1.0],
                max: [high, 1.0, 1.0],
                keep_inside: true,
                yaw: 0.0,
            }),
        },
        start: solve_pairs(&pairs, options).unwrap(),
        pairs,
        params: Params {
            levels: 2,
            ..Params::default()
        },
    };
    (
        synth::cloud(moving, spacing),
        synth::cloud(target, spacing / ratio.sqrt()),
        setup,
    )
}

// ponytail: the plan's 20 m hall with at most 3 000 points a cloud leaves
// 3 to 10 cm of spacing against a 20 cm cutoff: every case ended with too
// little overlap and S saturated. Three small plates keep the spacing well
// under the cutoff; the moving cloud stays under 3 000 points (the sparser
// side), the target takes the density ratio.
#[test]
fn never_worse_over_200_cases() {
    let mut better = 0;
    for seed in 0..200 {
        let (moving, target, setup) = random_case(seed);
        let (refinement, _) = refine_points(&moving, &target, &setup, &cancel(), &|_| {}).unwrap();
        let (pairs, refined) = (&refinement.quality_pairs, &refinement.quality_refined);
        let offered = match refinement.offered {
            Which::Pairs => pairs,
            Which::Refined => refined,
        };
        assert!(offered.score <= pairs.score, "case {seed}");
        if refinement.offered == Which::Pairs {
            let warning = refinement.warnings.last().unwrap();
            assert!(
                warning.ends_with(" mm). Keeping the current alignment."),
                "{warning}"
            );
        }
        better += usize::from(refined.score < pairs.score);
    }
    assert!(better >= 190, "refined beat the pairs in {better} of 200");
}

#[test]
fn bootstrap_sigma_is_small_and_seeded() {
    let sigma = &reference().0.sigma;
    for (i, s) in sigma[..6].iter().enumerate() {
        let s = s.unwrap_or_else(|| panic!("{sigma:?}"));
        let limit = if i < 3 { 0.01 } else { 1e-3 };
        assert!(
            s.is_finite() && s > 0.0 && s < limit,
            "{i}: {s} of {sigma:?}"
        );
    }
    assert_eq!(sigma[6], None, "scale is not estimated");

    let run = |seed| {
        let params = Params {
            seed,
            ..Params::default()
        };
        run_scene(scene(), &scene().setup(params)).0.sigma
    };
    let a = run(0x5EED);
    assert_eq!((a[0], a[1]), (None, None), "keep vertical");
    assert!(a[2..6].iter().all(Option::is_some), "{a:?}");
    assert_eq!(a, run(0x5EED));
    assert_ne!(a, run(0x5EEE));
}

/// A 30 m wall (normal Y) and a floor (normal Z), both long along X, and the
/// same lattice 1 cm off in Y and Z for the moving cloud.
fn wall_and_floor() -> (CloudPoints, CloudPoints, Setup) {
    let steps = |len: f64| -> Vec<f64> {
        (0..(len / 0.05) as usize)
            .map(|i| (i as f64 + 0.37) * 0.05)
            .collect()
    };
    let mut target = Vec::new();
    for x in steps(30.0) {
        for s in steps(3.0) {
            target.extend([[x, 0.0, s], [x, s, 0.0]]);
        }
    }
    let by = [0.013, 0.01, 0.007];
    let moving = target
        .iter()
        .map(|p| std::array::from_fn(|k| p[k] + by[k]))
        .collect();
    let pairs: Vec<Pair> = [
        [1.0, 0.0, 0.0],
        [29.0, 0.0, 0.0],
        [1.0, 0.0, 2.0],
        [1.0, 2.0, 0.0],
    ]
    .map(|p| Pair {
        moving: std::array::from_fn(|k| p[k] + by[k]),
        target: p,
        sigma_moving: 0.002,
        sigma_target: 0.002,
    })
    .to_vec();
    let setup = Setup {
        region: Default::default(),
        start: solve_of(Similarity::IDENTITY, &pairs),
        pairs,
        params: Params {
            anchor_weight: 0.0,
            ..params()
        },
    };
    (synth::cloud(moving, 0.1), synth::cloud(target, 0.1), setup)
}

#[test]
fn wall_and_floor_warn_along_x() {
    let (moving, target, setup) = wall_and_floor();
    let (refinement, _) = refine_points(&moving, &target, &setup, &cancel(), &|_| {}).unwrap();
    assert_eq!(refinement.weak, Some(Direction::AlongX), "{refinement:#?}");
    assert!(refinement.condition > 1e3, "{}", refinement.condition);
    let text = "Weakly constrained along X (long flat wall). Add a region with another wall or a pair along X.";
    assert!(
        refinement.warnings.iter().any(|w| w == text),
        "{:?}",
        refinement.warnings
    );

    let building = reference().0.clone();
    assert_eq!(building.weak, None);
    assert!(building.condition < 1e3, "{}", building.condition);
}

/// The building seen by two terrestrial scans, the target of the drone cases.
fn drone_target() -> &'static [Vec3] {
    static TARGET: OnceLock<Vec<Vec3>> = OnceLock::new();
    TARGET.get_or_init(|| {
        let mut points = synth::building_tls(60_000, [-8.0, -6.0, 1.5], 0.002, 1);
        points.extend(synth::building_tls(60_000, [28.0, 18.0, 1.5], 0.002, 2));
        points
    })
}

/// The drone cases: a few levels of coarse samples (the drone cloud is 0.5 m
/// apart), with a threshold under the half-metre they sit at, so a point finds
/// its own plane and not a parallel one.
fn drone_params() -> Params {
    Params {
        estimate_scale: true,
        levels: 2,
        max_start: 0.3,
        ..Params::default()
    }
}

/// A drone scan (20 mm noise, noise seed `seed`) the target sees `truth_scale`
/// times larger, started at `pair_scale` and a few centimetres and a fraction
/// of a degree off, with exact pairs at the building corners.
fn run_drone(truth_scale: f64, pair_scale: f64, seed: u64) -> Refinement {
    run_drone_with(truth_scale, pair_scale, seed, drone_params())
}

fn run_drone_with(truth_scale: f64, pair_scale: f64, seed: u64, params: Params) -> Refinement {
    run_drone_over(truth_scale, pair_scale, seed, params, &[], &[])
}

/// [`run_drone_with`] with more points of each cloud, all in the target frame.
fn run_drone_over(
    truth_scale: f64,
    pair_scale: f64,
    seed: u64,
    params: Params,
    extra_moving: &[Vec3],
    extra_target: &[Vec3],
) -> Refinement {
    let truth = Similarity {
        rotation: quat([0.0, 0.0, 1.0], 0.05),
        translation: [0.4, -0.3, 0.1],
        scale: truth_scale,
    };
    let back = inverse(&truth);
    let moving: Vec<Vec3> = synth::building_drone(4_000, 0.02, seed)
        .into_iter()
        .chain(extra_moving.iter().copied())
        .map(|p| back.apply(p))
        .collect();
    let pairs: Vec<Pair> = [
        [0.0, 0.0, 0.0],
        [20.0, 0.0, 0.0],
        [0.0, 12.0, 0.0],
        [0.0, 0.0, 6.0],
    ]
    .map(|corner| Pair {
        moving: back.apply(corner),
        target: corner,
        sigma_moving: 0.002,
        sigma_target: 0.002,
    })
    .to_vec();
    let centre = [10.0, 6.0, 3.0];
    let off = shift(centre.map(|c| -c))
        .then(&Similarity {
            rotation: quat([0.0, 0.0, 1.0], 0.5_f64.to_radians()),
            translation: [0.02, -0.03, 0.0],
            scale: pair_scale / truth_scale,
        })
        .then(&shift(centre));
    let setup = Setup {
        region: Default::default(),
        start: solve_of(truth.then(&off), &pairs),
        pairs,
        params,
    };
    let (moving, target) = (
        synth::cloud(moving, 0.5),
        synth::cloud([drone_target(), extra_target].concat(), 0.1),
    );
    refine_points(&moving, &target, &setup, &cancel(), &|_| {})
        .unwrap()
        .0
}

#[test]
fn drone_scale_is_recovered() {
    let refinement = run_drone(1.01, 1.01 * 1.003, 3);
    let scale = refinement.scale.as_ref().expect("scale is estimated");
    assert!((scale.pair_scale - 1.01 * 1.003).abs() < 1e-12, "{scale:?}");
    assert!(
        (scale.estimate - 1.01).abs() <= 2.0 * scale.sigma,
        "{scale:?}"
    );
    assert!(scale.significant, "{scale:?}");
    assert!(!scale.bound_hit, "{scale:?}");
    assert!(
        !refinement
            .warnings
            .iter()
            .any(|w| w.contains("not significant")),
        "{:?}",
        refinement.warnings
    );
    assert_eq!(refinement.refined.scale, scale.estimate);
    assert_eq!(refinement.sigma[6], Some(scale.sigma));
}

/// A drone sees more than the scans. Points that match only at the wrong scale
/// decide the truncated score, but not the fit of what both clouds share.
#[test]
fn partial_overlap_keeps_a_significant_scale() {
    // A far wall, and drone points 1 m apart (no normals, so the solve does
    // not see them) that lie on it at the pair scale and 0.6 m off at the truth.
    let wall: Vec<Vec3> = (0..=340)
        .flat_map(|y| {
            (0..=110).map(move |z| [70.0, -11.0 + f64::from(y) * 0.1, f64::from(z) * 0.1])
        })
        .collect();
    let stray: Vec<Vec3> = (0..20)
        .flat_map(|y| {
            (0..11).map(move |z| {
                let on_wall = [70.0, -9.75 + f64::from(y), 0.25 + f64::from(z)];
                let centre = [10.0, 6.0, 3.0];
                std::array::from_fn(|k| centre[k] + 1.01 * (on_wall[k] - centre[k]))
            })
        })
        .collect();
    let refinement = run_drone_over(1.01, 1.0, 3, drone_params(), &stray, &wall);
    let scale = refinement.scale.as_ref().expect("scale is estimated");
    assert!(scale.significant, "{scale:?}");
    assert!(
        scale.score_scaled > scale.score_fixed,
        "the case must put the truncated score against the scale: {scale:?}"
    );
    assert!(
        (refinement.refined.scale - 1.01).abs() < 1e-3,
        "{} {:?}",
        refinement.refined.scale,
        refinement.warnings
    );
    assert_eq!(
        refinement.offered,
        Which::Refined,
        "{:?}",
        refinement.warnings
    );
    assert!(
        !refinement.warnings.iter().any(|w| w.contains("cale")),
        "{:?}",
        refinement.warnings
    );
}

#[test]
fn scale_bound_clamps_and_warns() {
    let refinement = run_drone(1.05, 1.0, 3);
    let scale = refinement.scale.as_ref().expect("scale is estimated");
    assert!((scale.estimate - 1.02).abs() < 1e-12, "{scale:?}");
    assert!(scale.bound_hit, "{scale:?}");
    let text = "Scale hit its ±2 % bound. The estimate is not trustworthy; check the pairs or widen the bound.";
    assert!(
        refinement.warnings.iter().any(|w| w == text),
        "{:?}",
        refinement.warnings
    );
}

#[test]
fn insignificant_scale_keeps_the_pair_scale() {
    let refinement = run_drone(1.0, 1.0, 3);
    let scale = refinement.scale.as_ref().expect("scale is estimated");
    assert_eq!(refinement.refined.scale, 1.0);
    assert!(!scale.significant, "{scale:?}");
    let start = "Scale not significant: kept the pair scale (factor 1.0000000; with scale";
    assert!(
        refinement.warnings.iter().any(|w| w.starts_with(start)),
        "{:?}",
        refinement.warnings
    );
    assert_eq!(
        refinement.sigma[6], None,
        "the fixed run reports no scale sigma"
    );
}

#[test]
fn scale_bound_prints_without_float_noise() {
    let params = Params {
        scale_bound: 0.035,
        ..drone_params()
    };
    let refinement = run_drone_with(1.05, 1.0, 3, params);
    assert!(
        refinement
            .warnings
            .iter()
            .any(|w| w.starts_with("Scale hit its ±3.5 % bound.")),
        "{:?}",
        refinement.warnings
    );
}

/// Twenty noise draws of the drone: the reported scale sigma is the spread of
/// the estimates, to a factor 2.
#[test]
#[ignore]
fn scale_sigma_is_calibrated() {
    let (mut estimates, mut sigmas) = (Vec::new(), Vec::new());
    for seed in 1..=20 {
        let scale = run_drone(1.01, 1.01 * 1.003, seed)
            .scale
            .expect("scale is estimated");
        estimates.push(scale.estimate);
        sigmas.push(scale.sigma);
    }
    let mean = |v: &[f64]| v.iter().sum::<f64>() / v.len() as f64;
    let centre = mean(&estimates);
    let spread = (estimates.iter().map(|e| (e - centre).powi(2)).sum::<f64>() / 20.0).sqrt();
    let reported = mean(&sigmas);
    assert!(
        reported > spread / 2.0 && reported < spread * 2.0,
        "reported {reported}, spread {spread}"
    );
}

/// The octree TLS case with scale on, on a `threads`-thread pool; the record
/// as JSON, timings cleared.
fn octree_run_json(threads: usize) -> String {
    let small = tls_scene(100_000, [0.0; 3], [0.0; 3]);
    let (_a, moving) = synth::octree(&small.moving, 0.5);
    let (_b, target) = synth::octree(&small.target, 0.5);
    let setup = small.setup(Params {
        sample: 50_000,
        levels: 2,
        estimate_scale: true,
        ..params()
    });
    let pool = rayon::ThreadPoolBuilder::new()
        .num_threads(threads)
        .build()
        .unwrap();
    let (mut refinement, _) = pool
        .install(|| {
            refine(
                &octree_input(&moving),
                &octree_input(&target),
                &setup,
                &cancel(),
                &|_| {},
            )
        })
        .unwrap();
    assert!(refinement.scale.is_some() && !refinement.log.is_empty());
    refinement.timings.clear();
    serde_json::to_string(&refinement).unwrap()
}

#[test]
fn runs_are_bit_identical_across_threads() {
    let one = octree_run_json(1);
    assert_eq!(one, octree_run_json(1));
    assert_eq!(one, octree_run_json(8));
}

/// Seconds of the phases the spec budgets: loads, sampling and normals, and
/// the alignment levels.
fn phase_seconds(refinement: &Refinement) -> (f64, f64) {
    let (mut prepare, mut align) = (0.0, 0.0);
    for (name, seconds) in &refinement.timings {
        if name.starts_with("load ") || name.ends_with(" sampling") || name.ends_with(" normals") {
            prepare += seconds;
        } else if name
            .strip_prefix("level ")
            .is_some_and(|k| k.parse::<u32>().is_ok())
        {
            align += seconds;
        }
    }
    (prepare, align)
}

/// Spec 11.1 on a 1.5 M point terrestrial target and a 330 k point drone cloud
/// with trees, default parameters. Release builds assert the budgets; debug
/// builds only print.
#[test]
#[ignore]
fn register_performance() {
    let truth = rigid([0.0, 0.0, 1.0], 0.2, [0.5, -0.3, 0.1]);
    let back = inverse(&truth);
    let target = synth::building_tls(1_500_000, [-8.0, -6.0, 1.5], 0.002, 1);
    let moving: Vec<Vec3> = synth::building_drone(300_000, 0.02, 3)
        .into_iter()
        .chain(synth::trees(30_000, 4))
        .map(|p| back.apply(p))
        .collect();
    let (_a, moving) = synth::octree(&moving, 0.5);
    let (_b, target_tree) = synth::octree(&target, 0.4);

    let corners = [
        [0.0, 0.0, 0.0],
        [20.0, 0.0, 0.0],
        [0.0, 12.0, 0.0],
        [0.0, 0.0, 6.0],
    ];
    let pair = |target: Vec3| Pair {
        moving: back.apply(target),
        target,
        sigma_moving: 0.002,
        sigma_target: 0.002,
    };
    let pairs: Vec<Pair> = corners.map(pair).to_vec();
    let many: Vec<Pair> = (0..100)
        .map(|i| {
            let t = f64::from(i);
            pair([t % 20.0, (t * 7.0) % 12.0, (t * 3.0) % 6.0])
        })
        .collect();
    let started = Instant::now();
    solve_pairs(&many, PairOptions::default()).unwrap();
    let pair_solve = started.elapsed().as_secs_f64();

    let centre = [10.0, 6.0, 3.0];
    let off = shift(centre.map(|c| -c))
        .then(&rigid(
            [0.0, 0.0, 1.0],
            1.0_f64.to_radians(),
            [0.04, -0.05, 0.02],
        ))
        .then(&shift(centre));
    let setup = Setup {
        region: Default::default(),
        start: solve_of(truth.then(&off), &pairs),
        pairs,
        params: Params::default(),
    };

    let started = Instant::now();
    let first = Mutex::new(None);
    let (refinement, _) = refine(
        &octree_input(&moving),
        &octree_input(&target_tree),
        &setup,
        &cancel(),
        &|_| {
            first
                .lock()
                .unwrap()
                .get_or_insert(started.elapsed().as_secs_f64());
        },
    )
    .unwrap();
    let first = first.into_inner().unwrap().expect("an event");
    let (prepare, align) = phase_seconds(&refinement);

    // A second run, cancelled on its first finest-level iteration.
    let finest = setup.params.levels - 1;
    let stop = cancel();
    let asked = Mutex::new(None);
    let result = refine(
        &octree_input(&moving),
        &octree_input(&target_tree),
        &setup,
        &stop,
        &|event| {
            if matches!(event, Event::Iteration(row, _) if row.level == finest) {
                asked.lock().unwrap().get_or_insert_with(Instant::now);
                stop.store(true, Ordering::Release);
            }
        },
    );
    let cancel_latency = asked
        .into_inner()
        .unwrap()
        .expect("the finest level iterated")
        .elapsed()
        .as_secs_f64();
    assert!(matches!(result, Err(Error::Cancelled)));

    // Runs cancelled from a timer thread, so the flag lands in whatever phase
    // the engine is in. Latency is the flag set to the return of `refine`; a
    // run that finishes before its timer fires is complete and has none.
    let mut timed = Vec::new();
    for offset_ms in [20_u64, 60, 150] {
        let stop = cancel();
        let asked = Mutex::new(None);
        let (result, returned) = std::thread::scope(|scope| {
            scope.spawn(|| {
                std::thread::sleep(std::time::Duration::from_millis(offset_ms));
                *asked.lock().unwrap() = Some(Instant::now());
                stop.store(true, Ordering::Release);
            });
            let result = refine(
                &octree_input(&moving),
                &octree_input(&target_tree),
                &setup,
                &stop,
                &|_| {},
            );
            (result, Instant::now())
        });
        let latency = asked
            .into_inner()
            .unwrap()
            .filter(|asked| *asked <= returned)
            .map(|asked| (returned - asked).as_secs_f64());
        match result {
            Err(Error::Cancelled) => {}
            Ok(_) => assert!(latency.is_none(), "completed after its cancel"),
            Err(other) => panic!("cancel at {offset_ms} ms: {other}"),
        }
        timed.push((offset_ms, latency));
    }

    for (name, seconds) in &refinement.timings {
        println!("{name:>22} {seconds:8.3} s");
    }
    println!(
        "pair solve (100 pairs) {:.3} ms | first event {first:.3} s | load+sampling+normals {prepare:.3} s | levels {align:.3} s | cancel {cancel_latency:.3} s",
        pair_solve * 1000.0
    );
    for (offset_ms, latency) in &timed {
        println!("cancel at {offset_ms} ms: {latency:?} s");
    }
    println!(
        "levels {:?}\nsampling {:?}\nwarnings {:?}",
        refinement.levels, refinement.sampling, refinement.warnings
    );
    if cfg!(debug_assertions) {
        return;
    }
    assert!(pair_solve < 0.05, "pair solve {pair_solve} s");
    assert!(first < 1.0, "first event {first} s");
    assert!(prepare < 3.0, "load, sampling, normals {prepare} s");
    assert!(align < 5.0, "alignment levels {align} s");
    assert!(cancel_latency < 0.5, "cancel {cancel_latency} s");
    for (offset_ms, latency) in timed {
        assert!(
            latency.is_none_or(|l| l < 0.5),
            "cancel at {offset_ms} ms took {latency:?} s"
        );
    }
}

/// A hand placement: no pairs, `scene.start` pushed half a metre further off.
fn placed_setup(scene: &Scene, params: Params) -> Setup {
    let mut start = scene.start;
    start.translation[0] += 0.6;
    start.translation[1] -= 0.4;
    Setup {
        region: Default::default(),
        pairs: Vec::new(),
        start: solve_of(start, &[]),
        params: Params {
            auto: true,
            ..params
        },
    }
}

#[test]
fn automatic_refine_recovers_a_hand_placement() {
    let small = tls_scene(100_000, [0.0; 3], [0.0; 3]);
    let (_a, moving) = synth::octree(&small.moving, 0.5);
    let (_b, target) = synth::octree(&small.target, 0.5);
    let setup = placed_setup(&small, params());
    let (refinement, _) = refine(
        &octree_input(&moving),
        &octree_input(&target),
        &setup,
        &cancel(),
        &|_| {},
    )
    .unwrap();
    let passes = &refinement.passes;
    assert!(passes.len() >= 3, "{passes:#?}");
    assert!(passes
        .iter()
        .all(|p| p.seconds > 0.0 && p.moving_points > 0));
    assert_eq!(passes[0].max_start, 2.0);
    assert_eq!(passes.last().unwrap().max_start, 0.2);
    assert_eq!(refinement.offered, Which::Refined, "{passes:#?}");
    assert!(
        !refinement
            .warnings
            .iter()
            .any(|w| w.contains("Keeping the current alignment")),
        "{:?}",
        refinement.warnings
    );
    assert_eq!(refinement.pair_result, setup.start.transform);
    assert!(refinement.quality_refined.score < refinement.quality_pairs.score);
    assert_eq!(refinement.timings.last().unwrap().0, "total");
    let (corners, angle) = small.error(&refinement.refined, [0.0; 3]);
    assert!(
        corners < 25e-3 && angle < 0.1,
        "{corners} m {angle} deg {passes:#?}"
    );
}

#[test]
fn automatic_refine_with_pairs_fits_to_millimetres() {
    let small = tls_scene(100_000, [0.0; 3], [0.0; 3]);
    let (_a, moving) = synth::octree(&small.moving, 0.5);
    let (_b, target) = synth::octree(&small.target, 0.5);
    let setup = small.setup(Params {
        auto: true,
        ..params()
    });
    let (refinement, _) = refine(
        &octree_input(&moving),
        &octree_input(&target),
        &setup,
        &cancel(),
        &|_| {},
    )
    .unwrap();
    let (corners, angle) = small.error(&refinement.refined, [0.0; 3]);
    // Manual Fine align reaches about 1 mm here; cropping to the shared part
    // costs about 1 mm on this sparse scene.
    assert!(
        corners < 3e-3 && angle < 0.02,
        "{corners} m {angle} deg {:#?}",
        refinement.passes
    );
}

#[test]
fn automatic_refine_estimates_the_scale_in_the_last_pass() {
    let small = tls_scene(100_000, [0.0; 3], [0.0; 3]);
    // A drone cloud 1 % too small.
    let shrunk: Vec<Vec3> = small.moving.iter().map(|p| p.map(|c| c / 1.01)).collect();
    let (_a, moving) = synth::octree(&shrunk, 0.5);
    let (_b, target) = synth::octree(&small.target, 0.5);
    let mut setup = placed_setup(
        &small,
        Params {
            estimate_scale: true,
            ..params()
        },
    );
    setup.start = solve_of(small.start, &[]);
    let (refinement, _) = refine(
        &octree_input(&moving),
        &octree_input(&target),
        &setup,
        &cancel(),
        &|_| {},
    )
    .unwrap();
    let passes = &refinement.passes;
    let scaled: Vec<bool> = passes.iter().map(|p| p.estimate_scale).collect();
    assert_eq!(scaled.iter().filter(|s| **s).count(), 1, "{passes:#?}");
    assert!(scaled.last().unwrap());
    assert!(
        (refinement.refined.scale - 1.01).abs() < 1e-3,
        "{} {passes:#?} {:?}",
        refinement.refined.scale,
        refinement.warnings
    );
}

/// Pairs solved rigid for a drone cloud 2.6 % too small: every rigid pass moves
/// them, so the scale has to be free before the last pass.
#[test]
fn automatic_refine_frees_the_scale_when_a_rigid_pass_is_refused() {
    let small = tls_scene(100_000, [0.0; 3], [0.0; 3]);
    let shrunk: Vec<Vec3> = small.moving.iter().map(|p| p.map(|c| c / 1.026)).collect();
    let (_a, moving) = synth::octree(&shrunk, 0.5);
    let (_b, target) = synth::octree(&small.target, 0.5);
    // Picked away from the shared part, so the rigid solve leaves it most of a
    // metre off: out of reach of the last pass.
    let back = inverse(&small.truth);
    let pairs: Vec<Pair> = [
        [40.0, 0.0, 0.0],
        [60.0, 0.0, 0.0],
        [40.0, 12.0, 0.0],
        [40.0, 0.0, 6.0],
    ]
    .map(|corner| Pair {
        moving: back.apply(corner).map(|c| c / 1.026),
        target: corner,
        sigma_moving: 0.002,
        sigma_target: 0.002,
    })
    .to_vec();
    let start = solve_pairs(
        &pairs,
        PairOptions {
            keep_vertical: false,
            estimate_scale: false,
        },
    )
    .unwrap();
    let setup = Setup {
        region: Default::default(),
        pairs,
        start,
        params: Params {
            auto: true,
            estimate_scale: true,
            scale_bound: 0.05,
            ..params()
        },
    };
    let (refinement, _) = refine(
        &octree_input(&moving),
        &octree_input(&target),
        &setup,
        &cancel(),
        &|_| {},
    )
    .unwrap();
    let passes = &refinement.passes;
    assert!(!passes[0].kept && !passes[0].estimate_scale, "{passes:#?}");
    assert!(
        (refinement.refined.scale - 1.026).abs() < 2e-3,
        "{} {passes:#?} {:?}",
        refinement.refined.scale,
        refinement.warnings
    );
    assert_eq!(refinement.offered, Which::Refined, "{passes:#?}");
    let report = refinement.scale.as_ref().expect("scale is estimated");
    assert_eq!(report.pair_scale, setup.start.transform.scale);
}

/// Pairs that agree with a start 1.5 m off: the widest pass finds the truth and
/// is refused for moving them, and the narrow ones cannot reach it.
#[test]
fn automatic_refine_warns_when_the_first_pass_is_refused() {
    let small = tls_scene(100_000, [0.0; 3], [0.0; 3]);
    let (_a, moving) = synth::octree(&small.moving, 0.5);
    let (_b, target) = synth::octree(&small.target, 0.5);
    let mut off = small.start;
    off.translation[0] += 1.5;
    let pairs: Vec<Pair> = small
        .pairs
        .iter()
        .map(|p| Pair {
            target: off.apply(p.moving),
            sigma_moving: 0.45,
            sigma_target: 0.45,
            ..*p
        })
        .collect();
    for estimate_scale in [true, false] {
        let setup = Setup {
            region: Default::default(),
            start: solve_of(off, &pairs),
            pairs: pairs.clone(),
            params: Params {
                auto: true,
                estimate_scale,
                anchor_weight: 0.0,
                ..params()
            },
        };
        let (refinement, _) = refine(
            &octree_input(&moving),
            &octree_input(&target),
            &setup,
            &cancel(),
            &|_| {},
        )
        .unwrap();
        let passes = &refinement.passes;
        assert!(!passes[0].kept, "{passes:#?}");
        assert_eq!(refinement.offered, Which::Refined, "{passes:#?}");
        assert_eq!(
            refinement
                .warnings
                .iter()
                .any(|w| w.starts_with("The first pass was refused: ")),
            estimate_scale,
            "{:?} {passes:#?}",
            refinement.warnings
        );
    }
}

#[test]
fn automatic_refine_without_shared_points_keeps_the_start() {
    let small = tls_scene(20_000, [0.0; 3], [0.0; 3]);
    let (_a, moving) = synth::octree(&small.moving, 0.5);
    let (_b, target) = synth::octree(&small.target, 0.5);
    let mut setup = placed_setup(&small, params());
    let mut far = small.start;
    far.translation[0] += 500.0;
    setup.start = solve_of(far, &[]);
    let (refinement, _) = refine(
        &octree_input(&moving),
        &octree_input(&target),
        &setup,
        &cancel(),
        &|_| {},
    )
    .unwrap();
    assert_eq!(refinement.offered, Which::Pairs);
    assert!(refinement.refusal.is_some());
    assert_eq!(refinement.refined, far);
    assert!(refinement.passes.iter().all(|p| !p.kept));
}

#[test]
fn biased_anchors_that_hold_the_cloud_off_the_surfaces_are_reported() {
    let scene = scene();
    let bias = [0.1, 0.0, 0.0];
    let run = |anchor_weight| {
        let mut setup = scene.setup(Params {
            anchor_weight,
            ..params()
        });
        for pair in &mut setup.pairs {
            pair.target = std::array::from_fn(|k| pair.target[k] + bias[k]);
        }
        setup.start = solve_of(scene.start.then(&shift(bias)), &setup.pairs);
        run_scene(scene, &setup).0
    };
    let warned = |r: &Refinement| r.warnings.iter().any(|w| w.contains("untick anchors"));
    let held = run(0.2);
    assert!(warned(&held), "{:?}", held.warnings);
    let free = run(0.0);
    assert!(!warned(&free), "{:?}", free.warnings);
}

#[test]
fn keep_vertical_that_holds_a_tilted_cloud_is_reported() {
    let scene = scene();
    let centre: Vec3 = std::array::from_fn(|k| OFFSET[k] + [10.0, 6.0, 3.0][k]);
    let tilt = shift(centre.map(|c| -c))
        .then(&rigid([1.0, 0.0, 0.0], 0.5_f64.to_radians(), [0.0; 3]))
        .then(&shift(centre));
    let run = |start| {
        let mut setup = scene.setup(Params::default());
        setup.start = solve_of(start, &setup.pairs);
        run_scene(scene, &setup).0
    };
    let warned = |r: &Refinement| {
        r.warnings
            .iter()
            .any(|w| w.contains("untick Keep vertical"))
    };
    let tilted = run(scene.truth.then(&tilt));
    assert!(warned(&tilted), "{:?}", tilted.warnings);
    let level = run(scene.truth.then(&shift([0.03, -0.02, 0.01])));
    assert!(!warned(&level), "{:?}", level.warnings);
}
