mod common;

use std::collections::HashMap;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

use common::synth::{octree, octree_normals, offset_pair, wall};
use nebula_core::c2c::{c2c, c2c_loaded, C2cCloud, C2cStats};
use nebula_core::edits::Members;
use nebula_core::register::Vec3;
use nebula_core::{Error, Octree, Result};

type Values = HashMap<(String, u32), f32>;

fn translation(t: Vec3) -> [[f64; 4]; 4] {
    [
        [1.0, 0.0, 0.0, 0.0],
        [0.0, 1.0, 0.0, 0.0],
        [0.0, 0.0, 1.0, 0.0],
        [t[0], t[1], t[2], 1.0],
    ]
}

fn cloud(octree: &Octree) -> C2cCloud<'_> {
    C2cCloud {
        octree,
        local_to_world: translation(octree.metadata().offset),
    }
}

fn token(set: bool) -> Arc<AtomicBool> {
    Arc::new(AtomicBool::new(set))
}

fn collect(
    compared: &C2cCloud,
    reference: &C2cCloud,
    cutoff: f64,
    tile_points: u64,
    keep: Option<&Members>,
    cancel: bool,
) -> Result<(Values, C2cStats)> {
    let mut values = Values::new();
    let mut write = |node: &str, start: u32, run: &[f32]| -> Result<()> {
        for (i, &v) in run.iter().enumerate() {
            let fresh = values.insert((node.to_string(), start + i as u32), v);
            assert!(fresh.is_none(), "{node} {} written twice", start + i as u32);
        }
        Ok(())
    };
    let stats = c2c(
        compared,
        reference,
        cutoff,
        tile_points,
        3,
        keep,
        &token(cancel),
        &|_| {},
        &mut write,
    )?;
    Ok((values, stats))
}

fn median(values: &Values) -> f64 {
    let mut finite: Vec<f32> = values.values().copied().filter(|v| v.is_finite()).collect();
    finite.sort_by(f32::total_cmp);
    f64::from(finite[finite.len() / 2])
}

fn rotate_z(p: Vec3, degrees: f64) -> Vec3 {
    let (s, c) = degrees.to_radians().sin_cos();
    [c * p[0] - s * p[1], s * p[0] + c * p[1], p[2]]
}

fn names(octree: &Octree) -> Vec<String> {
    let mut out = Vec::new();
    let mut stack = vec![octree.root()];
    while let Some(id) = stack.pop() {
        out.push(octree.node_name(id));
        stack.extend(octree.try_children(id).unwrap());
    }
    out
}

#[test]
fn tiles_match_one_pass() {
    let (reference, compared) = offset_pair(30_000, 3.0, 0.02, 7);
    let rotated: Vec<Vec3> = reference.iter().map(|&p| rotate_z(p, -10.0)).collect();
    let (_a, r) = octree(&rotated, 0.2);
    let (_b, c) = octree(&compared, 0.2);
    // World = R(+10°)·(local + offset): rotation columns, then R·offset.
    let offset = rotate_z(r.metadata().offset, 10.0);
    let mut m = translation(offset);
    for (k, column) in m.iter_mut().take(3).enumerate() {
        let axis = rotate_z(std::array::from_fn(|i| f64::from(u8::from(i == k))), 10.0);
        column[..3].copy_from_slice(&axis);
    }
    let reference = C2cCloud {
        octree: &r,
        local_to_world: m,
    };
    let compared = cloud(&c);
    let (tiled, stats) = collect(&compared, &reference, 0.1, 2_000, None, false).unwrap();
    let (whole, _) = collect(&compared, &reference, 0.1, u64::MAX, None, false).unwrap();
    assert!(stats.tiles > 1);
    assert_eq!(tiled.len() as u64, c.metadata().points);
    assert_eq!(whole.len(), tiled.len());
    for (key, t) in &tiled {
        let w = whole[key];
        assert_eq!(t.is_nan(), w.is_nan(), "{key:?}");
        if t.is_finite() {
            assert!((t - w).abs() <= 1e-6, "{key:?}: {t} vs {w}");
        }
    }
}

