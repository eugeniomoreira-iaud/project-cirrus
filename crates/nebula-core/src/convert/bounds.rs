//! Pass 1: bounding box, point total, and derived quantization constants.

#[cfg(test)]
use crate::convert::progress::Progress;
use crate::convert::progress::{check_cancel, CancelToken, Pass, ProgressFn, ProgressTracker};
use crate::format::node::Aabb;
use crate::source::PointSource;
use crate::{Error, Result};
use std::path::PathBuf;

/// Result of pass 1.
#[derive(Debug, Clone, Copy)]
pub struct Bounds {
    /// Cubic root bbox (global f64); becomes `metadata.boundingBox`.
    pub cube: Aabb,
    /// Union of header or scanned bounds; Task 7 derives position extrema.
    pub tight: Aabb,
    /// Estimated from source headers when available.
    pub total_points: u64,
}

/// Unions source bounding boxes, streaming sources without a usable bbox/count.
#[cfg(test)]
pub fn compute_bounds(
    sources: &mut [Box<dyn PointSource>],
    progress: ProgressFn,
    cancel: &CancelToken,
) -> Result<Bounds> {
    compute_bounds_with_batch_size(sources, 1_000_000, progress, cancel)
}

pub(crate) fn compute_bounds_with_batch_size(
    sources: &mut [Box<dyn PointSource>],
    batch_size: usize,
    progress: ProgressFn,
    cancel: &CancelToken,
) -> Result<Bounds> {
    if sources.is_empty() {
        return Err(Error::Source {
            file: PathBuf::new(),
            offset: 0,
            detail: "no input files given".to_string(),
        });
    }

    let tracker = ProgressTracker::new(Pass::Bounds, sources.len() as u64);
    let mut tight: Option<Aabb> = None;
    let mut total = 0u64;

    for source in sources.iter_mut() {
        check_cancel(cancel)?;
        let (num_points, bbox, path) = {
            let info = source.info();
            (info.num_points, info.bbox, info.path.clone())
        };

        match (num_points, bbox) {
            (Some(0), _) => {}
            (Some(n), Some(b)) => {
                total += n;
                tight = Some(match tight {
                    Some(acc) => acc.union(&b),
                    None => b,
                });
            }
            _ => {
                let mut scanned: Option<Aabb> = None;
                let mut count = 0u64;
                source.read_batches(batch_size, &mut |batch| {
                    check_cancel(cancel)?;
                    for point in &batch.xyz {
                        let point_box = Aabb::new(*point, *point);
                        scanned = Some(match scanned {
                            Some(acc) => acc.union(&point_box),
                            None => point_box,
                        });
                    }
                    count += batch.len() as u64;
                    Ok(())
                })?;
                log::debug!("scanned {} for bounds: {} points", path.display(), count);
                total += count;
                if let Some(bounds) = scanned {
                    tight = Some(match tight {
                        Some(acc) => acc.union(&bounds),
                        None => bounds,
                    });
                }
            }
        }
        tracker.add(1, progress);
    }

    let tight = match (tight, total) {
        (Some(bounds), count) if count > 0 => bounds,
        _ => {
            return Err(Error::Source {
                file: sources[0].info().path.clone(),
                offset: 0,
                detail: "inputs contain no points".to_string(),
            });
        }
    };

    Ok(Bounds {
        cube: tight.cubed(),
        tight,
        total_points: total,
    })
}

/// Quantization step: 0.1 mm below a 100 m cube edge, 1 mm otherwise.
pub fn choose_scale(edge: f64) -> [f64; 3] {
    let scale = if edge < 100.0 { 0.0001 } else { 0.001 };
    [scale; 3]
}

