//! Registration engine over synthetic octrees.

mod common;

use std::sync::atomic::AtomicBool;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex, OnceLock};

use cirrus_core::register::{
    load, refine, refine_points, CloudInput, CloudPoints, Event, Pair, PairSolve, Params,
    Refinement, ResidualField, Setup, Similarity, Stop, Vec3, Which,
};
use cirrus_core::{Aabb, CancelToken, Error, NodeData, Octree};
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
        scale: 1.0,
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
