mod common;

use std::collections::HashMap;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

use common::synth::{octree, offset_pair};
use nebula_core::c2c::{C2cCloud, C2cStats};
use nebula_core::edits::Members;
use nebula_core::m3c2::{core_level, m3c2, m3c2_loaded, Core, M3c2Params};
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
    p: &M3c2Params,
    tile_points: u64,
    keep: Option<&Members>,
    cancel: bool,
) -> Result<(Values, Vec<Core>, C2cStats)> {
    let mut values = Values::new();
    let mut write = |node: &str, start: u32, run: &[f32]| -> Result<()> {
        for (i, &v) in run.iter().enumerate() {
            let fresh = values.insert((node.to_string(), start + i as u32), v);
            assert!(fresh.is_none(), "{node} {} written twice", start + i as u32);
        }
        Ok(())
    };
    let mut cores = Vec::new();
    let mut take = |c: &[Core]| -> Result<()> {
        cores.extend_from_slice(c);
        Ok(())
    };
    let stats = m3c2(
        compared,
        reference,
        p,
        tile_points,
        3,
        keep,
        &token(cancel),
        &|_| {},
        &mut write,
        &mut take,
    )?;
    Ok((values, cores, stats))
}

fn rotate_z(p: Vec3, degrees: f64) -> Vec3 {
    let (s, c) = degrees.to_radians().sin_cos();
    [c * p[0] - s * p[1], s * p[0] + c * p[1], p[2]]
}

/// Every node name with its point count.
fn nodes(octree: &Octree) -> Vec<(String, u32)> {
    let mut out = Vec::new();
    let mut stack = vec![octree.root()];
    while let Some(id) = stack.pop() {
        out.push((octree.node_name(id), octree.node(id).num_points));
        stack.extend(octree.try_children(id).unwrap());
    }
    out
}

fn names(octree: &Octree) -> Vec<String> {
    nodes(octree).into_iter().map(|(n, _)| n).collect()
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
    let p = M3c2Params::default();
    let (tiled, _, stats) = collect(&compared, &reference, &p, 2_000, None, false).unwrap();
    let (whole, _, one) = collect(&compared, &reference, &p, u64::MAX, None, false).unwrap();
    assert!(stats.tiles > 1);
    assert_eq!(stats.cores, one.cores);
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
    let (low, high) = offset_pair(20_000, 2.0, 0.02, 3);
    let (_a, r) = octree(&low, 0.2);
    let (_b, c) = octree(&high, 0.2);
    let p = M3c2Params::default();
    let (values, cores, stats) = collect(&cloud(&c), &cloud(&r), &p, 2_000, None, false).unwrap();
    let mut finite: Vec<f32> = values.values().copied().filter(|v| v.is_finite()).collect();
    finite.sort_by(f32::total_cmp);
    let median = finite[finite.len() / 2];
    assert!((0.0195..=0.0205).contains(&median), "{median}");
    let level = core_level(&c, p.core_spacing).unwrap();
    let want: u64 = nodes(&c)
        .into_iter()
        .filter(|(n, _)| n.len() as u32 - 1 <= level)
        .map(|(_, k)| u64::from(k))
        .sum();
    assert_eq!(stats.cores, want);
    assert_eq!(cores.len() as u64, want);
    for v in finite {
        assert!(cores.iter().any(|c| c.d.to_bits() == v.to_bits()), "{v}");
    }
}

#[test]
fn fine_core_spacing_makes_every_point_a_core() {
    let (low, high) = offset_pair(20_000, 2.0, 0.02, 3);
    let (_a, r) = octree(&low, 0.2);
    let (_b, c) = octree(&high, 0.2);
    let p = M3c2Params {
        core_spacing: 1e-6,
        ..M3c2Params::default()
    };
    let deepest = nodes(&c)
        .iter()
        .map(|(n, _)| n.len() as u32 - 1)
        .max()
        .unwrap();
    assert_eq!(core_level(&c, p.core_spacing).unwrap(), deepest);
    let (values, cores, stats) = collect(&cloud(&c), &cloud(&r), &p, 2_000, None, false).unwrap();
    assert_eq!(stats.cores, c.metadata().points);
    let nan_values = values.values().filter(|v| v.is_nan()).count();
    let nan_cores = cores.iter().filter(|c| c.d.is_nan()).count();
    assert_eq!(nan_values, nan_cores);
}

#[test]
fn keep_and_cancel() {
    let (low, high) = offset_pair(20_000, 2.0, 0.02, 3);
    let (_a, r) = octree(&low, 0.2);
    let (_b, c) = octree(&high, 0.2);
    let p = M3c2Params::default();
    let n = c.node(c.root()).num_points;
    let mut keep = Members::default();
    keep.insert("r", n, (0..n).collect());
    let (values, _, _) = collect(&cloud(&c), &cloud(&r), &p, 2_000, Some(&keep), false).unwrap();
    let mut keys: Vec<_> = values.into_keys().collect();
    keys.sort();
    let want: Vec<_> = (0..n).map(|i| ("r".to_string(), i)).collect();
    assert_eq!(keys, want);

    let error = collect(&cloud(&c), &cloud(&r), &p, 2_000, None, true).unwrap_err();
    assert!(matches!(error, Error::Cancelled), "{error:?}");
}

#[test]
fn loaded_matches_tiles() {
    let (low, high) = offset_pair(20_000, 2.0, 0.02, 3);
    let (_a, r) = octree(&low, 0.2);
    let (_b, c) = octree(&high, 0.2);
    let p = M3c2Params::default();
    let (tiled, _, _) = collect(&cloud(&c), &cloud(&r), &p, 2_000, None, false).unwrap();
    let (loaded, _, stats) = m3c2_loaded(
        &cloud(&c),
        &cloud(&r),
        &p,
        &names(&c),
        &names(&r),
        &token(false),
    )
    .unwrap();
    assert_eq!(stats.compared, c.metadata().points);
    for (node, values) in &loaded {
        for (i, v) in values.iter().enumerate() {
            let t = tiled[&(node.clone(), i as u32)];
            assert_eq!(v.is_nan(), t.is_nan(), "{node} {i}");
            if v.is_finite() {
                assert!((v - t).abs() <= 1e-6, "{node} {i}: {v} vs {t}");
            }
        }
    }
}