#[test]
fn offset_pair_reads_its_offset() {
    let (low, high) = offset_pair(20_000, 2.0, 0.05, 3);
    let (_a, r) = octree(&low, 0.2);
    let (_b, c) = octree(&high, 0.2);
    let (values, stats) = collect(&cloud(&c), &cloud(&r), 0.1, 2_000, None, false).unwrap();
    assert!(!stats.signed);
    assert!(values.values().all(|v| v.is_nan() || *v >= 0.0));
    let m = median(&values);
    assert!((0.050..=0.052).contains(&m), "{m}");

    let (_d, rn) = octree_normals(&low, 0.2);
    let (values, stats) = collect(&cloud(&c), &cloud(&rn), 0.1, 2_000, None, false).unwrap();
    assert!(stats.signed);
    let m = median(&values);
    assert!((0.050..=0.052).contains(&m), "{m}");

    let (_e, hn) = octree_normals(&high, 0.2);
    let (values, stats) = collect(&cloud(&r), &cloud(&hn), 0.1, 2_000, None, false).unwrap();
    assert!(stats.signed);
    let m = median(&values);
    assert!((-0.052..=-0.050).contains(&m), "{m}");
}

#[test]
fn walls_read_outward_positive() {
    let y = [0.0, 1.0, 0.0];
    let walls = |x0: f64, x1: f64| {
        let mut points = wall([x0, 0.0, 0.0], y, 3.0, 2.0, 0.01, 0.0, 1);
        points.extend(wall([x1, 0.0, 0.0], y, 3.0, 2.0, 0.01, 0.0, 2));
        points
    };
    let (_a, r) = octree_normals(&walls(0.0, 4.0), 0.2);
    let (_b, c) = octree(&walls(-0.03, 4.03), 0.2);
    let (values, stats) = collect(&cloud(&c), &cloud(&r), 0.1, 20_000, None, false).unwrap();
    assert!(stats.signed && stats.with_value > 0);
    for (key, v) in &values {
        assert!(v.is_nan() || (v - 0.03).abs() <= 1e-3, "{key:?}: {v}");
    }
}

#[test]
fn keep_and_cancel() {
    let (low, high) = offset_pair(20_000, 2.0, 0.05, 3);
    let (_a, r) = octree(&low, 0.2);
    let (_b, c) = octree(&high, 0.2);
    let n = c.node(c.root()).num_points;
    let mut keep = Members::default();
    keep.insert("r", n, (0..n).collect());
    let (values, stats) = collect(&cloud(&c), &cloud(&r), 0.1, 2_000, Some(&keep), false).unwrap();
    assert_eq!(stats.compared, u64::from(n));
    let mut keys: Vec<_> = values.into_keys().collect();
    keys.sort();
    let want: Vec<_> = (0..n).map(|i| ("r".to_string(), i)).collect();
    assert_eq!(keys, want);

    let error = collect(&cloud(&c), &cloud(&r), 0.1, 2_000, None, true).unwrap_err();
    assert!(matches!(error, Error::Cancelled), "{error:?}");
}

#[test]
fn loaded_matches_tiles() {
    let (low, high) = offset_pair(20_000, 2.0, 0.05, 3);
    let (_a, r) = octree_normals(&low, 0.2);
    let (_b, c) = octree(&high, 0.2);
    let (tiled, _) = collect(&cloud(&c), &cloud(&r), 0.1, 2_000, None, false).unwrap();
    let (loaded, stats) = c2c_loaded(
        &cloud(&c),
        &cloud(&r),
        0.1,
        &["r".to_string()],
        &names(&r),
        &token(false),
    )
    .unwrap();
    assert_eq!(loaded.len(), 1);
    let (node, values) = &loaded[0];
    assert_eq!(node, "r");
    assert_eq!(values.len() as u64, stats.compared);
    for (i, v) in values.iter().enumerate() {
        let t = tiled[&("r".to_string(), i as u32)];
        assert_eq!(v.is_nan(), t.is_nan(), "{i}");
        if v.is_finite() {
            assert!((v - t).abs() <= 1e-6, "{i}: {v} vs {t}");
        }
    }
}
