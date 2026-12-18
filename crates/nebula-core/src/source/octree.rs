//! An octree read as it is shown: transform, edit layers, mask and field files
//! applied, as a [`PointSource`] for the converter.

use std::path::PathBuf;

use super::{AttributeSet, PointBatch, PointSource, SourceInfo};
use crate::edits::merge_classes;
use crate::export::ExportCloud;
use crate::field::FieldFile;
use crate::Result;

/// One cloud to merge: what export reads, plus its current whole-cloud fields.
#[derive(Clone, Debug)]
pub struct MergeInput {
    pub name: String,
    pub cloud: ExportCloud,
    /// Field name and file, oldest first; the newest of a name wins.
    pub fields: Vec<(String, PathBuf)>,
}

/// Field names of `input` without repeats, in first-appearance order.
fn field_names(input: &MergeInput) -> Vec<&str> {
    let mut names: Vec<&str> = Vec::new();
    for (name, _) in &input.fields {
        if !names.contains(&name.as_str()) {
            names.push(name);
        }
    }
    names
}

pub fn octree_info(input: &MergeInput) -> SourceInfo {
    let octree = &input.cloud.octree;
    let layout = octree.layout();
    let mut extras: Vec<String> = layout.extras.iter().map(|(name, _)| name.clone()).collect();
    for name in field_names(input) {
        if !extras.iter().any(|e| e == name) {
            extras.push(name.to_owned());
        }
    }
    SourceInfo {
        path: octree.dir().to_path_buf(),
        num_points: Some(octree.metadata().points),
        bbox: None,
        has_rgb: layout.rgb.is_some(),
        has_intensity: layout.intensity.is_some(),
        has_normals: layout.normal.is_some(),
        // A layer can class a cloud that has no class column.
        has_classification: layout.classification.is_some() || !input.cloud.layers.is_empty(),
        extras,
    }
}

pub struct OctreeSource {
    input: MergeInput,
    info: SourceInfo,
    set: AttributeSet,
    source: Option<(String, f32)>,
    /// One per field name; the newest file of the name.
    fields: Vec<(String, FieldFile)>,
}

impl OctreeSource {
    /// `source` is the name of the **Source** extra of `set` and its value for
    /// every point of this input.
    pub fn new(
        input: MergeInput,
        set: &AttributeSet,
        source: Option<(String, f32)>,
    ) -> Result<OctreeSource> {
        let fields = field_names(&input)
            .into_iter()
            .map(|name| {
                let (_, path) = input.fields.iter().rfind(|(n, _)| n == name).unwrap();
                Ok((name.to_owned(), FieldFile::open(path)?))
            })
            .collect::<Result<_>>()?;
        Ok(OctreeSource {
            info: octree_info(&input),
            input,
            set: set.clone(),
            source,
            fields,
        })
    }

    fn empty_batch(&self) -> PointBatch {
        PointBatch {
            xyz: Vec::new(),
            rgb: self.set.rgb.then(Vec::new),
            intensity: self.set.intensity.then(Vec::new),
            normals: self.set.normals.then(Vec::new),
            classification: self.set.classification.then(Vec::new),
            extras: self
                .set
                .extras
                .iter()
                .map(|name| (name.clone(), Vec::new()))
                .collect(),
        }
    }
}

impl PointSource for OctreeSource {
    fn info(&self) -> &SourceInfo {
        &self.info
    }

    fn read_batches(
        &mut self,
        batch_size: usize,
        f: &mut dyn FnMut(PointBatch) -> Result<()>,
    ) -> Result<()> {
        let cloud = &self.input.cloud;
        let octree = &cloud.octree;
        let layers: Vec<_> = cloud.layers.iter().collect();
        let m = &cloud.local_to_world;
        let step = octree.metadata().scale;
        let mut batch = self.empty_batch();
        let mut stack = vec![octree.root()];
        while let Some(id) = stack.pop() {
            stack.extend(octree.try_children(id)?.into_iter().rev());
            if octree.node(id).num_points == 0 {
                continue;
            }
            let data = octree.read_node(id)?;
            let positions = octree.read_positions(id)?;
            let name = octree.node_name(id);
            let base = data
                .classification
                .clone()
                .unwrap_or_else(|| vec![0; positions.len()]);
            let classes = merge_classes(&base, &name, &layers);
            // None is a missing value: NaN. A field of a name wins over an octree extra.
            let columns: Vec<Option<Vec<f32>>> = self
                .set
                .extras
                .iter()
                .map(|extra| {
                    if let Some((source, value)) = &self.source {
                        if source == extra {
                            return Some(vec![*value; positions.len()]);
                        }
                    }
                    let field = self.fields.iter().find(|(n, _)| n == extra);
                    if let Some((_, file)) = field {
                        let read = octree.compact(&name, file.values(&name).ok()??);
                        return (read.len() == positions.len()).then_some(read);
                    }
                    data.extras
                        .iter()
                        .find(|(n, _)| n == extra)
                        .map(|(_, values)| values.clone())
                })
                .collect();
            for (i, q) in positions.iter().enumerate() {
                if classes[i] >= 256 {
                    continue;
                }
                let local = [
                    f64::from(q[0]) * step[0],
                    f64::from(q[1]) * step[1],
                    f64::from(q[2]) * step[2],
                ];
                let world = |row: usize| {
                    m[0][row] * local[0] + m[1][row] * local[1] + m[2][row] * local[2] + m[3][row]
                };
                batch.xyz.push([world(0), world(1), world(2)]);
                if let Some(rgb) = &mut batch.rgb {
                    rgb.push(data.rgb.as_ref().map_or([32768; 3], |v| v[i]));
                }
                if let Some(intensity) = &mut batch.intensity {
                    intensity.push(data.intensity.as_ref().map_or(0, |v| v[i]));
                }
                if let Some(normals) = &mut batch.normals {
                    normals.push(data.normals.as_ref().map_or([0.0; 3], |v| {
                        let n = v[i].map(f64::from);
                        let r = [0, 1, 2]
                            .map(|row| m[0][row] * n[0] + m[1][row] * n[1] + m[2][row] * n[2]);
                        let len = (r[0] * r[0] + r[1] * r[1] + r[2] * r[2]).sqrt();
                        if len > 0.0 {
                            r.map(|c| (c / len) as f32)
                        } else {
                            [0.0; 3]
                        }
                    }));
                }
                if let Some(classification) = &mut batch.classification {
                    classification.push(classes[i] as u8);
                }
                for ((_, out), column) in batch.extras.iter_mut().zip(&columns) {
                    out.push(column.as_ref().map_or(f32::NAN, |v| v[i]));
                }
                if batch.len() >= batch_size.max(1) {
                    f(std::mem::replace(&mut batch, self.empty_batch()))?;
                }
            }
        }
        if !batch.is_empty() {
            f(batch)?;
        }
        Ok(())
    }
}
