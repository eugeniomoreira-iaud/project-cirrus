//! Deinterleaved point attributes for one node.

use crate::format::layout::RecordLayout;
use crate::format::metadata::Quantizer;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct NodeData {
    /// Local coordinates: `q * scale`, relative to `Metadata::offset`.
    pub positions: Vec<[f32; 3]>,
    pub rgb: Option<Vec<[u16; 3]>>,
    pub intensity: Option<Vec<u16>>,
    pub normals: Option<Vec<[f32; 3]>>,
    pub classification: Option<Vec<u8>>,
    pub extras: Vec<(String, Vec<f32>)>,
    /// Class index per point after edit layers, set by the renderer's class
    /// overlay; `None` uses `classification`. Never decoded from disk.
    pub class_override: Option<Vec<u32>>,
    /// Display value per point from the renderer's scalar overlay, NaN where
    /// a point has none. Never read from or written to files.
    pub scalar: Option<Vec<f32>>,
}

impl NodeData {
    pub fn len(&self) -> usize {
        self.positions.len()
    }

    pub fn is_empty(&self) -> bool {
        self.positions.is_empty()
    }

    /// Splits `bytes` into records of `layout.record_size` and deinterleaves them.
    /// Trailing bytes that do not form a whole record are ignored; `Octree::read_node`
    /// rejects such a node before calling this.
    pub fn decode(bytes: &[u8], layout: &RecordLayout, quantizer: &Quantizer) -> NodeData {
        if layout.record_size == 0 {
            return NodeData::default();
        }
        let count = bytes.len() / layout.record_size;

        let mut positions = Vec::with_capacity(count);
        let mut rgb = layout.rgb.map(|_| Vec::with_capacity(count));
        let mut intensity = layout.intensity.map(|_| Vec::with_capacity(count));
        let mut normals = layout.normal.map(|_| Vec::with_capacity(count));
        let mut classification = layout.classification.map(|_| Vec::with_capacity(count));
        let mut extras: Vec<(String, Vec<f32>)> = layout
            .extras
            .iter()
            .map(|(name, _)| (name.clone(), Vec::with_capacity(count)))
            .collect();

        for record in bytes.chunks_exact(layout.record_size) {
            positions.push(quantizer.dequantize_local(layout.position_of(record)));

            if let (Some(o), Some(out)) = (layout.rgb, rgb.as_mut()) {
                out.push([
                    u16::from_le_bytes(record[o..o + 2].try_into().unwrap()),
                    u16::from_le_bytes(record[o + 2..o + 4].try_into().unwrap()),
                    u16::from_le_bytes(record[o + 4..o + 6].try_into().unwrap()),
                ]);
            }
            if let (Some(o), Some(out)) = (layout.intensity, intensity.as_mut()) {
                out.push(u16::from_le_bytes(record[o..o + 2].try_into().unwrap()));
            }
            if let (Some(o), Some(out)) = (layout.normal, normals.as_mut()) {
                out.push([
                    f32::from_le_bytes(record[o..o + 4].try_into().unwrap()),
                    f32::from_le_bytes(record[o + 4..o + 8].try_into().unwrap()),
                    f32::from_le_bytes(record[o + 8..o + 12].try_into().unwrap()),
                ]);
            }
            if let (Some(o), Some(out)) = (layout.classification, classification.as_mut()) {
                out.push(record[o]);
            }
            for ((_, o), (_, out)) in layout.extras.iter().zip(extras.iter_mut()) {
                out.push(f32::from_le_bytes(record[*o..*o + 4].try_into().unwrap()));
            }
        }

        NodeData {
            positions,
            rgb,
            intensity,
            normals,
            classification,
            extras,
            class_override: None,
            scalar: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::format::layout::RecordLayout;
    use crate::format::metadata::Quantizer;

    fn quantizer() -> Quantizer {
        Quantizer {
            offset: [500000.0, 4000000.0, 100.0],
            scale: [0.001, 0.001, 0.001],
        }
    }

    #[test]
    fn decode_deinterleaves_every_attribute() {
        let attrs =
            RecordLayout::standard_attributes(true, true, false, &["curvature".to_string()]);
        let layout = RecordLayout::from_attributes(&attrs).unwrap();
        let q = quantizer();

        let points: [([f64; 3], [u16; 3], u16, f32); 3] = [
            ([500000.0, 4000000.0, 100.0], [10, 20, 30], 40, 0.5),
            ([500001.5, 4000002.25, 103.125], [11, 21, 31], 41, -1.25),
            ([500123.456, 4000987.654, 187.5], [12, 22, 32], 42, 2.0),
        ];

        let mut bytes = Vec::new();
        for (xyz, rgb, intensity, curvature) in points {
            layout.write_record(
                &mut bytes,
                q.quantize(xyz),
                Some(rgb),
                Some(intensity),
                None,
                &[curvature],
            );
        }
        assert_eq!(bytes.len(), 3 * layout.record_size);

        let data = NodeData::decode(&bytes, &layout, &q);
        assert_eq!(data.len(), 3);
        assert!(!data.is_empty());
        assert!(data.normals.is_none(), "normal is not in the schema");
        assert_eq!(data.extras.len(), 1);
        assert_eq!(data.extras[0].0, "curvature");

        for (i, (xyz, rgb, intensity, curvature)) in points.iter().enumerate() {
            assert_eq!(data.positions[i], q.dequantize_local(q.quantize(*xyz)));
            for (a, ((&pos, &offset), &axis)) in data.positions[i]
                .iter()
                .zip(q.offset.iter())
                .zip(xyz.iter())
                .enumerate()
            {
                let global = pos as f64 + offset;
                assert!(
                    (global - axis).abs() <= 0.01,
                    "point {i} axis {a}: {global} vs {axis}"
                );
            }
            assert_eq!(data.rgb.as_ref().unwrap()[i], *rgb);
            assert_eq!(data.intensity.as_ref().unwrap()[i], *intensity);
            assert_eq!(data.extras[0].1[i], *curvature);
        }
    }

    #[test]
    fn decode_keeps_normals_when_the_schema_has_them() {
        let attrs = RecordLayout::standard_attributes(false, false, true, &[]);
        let layout = RecordLayout::from_attributes(&attrs).unwrap();
        let q = quantizer();
        let mut bytes = Vec::new();
        layout.write_record(
            &mut bytes,
            [1, 2, 3],
            None,
            None,
            Some([0.0, 1.0, -1.0]),
            &[],
        );

        let data = NodeData::decode(&bytes, &layout, &q);
        assert_eq!(data.len(), 1);
        assert!(data.rgb.is_none());
        assert!(data.intensity.is_none());
        assert_eq!(data.normals.unwrap()[0], [0.0, 1.0, -1.0]);
    }

    #[test]
    fn decode_of_an_empty_slice_yields_no_points() {
        let attrs = RecordLayout::standard_attributes(true, true, false, &[]);
        let layout = RecordLayout::from_attributes(&attrs).unwrap();
        let data = NodeData::decode(&[], &layout, &quantizer());
        assert_eq!(data.len(), 0);
        assert!(data.is_empty());
        assert_eq!(data.rgb, Some(Vec::new()));
    }

    #[test]
    fn decode_reads_classification() {
        let mut attrs = RecordLayout::standard_attributes(false, true, false, &[]);
        attrs.push(crate::format::metadata::Attribute::new(
            "classification",
            crate::format::metadata::AttributeType::Uint8,
            1,
        ));
        let layout = RecordLayout::from_attributes(&attrs).unwrap();
        let mut bytes = Vec::new();
        for code in [2u8, 6, 18] {
            let start = bytes.len();
            layout.write_record(&mut bytes, [1, 2, 3], None, Some(9), None, &[]);
            layout.set_classification(&mut bytes[start..], code);
        }
        let data = NodeData::decode(&bytes, &layout, &quantizer());
        assert_eq!(data.classification, Some(vec![2, 6, 18]));
        assert_eq!(data.intensity, Some(vec![9, 9, 9]));

        let plain = RecordLayout::from_attributes(&RecordLayout::standard_attributes(
            false,
            true,
            false,
            &[],
        ))
        .unwrap();
        let mut bytes = Vec::new();
        plain.write_record(&mut bytes, [1, 2, 3], None, Some(9), None, &[]);
        assert_eq!(
            NodeData::decode(&bytes, &plain, &quantizer()).classification,
            None
        );
    }
}
