//! Every point reader honours `Octree::apply_mask`. The cache holds two flat
//! patches 50 m apart and the mask keeps the west one, so reading a dropped
//! point shows in every case. Each case also runs on the full handle, to prove
//! it would see the dropped patch.

mod common;

use std::sync::atomic::AtomicBool;
use std::sync::Arc;

use cirrus_core::c2c::{c2c, c2c_loaded, C2cCloud};
use cirrus_core::edits::{
    run_filter, select as select_layer, ClipFrame, FilterSpec, LassoGeometry, LayerKind, LayerSpec,
    Members, SelectOp,
};
use cirrus_core::export::{export_las, ExportCloud, ExportOptions};
use cirrus_core::features::{features, Feature};
use cirrus_core::ground::{cloth, ground_members, hag_members, Terrain};
use cirrus_core::m3c2::{m3c2, M3c2Params};
use cirrus_core::plane::{flatness, Vec3};
use cirrus_core::planes::{detect_planes, PlaneParams};
use cirrus_core::register::{load, CloudInput};
use cirrus_core::section::{extract_slab, SlabCloud};
use cirrus_core::snap::gather;
use cirrus_core::thin::thin_overlaps;
use cirrus_core::vegetation::vegetation;
use cirrus_core::{Aabb, NodeData, Octree, Result};
use common::synth::{octree, patch};

/// Global x between the kept (west) and the dropped (east) patch.
const SPLIT: f64 = 25.0;
/// Centre of the dropped patch.
const EAST: Vec3 = [51.0, 1.0, 3.0];

struct Fixture {
    /// Holds the converted trees on disk.
    _dirs: [tempfile::TempDir; 2],
    full: Octree,
    masked: Arc<Octree>,
    /// A second cloud lying 1 cm over the dropped patch only.
    probe: Octree,
}

fn square(centre: Vec3, seed: u64) -> Vec<Vec3> {
    let (x, y) = ([1.0, 0.0, 0.0], [0.0, 1.0, 0.0]);
    patch(centre, x, y, 2.0, 2.0, 0.02, 0.001, seed)
}

/// Node names in traversal order.
fn names(octree: &Octree) -> Vec<String> {
    let mut out = Vec::new();
    let mut stack = vec![octree.root()];
    while let Some(id) = stack.pop() {
        out.push(octree.node_name(id));
        stack.extend(octree.try_children(id).unwrap());
    }
    out
}

/// Every node name with its global positions, as this handle reads them.
fn nodes(octree: &Octree) -> Vec<(String, Vec<Vec3>)> {
    let mut out = Vec::new();
    let mut stack = vec![octree.root()];
    while let Some(id) = stack.pop() {
        let positions = octree
            .read_positions(id)
            .unwrap()
            .into_iter()
            .map(|q| octree.quantizer().dequantize_global(q))
            .collect();
        out.push((octree.node_name(id), positions));
        stack.extend(octree.try_children(id).unwrap());
    }
    out
}

/// The points `keep` accepts, in this handle's numbering.
fn select(octree: &Octree, keep: impl Fn(Vec3) -> bool) -> Members {
    let mut members = Members::default();
    for (name, positions) in nodes(octree) {
        let indices = (0..positions.len() as u32)
            .filter(|&i| keep(positions[i as usize]))
            .collect();
        members.insert(&name, positions.len() as u32, indices);
    }
    members
}

fn fixture() -> Fixture {
    let east = square(EAST, 2);
    let (a, full) = octree(&[square([1.0, 1.0, 0.0], 1), east.clone()].concat(), 0.5);
    let over: Vec<Vec3> = east.iter().map(|p| [p[0], p[1], p[2] + 0.01]).collect();
    let (b, probe) = octree(&over, 0.5);
    let mut masked = Octree::open(&a.path().join("out.octree")).unwrap();
    masked
        .apply_mask(Arc::new(select(&full, |p| p[0] < SPLIT)))
        .unwrap();
    Fixture {
        _dirs: [a, b],
        full,
        masked: Arc::new(masked),
        probe,
    }
}

fn kept(f: &Fixture) -> u64 {
    f.masked.metadata().points
}

fn to_world(octree: &Octree) -> [[f64; 4]; 4] {
    let o = octree.metadata().offset;
    [
        [1.0, 0.0, 0.0, 0.0],
        [0.0, 1.0, 0.0, 0.0],
        [0.0, 0.0, 1.0, 0.0],
        [o[0], o[1], o[2], 1.0],
    ]
}

