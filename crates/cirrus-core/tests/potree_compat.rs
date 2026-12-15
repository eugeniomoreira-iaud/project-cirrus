//! Reads a real PotreeConverter 2.1.x octree.
//!
//! Ignored by default: run `scripts/fetch-potree-fixture.ps1` (Windows) or
//! `scripts/fetch-potree-fixture.sh` (Linux) first, then
//! `cargo test -p cirrus-core --test potree_compat -- --ignored`.

use std::path::{Path, PathBuf};

use cirrus_core::{Descend, Octree};

fn decoded_positions(octree: &Octree) -> Vec<[f64; 3]> {
    let offset = octree.metadata().offset;
    let mut positions = Vec::with_capacity(octree.metadata().points as usize);
    octree.traverse(|node| {
        let data = octree.read_node(node.id).expect("read compatible node");
        positions.extend(data.positions.into_iter().map(|position| {
            [
                f64::from(position[0]) + offset[0],
                f64::from(position[1]) + offset[1],
                f64::from(position[2]) + offset[2],
            ]
        }));
        Descend::Yes
    });
    positions
}

fn assert_cubic_bounds(octree: &Octree) {
    let bounds = &octree.metadata().bounding_box;
    let size = [
        bounds.max[0] - bounds.min[0],
        bounds.max[1] - bounds.min[1],
        bounds.max[2] - bounds.min[2],
    ];
    let tolerance = f64::EPSILON * size.iter().copied().fold(1.0, f64::max) * 8.0;
    assert!(
        (size[0] - size[1]).abs() <= tolerance,
        "root is not cubic: {size:?}"
    );
    assert!(
        (size[0] - size[2]).abs() <= tolerance,
        "root is not cubic: {size:?}"
    );
}

type PositionCell = (i64, i64, i64);

fn position_cell(point: &[f64; 3], cell_size: f64) -> PositionCell {
    (
        (point[0] / cell_size).floor() as i64,
        (point[1] / cell_size).floor() as i64,
        (point[2] / cell_size).floor() as i64,
    )
}

struct PositionMatcher<'a> {
    ours: &'a [[f64; 3]],
    theirs: &'a [[f64; 3]],
    tolerance: f64,
    grid: std::collections::HashMap<PositionCell, Vec<usize>>,
    seen: Vec<u32>,
    matched: Vec<Option<usize>>,
}

impl PositionMatcher<'_> {
    fn match_position(&mut self, index: usize, generation: u32) -> bool {
        let point = self.ours[index];
        let (x, y, z) = position_cell(&point, self.tolerance * 2.0);
        for dx in -1..=1 {
            for dy in -1..=1 {
                for dz in -1..=1 {
                    let candidates = self
                        .grid
                        .get(&(x + dx, y + dy, z + dz))
                        .cloned()
                        .unwrap_or_default();
                    for candidate in candidates {
                        if self.seen[candidate] == generation
                            || !(0..3).all(|axis| {
                                (point[axis] - self.theirs[candidate][axis]).abs() <= self.tolerance
                            })
                        {
                            continue;
                        }
                        self.seen[candidate] = generation;
                        let previous = self.matched[candidate];
                        if previous.is_none_or(|previous| self.match_position(previous, generation))
                        {
                            self.matched[candidate] = Some(index);
                            return true;
                        }
                    }
                }
            }
        }
        false
    }
}

fn assert_same_positions(ours: &[[f64; 3]], theirs: &[[f64; 3]], tolerance: f64) {
    use std::collections::HashMap;

    assert_eq!(ours.len(), theirs.len(), "point counts differ");
    let mut grid: HashMap<PositionCell, Vec<usize>> = HashMap::new();
    for (index, point) in theirs.iter().enumerate() {
        grid.entry(position_cell(point, tolerance * 2.0))
            .or_default()
            .push(index);
    }
    let mut matcher = PositionMatcher {
        ours,
        theirs,
        tolerance,
        grid,
        seen: vec![0; theirs.len()],
        matched: vec![None; theirs.len()],
    };
    for (index, point) in ours.iter().enumerate() {
        let generation = u32::try_from(index + 1).unwrap();
        assert!(
            matcher.match_position(index, generation),
            "no complete point-multiset match at index {index}: {:?}",
            point
        );
    }
}

