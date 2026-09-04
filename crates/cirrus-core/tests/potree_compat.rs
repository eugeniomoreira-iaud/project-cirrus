//! Reads a real PotreeConverter 2.1.x octree.
//!
//! Ignored by default: run `scripts/fetch-potree-fixture.ps1` (Windows) or
//! `scripts/fetch-potree-fixture.sh` (Linux) first, then
//! `cargo test -p cirrus-core --test potree_compat -- --ignored`.

use std::path::{Path, PathBuf};

use cirrus_core::{Descend, Octree};

fn fixture_dir() -> PathBuf {
    // crates/cirrus-core -> repo root -> tests/fixtures/external
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/external/lion.octree")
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
