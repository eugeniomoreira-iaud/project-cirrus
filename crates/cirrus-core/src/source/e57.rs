//! E57 input with scan poses applied to output coordinates and bounds.

use std::path::{Path, PathBuf};

use e57::{CartesianCoordinate, E57Reader, PointCloud, Quaternion, Transform};

use super::{PointBatch, PointSource, SourceInfo};
use crate::format::node::Aabb;
use crate::{Error, Result};

pub struct E57Source {
    info: SourceInfo,
}

impl E57Source {
    pub fn open(path: &Path) -> Result<E57Source> {
        let reader = E57Reader::from_file(path).map_err(|error| source_error(path, &error))?;
        let pointclouds = reader.pointclouds();
        if pointclouds.is_empty() {
            return Err(Error::Source {
                file: path.to_path_buf(),
                offset: 0,
                detail: "E57 file contains no point clouds".to_string(),
            });
        }
        let info = SourceInfo {
            path: path.to_path_buf(),
            num_points: Some(
                pointclouds
                    .iter()
                    .map(|pointcloud| pointcloud.records)
                    .sum(),
            ),
            bbox: posed_bounds(&pointclouds),
            has_rgb: pointclouds.iter().all(PointCloud::has_color),
            has_intensity: pointclouds.iter().all(PointCloud::has_intensity),
            has_normals: false,
            has_classification: false,
            extras: Vec::new(),
        };
        Ok(Self { info })
    }

    fn new_batch(&self, cap: usize) -> PointBatch {
        PointBatch {
            xyz: Vec::with_capacity(cap),
            rgb: self.info.has_rgb.then(|| Vec::with_capacity(cap)),
            intensity: self.info.has_intensity.then(|| Vec::with_capacity(cap)),
            normals: None,
            classification: None,
            extras: Vec::new(),
        }
    }
}

impl PointSource for E57Source {
    fn info(&self) -> &SourceInfo {
        &self.info
    }

    fn read_batches(
        &mut self,
        batch_size: usize,
        f: &mut dyn FnMut(PointBatch) -> Result<()>,
    ) -> Result<()> {
        let path = self.info.path.clone();
        let batch_size = batch_size.max(1);
        let mut reader =
            E57Reader::from_file(&path).map_err(|error| source_error(&path, &error))?;
        let pointclouds = reader.pointclouds();
        for (scan, pointcloud) in pointclouds.iter().enumerate() {
            let mut points = reader
                .pointcloud_simple(pointcloud)
                .map_err(|error| source_error(&path, &error))?;
            points.apply_pose(true);
            points.intensity_to_color(false);
            points.normalize_color(true);
            points.normalize_intensity(true);
            let mut batch = self.new_batch(batch_size);
            let mut skipped = 0;
            for (index, item) in points.enumerate() {
                let point = item.map_err(|error| Error::Source {
                    file: path.clone(),
                    offset: index as u64,
                    detail: error.to_string(),
                })?;
                let CartesianCoordinate::Valid { x, y, z } = point.cartesian else {
                    skipped += 1;
                    continue;
                };
                batch.xyz.push([x, y, z]);
                if let Some(rgb) = batch.rgb.as_mut() {
                    let color = point.color.as_ref().ok_or_else(|| Error::Source {
                        file: path.clone(),
                        offset: index as u64,
                        detail: "point has invalid colour despite scan colour channels".to_string(),
                    })?;
                    rgb.push([
                        unit_to_u16(color.red),
                        unit_to_u16(color.green),
                        unit_to_u16(color.blue),
                    ]);
                }
                if let Some(intensity) = batch.intensity.as_mut() {
                    let value = point.intensity.ok_or_else(|| Error::Source {
                        file: path.clone(),
                        offset: index as u64,
                        detail: "point has invalid intensity despite scan intensity channel"
                            .to_string(),
                    })?;
                    intensity.push(unit_to_u16(value));
                }
                if batch.len() >= batch_size {
                    batch = deliver_then_allocate(batch, f, || self.new_batch(batch_size))?;
                }
            }
            if !batch.is_empty() {
                f(batch)?;
            }
            if skipped > 0 {
                log::warn!(
                    "{}: scan {} dropped {} points with no valid cartesian coordinate",
                    path.display(),
                    scan,
                    skipped
                );
            }
        }
        Ok(())
    }
}

