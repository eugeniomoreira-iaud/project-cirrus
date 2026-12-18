//! Slab extraction against a brute-force pass over every node.

mod common;

use std::collections::HashSet;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

use nebula_core::edits::{
    eligible, merge_classes, ClassIndex, ClipFrame, CloudClip, Layer, LayerSpec, Members,
};
use nebula_core::export::ExportCloud;
use nebula_core::section::{extract_slab, SlabCloud};
use nebula_core::{CancelToken, Descend, Error, Octree};

const HORIZONTAL: [[f64; 4]; 2] = [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0]];
const FAR: f64 = 1e6;

fn cancel() -> CancelToken {
    Arc::new(AtomicBool::new(false))
}

/// A 2 m cube of points at 0.05 m pitch.
fn grid() -> (tempfile::TempDir, Octree) {
    let mut points = Vec::new();
    for i in 0..=40 {
        for j in 0..=40 {
            for k in 0..=40 {
                points.push([
                    f64::from(i) * 0.05,
                    f64::from(j) * 0.05,
                    f64::from(k) * 0.05,
                ]);
            }
        }
    }
    common::synth::octree(&points, 0.2)
}

/// Column-major: turn `angle` about Z after adding `offset`, then move by `t`.
fn local_to_world(offset: [f64; 3], angle: f64, t: [f64; 3]) -> [[f64; 4]; 4] {
    let (sin, cos) = angle.sin_cos();
    let rotate = |p: [f64; 3]| [cos * p[0] - sin * p[1], sin * p[0] + cos * p[1], p[2]];
    let o = rotate(offset);
    [
        [cos, sin, 0.0, 0.0],
        [-sin, cos, 0.0, 0.0],
        [0.0, 0.0, 1.0, 0.0],
        [o[0] + t[0], o[1] + t[1], o[2] + t[2], 1.0],
    ]
}

/// The top three rows of column-major `m`.
fn rows(m: &[[f64; 4]; 4]) -> [[f64; 4]; 3] {
    std::array::from_fn(|r| std::array::from_fn(|c| m[c][r]))
}

/// A world-frame box `min`..`max` seen from the cloud's local frame.
fn world_box(m: &[[f64; 4]; 4], min: [f64; 3], max: [f64; 3]) -> ClipFrame {
    ClipFrame::new(min, max, 0.0, rows(m), true)
}

fn root_layer(id: u64, target: ClassIndex, octree: &Octree, range: std::ops::Range<u32>) -> Layer {
    let mut members = Members::default();
    members.insert("r", octree.node(octree.root()).num_points, range.collect());
    Layer {
        spec: LayerSpec {
            id,
            ops: Vec::new(),
            target,
            visible: Vec::new(),
            clip: None,
            scene_clip: None,
        },
        members,
        complete: true,
    }
}

/// Every node, every point, the same predicates; no pruning.
fn brute_force(cloud: &SlabCloud, to_uv: [[f64; 4]; 2]) -> Vec<[f64; 2]> {
    let octree = &cloud.cloud.octree;
    let mut ids = Vec::new();
    octree.traverse(|node| {
        ids.push(node.id);
        Descend::Yes
    });
    let layers: Vec<&Layer> = cloud.cloud.layers.iter().collect();
    let visible: HashSet<ClassIndex> = cloud.visible.iter().copied().collect();
    let clip = cloud.clip.map(|c| c.frame());
    let step = octree.metadata().scale;
    let m = cloud.cloud.local_to_world;
    let mut out = Vec::new();
    for id in ids {
        if octree.node(id).num_points == 0 {
            continue;
        }
        let positions = octree.read_positions(id).unwrap();
        let base = octree.read_node(id).unwrap().classification.unwrap();
        let classes = merge_classes(&base, &octree.node_name(id), &layers);
        for (q, class) in positions.iter().zip(classes) {
            let p: [f64; 3] = std::array::from_fn(|a| f64::from(q[a]) * step[a]);
            if class < 256
                && cloud.slab.keeps(p)
                && eligible(&visible, clip.as_ref(), cloud.scene_clip.as_ref(), p, class)
            {
                let w: [f64; 3] = std::array::from_fn(|r| {
                    m[0][r] * p[0] + m[1][r] * p[1] + m[2][r] * p[2] + m[3][r]
                });
                out.push(to_uv.map(|r| r[0] * w[0] + r[1] * w[1] + r[2] * w[2] + r[3]));
            }
        }
    }
    out
}