fn fixture_dir() -> PathBuf {
    // crates/cirrus-core -> repo root -> tests/fixtures/external
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/external/lion.octree")
}

#[test]
#[ignore = "needs the PotreeConverter fixture; see scripts/fetch-potree-fixture.*"]
fn reads_a_potree_converter_octree() {
    let dir = fixture_dir();
    if !dir.join("metadata.json").exists() {
        panic!(
            "fixture missing at {}: run scripts/fetch-potree-fixture.ps1 (Windows) or \
             scripts/fetch-potree-fixture.sh (Linux) first",
            dir.display()
        );
    }

    let octree = Octree::open(&dir).expect("open the PotreeConverter fixture");
    let metadata = octree.metadata().clone();
    assert_eq!(metadata.version, "2.0");
    assert!(metadata.points > 0);

    // PotreeConverter emits attributes we do not model (returnNumber,
    // classification, gps-time, ...). They must be skipped without breaking
    // the stride, and rgb must still be found.
    let layout = octree.layout().clone();
    assert!(layout.rgb.is_some(), "fixture is expected to carry rgb");
    assert_eq!(layout.position, 0);
    assert!(
        layout.record_size > 12 + 6,
        "record size {} suggests attributes were dropped from the stride",
        layout.record_size
    );

    let mut ids = Vec::new();
    octree.traverse(|node| {
        ids.push(node.id);
        Descend::Yes
    });
    assert!(ids.len() > 1, "fixture should have more than one node");

    let scale = metadata.scale;
    let offset = metadata.offset;
    let mut total = 0u64;
    for id in ids {
        let node = octree.node(id);
        total += u64::from(node.num_points);

        let data = octree.read_node(id).expect("read node");
        assert_eq!(
            data.len(),
            node.num_points as usize,
            "node {} point count",
            octree.node_name(id)
        );
        assert!(
            data.rgb.as_ref().is_some_and(|c| c.len() == data.len()),
            "node {} is missing rgb",
            octree.node_name(id)
        );

        for p in &data.positions {
            let global = [
                f64::from(p[0]) + offset[0],
                f64::from(p[1]) + offset[1],
                f64::from(p[2]) + offset[2],
            ];
            for a in 0..3 {
                assert!(
                    global[a] >= node.bbox.min[a] - scale[a]
                        && global[a] <= node.bbox.max[a] + scale[a],
                    "node {} point {global:?} outside {:?} on axis {a}",
                    octree.node_name(id),
                    node.bbox
                );
            }
        }
    }

    assert_eq!(
        total, metadata.points,
        "sum of node point counts must equal metadata.points"
    );
}

/// Converts the input used by PotreeConverter and compares decoded contents.
#[test]
#[ignore = "needs the PotreeConverter fixture; see scripts/fetch-potree-fixture.*"]
fn our_converter_matches_potreeconverter() {
    use std::sync::atomic::AtomicBool;
    use std::sync::Arc;

    use cirrus_core::convert::{convert, CancelToken, ConvertOptions, Progress};

    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/external");
    let input = fixtures.join("lion_takanawa.copc.laz");
    let reference = fixtures.join("lion.octree");
    assert!(
        input.is_file() && reference.is_dir(),
        "run scripts/fetch-potree-fixture first"
    );

    let dir = tempfile::tempdir().unwrap();
    let output = dir.path().join("lion_ours.octree");
    let opts = ConvertOptions {
        inputs: vec![input],
        output: output.clone(),
        spacing: None,
        memory_budget: None,
        threads: None,
        force: true,
        normals: Default::default(),
    };
    let cancel: CancelToken = Arc::new(AtomicBool::new(false));
    convert(&opts, &(|_progress: Progress| {}), &cancel).unwrap();

    let ours = Octree::open(&output).unwrap();
    let theirs = Octree::open(&reference).unwrap();
    assert_eq!(ours.metadata().points, theirs.metadata().points);
    assert_cubic_bounds(&ours);
    assert_cubic_bounds(&theirs);

    let tolerance = (0..3)
        .map(|axis| ours.metadata().scale[axis] + theirs.metadata().scale[axis])
        .fold(0.0, f64::max);
    assert_same_positions(
        &decoded_positions(&ours),
        &decoded_positions(&theirs),
        tolerance,
    );
}
