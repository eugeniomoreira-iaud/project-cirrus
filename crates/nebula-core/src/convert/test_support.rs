//! Test-only helpers shared by the `convert` unit tests.

use crate::format::node::Aabb;
use crate::source::{PointBatch, PointSource, SourceInfo};
use std::path::PathBuf;

/// One synthetic point.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TestPt {
    pub xyz: [f64; 3],
    pub rgb: [u16; 3],
    pub intensity: u16,
}

/// Deterministic points inside `bbox` from a 64-bit LCG (no rand dependency).
pub fn random_points(n: usize, seed: u64, bbox: Aabb) -> Vec<TestPt> {
    let mut state = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
    let mut next = || {
        state = state
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        ((state >> 11) as f64) / ((1u64 << 53) as f64)
    };
    let size = bbox.size();
    (0..n)
        .map(|_| {
            let x = bbox.min[0] + next() * size[0];
            let y = bbox.min[1] + next() * size[1];
            let z = bbox.min[2] + next() * size[2];
            let r = (next() * 65535.0) as u16;
            let g = (next() * 65535.0) as u16;
            let b = (next() * 65535.0) as u16;
            let i = (next() * 65535.0) as u16;
            TestPt {
                xyz: [x, y, z],
                rgb: [r, g, b],
                intensity: i,
            }
        })
        .collect()
}

/// A `PointSource` backed by pre-built batches in memory.
pub struct MemSource {
    info: SourceInfo,
    batches: Vec<PointBatch>,
}

impl MemSource {
    /// Builds a source from `pts`, split into batches of `batch_size`.
    /// When `with_bbox` is false the source reports `num_points: None` and
    /// `bbox: None`, forcing pass 1 to stream it (the PLY case).
    pub fn new(path: &str, pts: &[TestPt], batch_size: usize, with_bbox: bool) -> Self {
        let mut bbox: Option<Aabb> = None;
        for p in pts {
            let b = Aabb::new(p.xyz, p.xyz);
            bbox = Some(match bbox {
                Some(acc) => acc.union(&b),
                None => b,
            });
        }
        let batches = pts
            .chunks(batch_size.max(1))
            .map(|chunk| PointBatch {
                xyz: chunk.iter().map(|p| p.xyz).collect(),
                rgb: Some(chunk.iter().map(|p| p.rgb).collect()),
                intensity: Some(chunk.iter().map(|p| p.intensity).collect()),
                normals: None,
                classification: None,
                extras: Vec::new(),
            })
            .collect();
        let info = SourceInfo {
            path: PathBuf::from(path),
            num_points: if with_bbox {
                Some(pts.len() as u64)
            } else {
                None
            },
            bbox: if with_bbox { bbox } else { None },
            has_rgb: true,
            has_intensity: true,
            has_normals: false,
            has_classification: false,
            extras: Vec::new(),
        };
        MemSource { info, batches }
    }
}

impl PointSource for MemSource {
    fn info(&self) -> &SourceInfo {
        &self.info
    }

    fn read_batches(
        &mut self,
        _batch_size: usize,
        f: &mut dyn FnMut(PointBatch) -> crate::Result<()>,
    ) -> crate::Result<()> {
        for b in &self.batches {
            f(b.clone())?;
        }
        Ok(())
    }
}