fn cloud(octree: &Octree) -> C2cCloud<'_> {
    C2cCloud {
        octree,
        local_to_world: to_world(octree),
    }
}

fn token() -> Arc<AtomicBool> {
    Arc::new(AtomicBool::new(false))
}

fn all(_: &str, data: &NodeData) -> Vec<bool> {
    vec![true; data.len()]
}

/// How many of `members` lie east, after checking each index exists on `octree`.
fn east_of(octree: &Octree, members: &Members) -> usize {
    let nodes = nodes(octree);
    let mut east = 0;
    for name in members.nodes() {
        let positions = &nodes.iter().find(|(n, _)| n == name).unwrap().1;
        for i in members.get(name).unwrap().iter() {
            east += usize::from(positions[i as usize][0] > SPLIT);
        }
    }
    east
}

#[test]
fn export() {
    let f = fixture();
    let out = tempfile::tempdir().unwrap();
    let options = ExportOptions {
        classes: vec![0],
        rgb: false,
        laz: false,
        fields: Vec::new(),
    };
    let write = |octree: Arc<Octree>, file: &str| {
        let local_to_world = to_world(&octree);
        let cloud = ExportCloud {
            octree,
            layers: Vec::new(),
            local_to_world,
            fields: Vec::new(),
        };
        export_las(
            &[cloud],
            &out.path().join(file),
            &options,
            &token(),
            &|_, _| {},
        )
        .unwrap()
        .points
    };
    assert_eq!(write(Arc::clone(&f.masked), "part.las"), kept(&f));
    let dir = f._dirs[0].path().join("out.octree");
    let full = Arc::new(Octree::open(&dir).unwrap());
    assert_eq!(write(full, "full.las"), f.full.metadata().points);
    assert!(kept(&f) < f.full.metadata().points);
}

/// Values written and how many of them are finite.
fn run_c2c(compared: &Octree, reference: &Octree) -> (u64, u64) {
    let (mut written, mut finite) = (0, 0);
    c2c(
        &cloud(compared),
        &cloud(reference),
        0.5,
        1 << 20,
        2,
        None,
        &token(),
        &|_| {},
        &mut |_, _, run| {
            written += run.len() as u64;
            finite += run.iter().filter(|v| v.is_finite()).count() as u64;
            Ok(())
        },
    )
    .unwrap();
    (written, finite)
}

#[test]
fn c2c_compared_and_reference() {
    let f = fixture();
    let probe = f.probe.metadata().points;
    assert_eq!(run_c2c(&f.probe, &f.full), (probe, probe));
    assert_eq!(run_c2c(&f.probe, &f.masked), (probe, 0));
    let total = f.full.metadata().points;
    assert_eq!(run_c2c(&f.full, &f.probe), (total, probe));
    assert_eq!(run_c2c(&f.masked, &f.probe), (kept(&f), 0));
}

#[test]
fn c2c_loaded_nodes() {
    let f = fixture();
    let run = |compared: &Octree, reference: &Octree| {
        let (values, _) = c2c_loaded(
            &cloud(compared),
            &cloud(reference),
            0.5,
            &names(compared),
            &names(reference),
            &token(),
        )
        .unwrap();
        let written: u64 = values.iter().map(|(_, v)| v.len() as u64).sum();
        let finite: u64 = values
            .iter()
            .map(|(_, v)| v.iter().filter(|v| v.is_finite()).count() as u64)
            .sum();
        (written, finite)
    };
    let probe = f.probe.metadata().points;
    assert_eq!(run(&f.probe, &f.full), (probe, probe));
    assert_eq!(run(&f.probe, &f.masked), (probe, 0));
    assert_eq!(run(&f.masked, &f.probe), (kept(&f), 0));
}

#[test]
fn m3c2_compared_and_reference() {
    let f = fixture();
    let run = |compared: &Octree, reference: &Octree| {
        let (mut written, mut finite) = (0, 0);
        m3c2(
            &cloud(compared),
            &cloud(reference),
            &M3c2Params::default(),
            1 << 20,
            2,
            None,
            &token(),
            &|_| {},
            &mut |_, _, run| {
                written += run.len() as u64;
                finite += run.iter().filter(|v| v.is_finite()).count() as u64;
                Ok(())
            },
            &mut |_| Ok(()),
        )
        .unwrap();
        (written, finite)
    };
    assert!(run(&f.probe, &f.full).1 > 0);
    assert_eq!(run(&f.probe, &f.masked).1, 0);
    assert_eq!(run(&f.masked, &f.probe), (kept(&f), 0));
}