fn assert_same(mut got: Vec<[f64; 2]>, mut want: Vec<[f64; 2]>) {
    let order = |a: &[f64; 2], b: &[f64; 2]| a.partial_cmp(b).unwrap();
    got.sort_by(order);
    want.sort_by(order);
    assert_eq!(got.len(), want.len());
    for (g, w) in got.iter().zip(&want) {
        assert!(
            (g[0] - w[0]).abs() < 1e-9 && (g[1] - w[1]).abs() < 1e-9,
            "{g:?} != {w:?}"
        );
    }
}

#[test]
fn slab_keeps_exactly_the_points_inside() {
    let (_dir, octree) = grid();
    let offset = octree.metadata().offset;
    let m = local_to_world(offset, 30f64.to_radians(), [10.0, 5.0, 0.0]);
    let cloud = SlabCloud {
        cloud: ExportCloud {
            octree: Arc::new(octree),
            layers: Vec::new(),
            local_to_world: m,
            fields: Vec::new(),
        },
        visible: (0..256).collect(),
        clip: Some(CloudClip {
            min: [-FAR; 3],
            max: [FAR, 1.5 - offset[1], FAR],
            keep_inside: true,
            yaw: 0.0,
        }),
        scene_clip: Some(world_box(&m, [-FAR; 3], [10.8, FAR, FAR])),
        slab: world_box(&m, [-FAR, -FAR, 0.96], [FAR, FAR, 1.04]),
    };
    let want = brute_force(&cloud, HORIZONTAL);
    assert!(!want.is_empty());
    let got = extract_slab(std::slice::from_ref(&cloud), HORIZONTAL, &cancel()).unwrap();
    assert_same(got, want);
}

#[test]
fn slab_skips_deleted_and_hidden_classes() {
    let (_dir, octree) = grid();
    let total = octree.metadata().points as usize;
    let m = local_to_world(octree.metadata().offset, 0.0, [0.0; 3]);
    let layers = vec![
        root_layer(1, 256, &octree, 0..10),
        root_layer(2, 5, &octree, 10..20),
    ];
    let cloud = SlabCloud {
        cloud: ExportCloud {
            octree: Arc::new(octree),
            layers,
            local_to_world: m,
            fields: Vec::new(),
        },
        visible: (0..=4).collect(),
        clip: None,
        scene_clip: None,
        slab: world_box(&m, [-FAR; 3], [FAR; 3]),
    };
    let want = brute_force(&cloud, HORIZONTAL);
    assert_eq!(want.len(), total - 20);
    let got = extract_slab(&[cloud], HORIZONTAL, &cancel()).unwrap();
    assert_same(got, want);
}

#[test]
fn slab_extraction_cancels() {
    let (_dir, octree) = grid();
    let m = local_to_world(octree.metadata().offset, 0.0, [0.0; 3]);
    let cloud = SlabCloud {
        cloud: ExportCloud {
            octree: Arc::new(octree),
            layers: Vec::new(),
            local_to_world: m,
            fields: Vec::new(),
        },
        visible: (0..256).collect(),
        clip: None,
        scene_clip: None,
        slab: world_box(&m, [-FAR; 3], [FAR; 3]),
    };
    let cancel = cancel();
    cancel.store(true, std::sync::atomic::Ordering::Relaxed);
    assert!(matches!(
        extract_slab(&[cloud], HORIZONTAL, &cancel),
        Err(Error::Cancelled)
    ));
}