fn deliver_then_allocate(
    batch: PointBatch,
    f: &mut dyn FnMut(PointBatch) -> Result<()>,
    allocate: impl FnOnce() -> PointBatch,
) -> Result<PointBatch> {
    f(batch)?;
    Ok(allocate())
}

fn unit_to_u16(value: f32) -> u16 {
    (f64::from(value.clamp(0.0, 1.0)) * 65535.0).round() as u16
}

fn posed_bounds(pointclouds: &[PointCloud]) -> Option<Aabb> {
    let mut acc: Option<Aabb> = None;
    for pointcloud in pointclouds {
        let bounds = pointcloud.cartesian_bounds.as_ref()?;
        let (x0, x1) = (bounds.x_min?, bounds.x_max?);
        let (y0, y1) = (bounds.y_min?, bounds.y_max?);
        let (z0, z1) = (bounds.z_min?, bounds.z_max?);
        for corner in 0..8u8 {
            let local = [
                if corner & 4 != 0 { x1 } else { x0 },
                if corner & 2 != 0 { y1 } else { y0 },
                if corner & 1 != 0 { z1 } else { z0 },
            ];
            let point = apply_pose(pointcloud.transform.as_ref(), local);
            let point_box = Aabb::new(point, point);
            acc = Some(acc.map_or(point_box, |bounds| bounds.union(&point_box)));
        }
    }
    acc.map(|bounds| {
        let mut min = bounds.min;
        let mut max = bounds.max;
        for axis in 0..3 {
            let epsilon = f64::EPSILON * min[axis].abs().max(max[axis].abs()).max(1.0) * 4.0;
            min[axis] -= epsilon;
            max[axis] += epsilon;
        }
        Aabb::new(min, max)
    })
}

fn apply_pose(transform: Option<&Transform>, point: [f64; 3]) -> [f64; 3] {
    let Some(transform) = transform else {
        return point;
    };
    let rotated = rotate(&transform.rotation, point);
    [
        rotated[0] + transform.translation.x,
        rotated[1] + transform.translation.y,
        rotated[2] + transform.translation.z,
    ]
}

fn rotate(q: &Quaternion, v: [f64; 3]) -> [f64; 3] {
    let (w, x, y, z) = (q.w, q.x, q.y, q.z);
    let ux = 2.0 * (y * v[2] - z * v[1]);
    let uy = 2.0 * (z * v[0] - x * v[2]);
    let uz = 2.0 * (x * v[1] - y * v[0]);
    [
        v[0] + w * ux + (y * uz - z * uy),
        v[1] + w * uy + (z * ux - x * uz),
        v[2] + w * uz + (x * uy - y * ux),
    ]
}

fn source_error(path: &Path, error: &e57::Error) -> Error {
    Error::Source {
        file: PathBuf::from(path),
        offset: 0,
        detail: error.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn allocates_next_batch_after_callback_returns() {
        let events = std::cell::RefCell::new(Vec::new());
        let batch = PointBatch {
            xyz: Vec::with_capacity(4),
            rgb: None,
            intensity: None,
            normals: None,
            classification: None,
            extras: Vec::new(),
        };
        let mut callback = |_: PointBatch| {
            events.borrow_mut().push("callback");
            Ok(())
        };

        let _next = deliver_then_allocate(batch, &mut callback, || {
            events.borrow_mut().push("allocate");
            PointBatch {
                xyz: Vec::with_capacity(4),
                rgb: None,
                intensity: None,
                normals: None,
                classification: None,
                extras: Vec::new(),
            }
        })
        .unwrap();

        assert_eq!(*events.borrow(), ["callback", "allocate"]);
    }
}