#[test]
fn thin_overlaps_both_sides() {
    let f = fixture();
    let thin = |thinned: &Octree, other: &Octree| {
        thin_overlaps(
            &cloud(thinned),
            &[cloud(other)],
            1,
            0.05,
            1 << 20,
            2,
            &token(),
            &|_| {},
        )
        .unwrap()
    };
    assert!(thin(&f.probe, &f.full).selected > 0);
    assert_eq!(thin(&f.probe, &f.masked).selected, 0);
    assert!(thin(&f.full, &f.probe).selected > 0);
    let part = thin(&f.masked, &f.probe);
    assert_eq!((part.points, part.selected), (kept(&f), 0));
}

#[test]
fn planes() {
    let f = fixture();
    let run = |octree: &Octree| {
        let (planes, _) = detect_planes(
            &cloud(octree),
            &names(octree),
            &|_, _, _| true,
            &PlaneParams::default(),
            &token(),
            &|_| {},
        )
        .unwrap();
        (
            planes.len(),
            planes.iter().filter(|p| p.box_centre[0] > SPLIT).count(),
        )
    };
    assert!(run(&f.full).1 > 0);
    let (found, east) = run(&f.masked);
    assert!(found > 0);
    assert_eq!(east, 0);
}

#[test]
fn ground() {
    let f = fixture();
    let run = |octree: &Octree| {
        let (terrain, stats) = cloth(octree, 2, 0.5, 0.1, &all, &token(), &|_, _| {}).unwrap();
        // The cloth reads the nodes of the levels up to `stats.level`.
        let read: usize = nodes(octree)
            .iter()
            .filter(|(name, _)| name.len() <= stats.level as usize + 1)
            .map(|(_, points)| points.len())
            .sum();
        assert_eq!(stats.sample_points, read as u64);
        (terrain, stats.sample_points)
    };
    let (terrain, full_read) = run(&f.full);
    let (_, masked_read) = run(&f.masked);
    assert!(masked_read < full_read);

    let near = |octree: &Octree| {
        ground_members(octree, &terrain, 0.5, &all, &token(), &|_, _| {}).unwrap()
    };
    assert!(east_of(&f.full, &near(&f.full)) > 0);
    assert!(near(&f.masked).point_count() > 0);
    assert_eq!(east_of(&f.masked, &near(&f.masked)), 0);

    let band = |octree: &Octree| {
        hag_members(
            octree,
            &terrain,
            None,
            [-10.0, 10.0],
            &all,
            &token(),
            &|_, _| {},
        )
        .unwrap()
    };
    assert_eq!(band(&f.masked).point_count(), kept(&f));
    assert_eq!(east_of(&f.masked, &band(&f.masked)), 0);
}

#[test]
fn vegetation_candidates() {
    let f = fixture();
    // Flat at z 0 under both patches.
    let terrain = Terrain {
        origin: [-10.0, -10.0],
        cell: 100.0,
        cols: 2,
        rows: 2,
        z: vec![0.0; 4],
    };
    let spec = FilterSpec::Vegetation {
        model: 1,
        low: -10.0,
        high: 10.0,
        scatter_over: 0.0,
        planarity_under: 1.0,
        to_ground: None,
    };
    let run = |octree: &Octree| {
        vegetation(octree, &terrain, &spec, &all, 1 << 20, &token(), &|_, _| {}).unwrap()
    };
    let (members, stats) = run(&f.full);
    assert_eq!(stats.candidates, f.full.metadata().points);
    assert!(east_of(&f.full, &members) > 0);
    let (members, stats) = run(&f.masked);
    assert_eq!(stats.candidates, kept(&f));
    assert!(members.point_count() > 0);
    assert_eq!(east_of(&f.masked, &members), 0);
}

#[test]
fn feature_values() {
    let f = fixture();
    // Indices in cache numbering: more than the masked handle holds.
    let keep = select(&f.full, |_| true);
    let mut written = 0;
    let stats = features(
        &cloud(&f.masked),
        &keep,
        0.1,
        &[Feature::Planarity],
        [0.0, 0.0, 10.0],
        1 << 20,
        &token(),
        &|_| {},
        &mut |_, _, _, run| {
            written += run.len() as u64;
            Ok(())
        },
    )
    .unwrap();
    assert_eq!((stats.points, written), (kept(&f), kept(&f)));
    assert!(stats.points < f.full.metadata().points);
}