/// Root sample spacing: `edge / 128` unless the user passes `--spacing`.
pub fn choose_spacing(edge: f64, override_: Option<f64>) -> f64 {
    override_.unwrap_or(edge / 128.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::convert::test_support::{random_points, MemSource};
    use crate::source::{PointBatch, SourceInfo};
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::sync::Arc;

    fn noop(_p: Progress) {}

    struct EmptyHeaderSource {
        info: SourceInfo,
    }

    impl EmptyHeaderSource {
        fn new(path: &str, bbox: Aabb) -> Self {
            EmptyHeaderSource {
                info: SourceInfo {
                    path: PathBuf::from(path),
                    num_points: Some(0),
                    bbox: Some(bbox),
                    has_rgb: false,
                    has_intensity: false,
                    has_normals: false,
                    has_classification: false,
                    extras: Vec::new(),
                },
            }
        }
    }

    impl PointSource for EmptyHeaderSource {
        fn info(&self) -> &SourceInfo {
            &self.info
        }

        fn read_batches(
            &mut self,
            _batch_size: usize,
            _f: &mut dyn FnMut(PointBatch) -> crate::Result<()>,
        ) -> crate::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn unions_header_bbox_and_scans_headerless_source() {
        let a = random_points(1_000, 1, Aabb::new([0.0, 0.0, 0.0], [10.0, 10.0, 10.0]));
        let b = random_points(500, 2, Aabb::new([20.0, 0.0, 0.0], [30.0, 4.0, 2.0]));
        let mut sources: Vec<Box<dyn PointSource>> = vec![
            Box::new(MemSource::new("a.las", &a, 256, true)),
            Box::new(MemSource::new("b.ply", &b, 256, false)),
        ];
        let cancel: CancelToken = Arc::new(AtomicBool::new(false));
        let bounds = compute_bounds(&mut sources, &noop, &cancel).unwrap();

        assert_eq!(bounds.total_points, 1_500);
        for p in a.iter().chain(b.iter()) {
            assert!(
                bounds.tight.contains(p.xyz),
                "point {:?} outside tight bbox",
                p.xyz
            );
        }
        assert!(bounds.tight.min[0] < 1.0 && bounds.tight.max[0] > 29.0);
    }

    #[test]
    fn cube_is_cubic_and_centered_on_tight() {
        let p = random_points(200, 3, Aabb::new([0.0, 0.0, 0.0], [100.0, 10.0, 1.0]));
        let mut sources: Vec<Box<dyn PointSource>> =
            vec![Box::new(MemSource::new("a.las", &p, 64, true))];
        let cancel: CancelToken = Arc::new(AtomicBool::new(false));
        let b = compute_bounds(&mut sources, &noop, &cancel).unwrap();
        let s = b.cube.size();
        assert!(
            (s[0] - s[1]).abs() < 1e-9 && (s[1] - s[2]).abs() < 1e-9,
            "cube not cubic: {s:?}"
        );
        for axis in 0..3 {
            let tc = 0.5 * (b.tight.min[axis] + b.tight.max[axis]);
            let cc = 0.5 * (b.cube.min[axis] + b.cube.max[axis]);
            assert!((tc - cc).abs() < 1e-9, "axis {axis} not centered");
            assert!(b.cube.min[axis] <= b.tight.min[axis] + 1e-9);
            assert!(b.cube.max[axis] >= b.tight.max[axis] - 1e-9);
        }
    }

    #[test]
    fn zero_count_header_does_not_expand_bounds() {
        let points = random_points(100, 6, Aabb::new([0.0, 0.0, 0.0], [1.0, 1.0, 1.0]));
        let mut sources: Vec<Box<dyn PointSource>> = vec![
            Box::new(EmptyHeaderSource::new(
                "empty.las",
                Aabb::new([100.0, 100.0, 100.0], [110.0, 110.0, 110.0]),
            )),
            Box::new(MemSource::new("points.las", &points, 16, true)),
        ];
        let cancel: CancelToken = Arc::new(AtomicBool::new(false));
        let bounds = compute_bounds(&mut sources, &noop, &cancel).unwrap();

        assert_eq!(bounds.total_points, 100);
        assert!(bounds.tight.max[0] < 1.0);
        assert!(bounds.tight.max[1] < 1.0);
        assert!(bounds.tight.max[2] < 1.0);
    }

    #[test]
    fn scale_is_finer_below_100_m() {
        assert_eq!(choose_scale(50.0), [0.0001; 3]);
        assert_eq!(choose_scale(500.0), [0.001; 3]);
        assert_eq!(choose_scale(100.0), [0.001; 3]);
    }

    #[test]
    fn spacing_is_edge_over_128_unless_overridden() {
        assert!((choose_spacing(256.0, None) - 2.0).abs() < 1e-12);
        assert!((choose_spacing(256.0, Some(0.5)) - 0.5).abs() < 1e-12);
    }

    #[test]
    fn empty_input_set_is_an_error() {
        let mut sources: Vec<Box<dyn PointSource>> = Vec::new();
        let cancel: CancelToken = Arc::new(AtomicBool::new(false));
        assert!(matches!(
            compute_bounds(&mut sources, &noop, &cancel),
            Err(crate::Error::Source { .. })
        ));
    }

    #[test]
    fn zero_points_is_an_error() {
        let mut sources: Vec<Box<dyn PointSource>> =
            vec![Box::new(MemSource::new("empty.ply", &[], 64, false))];
        let cancel: CancelToken = Arc::new(AtomicBool::new(false));
        assert!(matches!(
            compute_bounds(&mut sources, &noop, &cancel),
            Err(crate::Error::Source { .. })
        ));
    }

    #[test]
    fn cancel_before_call_returns_cancelled() {
        let p = random_points(100, 4, Aabb::new([0.0, 0.0, 0.0], [1.0, 1.0, 1.0]));
        let mut sources: Vec<Box<dyn PointSource>> =
            vec![Box::new(MemSource::new("a.las", &p, 16, true))];
        let cancel: CancelToken = Arc::new(AtomicBool::new(true));
        assert!(matches!(
            compute_bounds(&mut sources, &noop, &cancel),
            Err(crate::Error::Cancelled)
        ));
    }

    #[test]
    fn progress_reports_once_per_source() {
        let p = random_points(100, 5, Aabb::new([0.0, 0.0, 0.0], [1.0, 1.0, 1.0]));
        let calls = AtomicUsize::new(0);
        let sink = |pr: Progress| {
            assert_eq!(pr.pass, Pass::Bounds);
            calls.fetch_add(1, Ordering::Relaxed);
        };
        let mut sources: Vec<Box<dyn PointSource>> = vec![
            Box::new(MemSource::new("a.las", &p, 16, true)),
            Box::new(MemSource::new("b.las", &p, 16, true)),
        ];
        let cancel: CancelToken = Arc::new(AtomicBool::new(false));
        compute_bounds(&mut sources, &sink, &cancel).unwrap();
        assert_eq!(calls.load(Ordering::Relaxed), 2);
    }
}