#[test]
fn flatness_fit() {
    let f = fixture();
    let keep = select(&f.full, |_| true);
    let fit = flatness(
        &cloud(&f.masked),
        &keep,
        [0.0, 0.0, 10.0],
        2.0,
        &token(),
        &|_| {},
        &mut |_, _, _| Ok(()),
    )
    .unwrap();
    assert_eq!(fit.points, kept(&f));
    assert!(
        fit.plane.centre[0] < SPLIT && fit.rms < 0.01,
        "{:?}",
        fit.plane
    );
}

#[test]
fn section_slab() {
    let f = fixture();
    let run = |octree: Arc<Octree>| {
        let o = octree.metadata().offset;
        // Around the dropped patch, in local metres.
        let slab = ClipFrame::new(
            std::array::from_fn(|a| EAST[a] - 3.0 - o[a]),
            std::array::from_fn(|a| EAST[a] + 3.0 - o[a]),
            0.0,
            [
                [1.0, 0.0, 0.0, 0.0],
                [0.0, 1.0, 0.0, 0.0],
                [0.0, 0.0, 1.0, 0.0],
            ],
            true,
        );
        let local_to_world = to_world(&octree);
        let cloud = SlabCloud {
            cloud: ExportCloud {
                octree,
                layers: Vec::new(),
                local_to_world,
                fields: Vec::new(),
            },
            visible: vec![0],
            clip: None,
            scene_clip: None,
            slab,
        };
        let to_uv = [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0]];
        extract_slab(&[cloud], to_uv, &token()).unwrap().len()
    };
    let dir = f._dirs[0].path().join("out.octree");
    assert!(run(Arc::new(Octree::open(&dir).unwrap())) > 0);
    assert_eq!(run(Arc::clone(&f.masked)), 0);
}

#[test]
fn snap_gather() {
    let f = fixture();
    let run = |octree: &Octree| gather(&cloud(octree), &names(octree), EAST, 0.5).unwrap();
    assert!(!run(&f.full).is_empty());
    assert!(run(&f.masked).is_empty());
}

#[test]
fn register_load() {
    let f = fixture();
    let run = |octree: &Octree| -> Result<Vec<Vec3>> {
        let input = CloudInput {
            octree,
            local_to_world: to_world(octree),
            eligible: &all,
        };
        let world = Aabb::new([-100.0; 3], [100.0; 3]);
        Ok(load(&input, &world, u64::MAX, &token(), &|_| {})?.points)
    };
    let offset = f.full.metadata().offset[0];
    let east = |p: &Vec3| p[0] + offset > SPLIT;
    assert!(run(&f.full).unwrap().iter().any(east));
    let points = run(&f.masked).unwrap();
    assert_eq!(points.len() as u64, kept(&f));
    assert!(!points.iter().any(east));
}

#[test]
fn lasso_selection() {
    let f = fixture();
    // Orthographic and wide enough that the polygon covers both patches.
    let spec = LayerSpec {
        scene_clip: None,
        id: 1,
        ops: vec![SelectOp::Add(LayerKind::Lasso(LassoGeometry {
            polygon: vec![[0.0, 0.0], [100.0, 0.0], [100.0, 100.0], [0.0, 100.0]],
            local_to_clip: [
                [0.001, 0.0, 0.0, 0.0],
                [0.0, 0.001, 0.0, 0.0],
                [0.0, 0.0, 0.001, 0.0],
                [0.0, 0.0, 0.0, 1.0],
            ],
            viewport: [100, 100],
        }))],
        target: 6,
        visible: vec![0],
        clip: None,
    };
    let run = |octree: &Octree| {
        select_layer(
            octree,
            &spec,
            &[],
            &|_, data| vec![0; data.len()],
            &|_| true,
            &token(),
            &|_, _| {},
            &|_, _, _| {},
        )
        .unwrap()
    };
    assert!(east_of(&f.full, &run(&f.full)) > 0);
    let members = run(&f.masked);
    assert_eq!(members.point_count(), kept(&f));
    assert_eq!(east_of(&f.masked, &members), 0);
}

#[test]
fn filter_run() {
    let f = fixture();
    // No point has 1000 neighbours this close, so every point read is a hit.
    let spec = FilterSpec::RadiusOutlier {
        radius: 0.05,
        min_neighbours: 1000,
    };
    let run =
        |octree: &Octree| run_filter(octree, &spec, &all, 1 << 20, &token(), &|_, _| {}).unwrap();
    assert!(east_of(&f.full, &run(&f.full)) > 0);
    let members = run(&f.masked);
    assert_eq!(members.point_count(), kept(&f));
    assert_eq!(east_of(&f.masked, &members), 0);
}
