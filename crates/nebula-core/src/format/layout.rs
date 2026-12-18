//! Byte layout of one interleaved point record, derived from the attribute schema.

use crate::format::metadata::{Attribute, AttributeType};

#[derive(Debug, Clone, PartialEq)]
pub struct RecordLayout {
    pub record_size: usize,
    /// Byte offset of the int32x3 position (the required attribute "position").
    pub position: usize,
    /// "rgb", uint16x3.
    pub rgb: Option<usize>,
    /// "intensity", uint16.
    pub intensity: Option<usize>,
    /// "normal", floatx3.
    pub normal: Option<usize>,
    /// "classification", uint8.
    pub classification: Option<usize>,
    /// Any other attribute of type float with numElements 1.
    pub extras: Vec<(String, usize)>,
}

impl RecordLayout {
    /// `Error::Attr` if "position" is missing or is not int32x3. Attributes we do
    /// not understand are skipped; their declared `size` still advances the stride.
    pub fn from_attributes(attrs: &[Attribute]) -> crate::Result<Self> {
        let mut offset = 0usize;
        let mut position = None;
        let mut rgb = None;
        let mut intensity = None;
        let mut normal = None;
        let mut classification = None;
        let mut extras = Vec::new();

        for a in attrs {
            let element_size = a.attr_type.element_size();
            let expected_size =
                a.num_elements
                    .checked_mul(element_size)
                    .ok_or_else(|| crate::Error::Attr {
                        name: a.name.clone(),
                        detail: "attribute size overflows".to_string(),
                    })?;
            if a.element_size != element_size || a.size != expected_size {
                return Err(crate::Error::Attr {
                    name: a.name.clone(),
                    detail: format!(
                        "declared size {} and element size {} do not match {:?} x {}",
                        a.size, a.element_size, a.attr_type, a.num_elements
                    ),
                });
            }
            match a.name.as_str() {
                "position" => {
                    if a.attr_type != AttributeType::Int32 || a.num_elements != 3 {
                        return Err(crate::Error::Attr {
                            name: "position".to_string(),
                            detail: format!(
                                "expected int32 x 3, found {:?} x {}",
                                a.attr_type, a.num_elements
                            ),
                        });
                    }
                    position = Some(offset);
                }
                "rgb" if a.attr_type == AttributeType::Uint16 && a.num_elements == 3 => {
                    rgb = Some(offset);
                }
                "intensity" if a.attr_type == AttributeType::Uint16 && a.num_elements == 1 => {
                    intensity = Some(offset);
                }
                "normal" if a.attr_type == AttributeType::Float && a.num_elements == 3 => {
                    normal = Some(offset);
                }
                "classification" if a.attr_type == AttributeType::Uint8 && a.num_elements == 1 => {
                    classification = Some(offset);
                }
                _ => {
                    if a.attr_type == AttributeType::Float && a.num_elements == 1 {
                        extras.push((a.name.clone(), offset));
                    }
                }
            }
            offset = offset
                .checked_add(a.size as usize)
                .ok_or_else(|| crate::Error::Attr {
                    name: a.name.clone(),
                    detail: "record stride overflows".to_string(),
                })?;
        }

        let position = position.ok_or_else(|| crate::Error::Attr {
            name: "position".to_string(),
            detail: "attribute schema has no position".to_string(),
        })?;

        Ok(RecordLayout {
            record_size: offset,
            position,
            rgb,
            intensity,
            normal,
            classification,
            extras,
        })
    }

    /// The schema our converter writes: position, then rgb, intensity, normal,
    /// extras, in that order, keeping only those enabled.
    pub fn standard_attributes(
        rgb: bool,
        intensity: bool,
        normals: bool,
        extras: &[String],
    ) -> Vec<Attribute> {
        let mut attrs = vec![Attribute::new("position", AttributeType::Int32, 3)];
        if rgb {
            attrs.push(Attribute::new("rgb", AttributeType::Uint16, 3));
        }
        if intensity {
            attrs.push(Attribute::new("intensity", AttributeType::Uint16, 1));
        }
        if normals {
            attrs.push(Attribute::new("normal", AttributeType::Float, 3));
        }
        for name in extras {
            attrs.push(Attribute::new(name, AttributeType::Float, 1));
        }
        attrs
    }

    /// Sets the class code of one already-written record; no-op without the attribute.
    pub fn set_classification(&self, record: &mut [u8], code: u8) {
        if let Some(o) = self.classification {
            record[o] = code;
        }
    }

    pub fn position_of(&self, record: &[u8]) -> [i32; 3] {
        let o = self.position;
        [
            i32::from_le_bytes(record[o..o + 4].try_into().unwrap()),
            i32::from_le_bytes(record[o + 4..o + 8].try_into().unwrap()),
            i32::from_le_bytes(record[o + 8..o + 12].try_into().unwrap()),
        ]
    }

    /// Appends one record to `out`. `extras.len()` must equal `self.extras.len()`.
    /// Attributes present in the layout but passed as `None` are left zeroed.
    pub fn write_record(
        &self,
        out: &mut Vec<u8>,
        pos: [i32; 3],
        rgb: Option<[u16; 3]>,
        intensity: Option<u16>,
        normal: Option<[f32; 3]>,
        extras: &[f32],
    ) {
        debug_assert_eq!(extras.len(), self.extras.len(), "extras count mismatch");
        let start = out.len();
        out.resize(start + self.record_size, 0);
        let record = &mut out[start..];

        let o = self.position;
        record[o..o + 4].copy_from_slice(&pos[0].to_le_bytes());
        record[o + 4..o + 8].copy_from_slice(&pos[1].to_le_bytes());
        record[o + 8..o + 12].copy_from_slice(&pos[2].to_le_bytes());

        if let (Some(o), Some(c)) = (self.rgb, rgb) {
            record[o..o + 2].copy_from_slice(&c[0].to_le_bytes());
            record[o + 2..o + 4].copy_from_slice(&c[1].to_le_bytes());
            record[o + 4..o + 6].copy_from_slice(&c[2].to_le_bytes());
        }
        if let (Some(o), Some(i)) = (self.intensity, intensity) {
            record[o..o + 2].copy_from_slice(&i.to_le_bytes());
        }
        if let (Some(o), Some(n)) = (self.normal, normal) {
            record[o..o + 4].copy_from_slice(&n[0].to_le_bytes());
            record[o + 4..o + 8].copy_from_slice(&n[1].to_le_bytes());
            record[o + 8..o + 12].copy_from_slice(&n[2].to_le_bytes());
        }
        for ((_, o), value) in self.extras.iter().zip(extras) {
            record[*o..*o + 4].copy_from_slice(&value.to_le_bytes());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::format::metadata::{Attribute, AttributeType};

    #[test]
    fn standard_layout_offsets() {
        let attrs = RecordLayout::standard_attributes(true, true, false, &[]);
        assert_eq!(
            attrs.iter().map(|a| a.name.as_str()).collect::<Vec<_>>(),
            ["position", "rgb", "intensity"]
        );
        let layout = RecordLayout::from_attributes(&attrs).unwrap();
        assert_eq!(layout.record_size, 20);
        assert_eq!(layout.position, 0);
        assert_eq!(layout.rgb, Some(12));
        assert_eq!(layout.intensity, Some(18));
        assert_eq!(layout.normal, None);
        assert!(layout.extras.is_empty());
    }

    #[test]
    fn classification_attribute_gets_an_offset() {
        let attrs = vec![
            Attribute::new("position", AttributeType::Int32, 3),
            Attribute::new("rgb", AttributeType::Uint16, 3),
            Attribute::new("classification", AttributeType::Uint8, 1),
            Attribute::new("intensity", AttributeType::Uint16, 1),
        ];
        let layout = RecordLayout::from_attributes(&attrs).unwrap();
        assert_eq!(layout.record_size, 21);
        assert_eq!(layout.rgb, Some(12));
        assert_eq!(layout.classification, Some(18));
        assert_eq!(layout.intensity, Some(19));
        assert!(layout.extras.is_empty());
    }

    #[test]
    fn other_uint8_attribute_is_still_skipped() {
        let attrs = vec![
            Attribute::new("position", AttributeType::Int32, 3),
            Attribute::new("return_number", AttributeType::Uint8, 1),
            Attribute::new("intensity", AttributeType::Uint16, 1),
        ];
        let layout = RecordLayout::from_attributes(&attrs).unwrap();
        assert_eq!(layout.record_size, 15);
        assert_eq!(layout.classification, None);
        assert_eq!(layout.intensity, Some(13), "shifted by the skipped uint8");
        assert!(layout.extras.is_empty());
    }

    #[test]
    fn float_scalars_become_extras() {
        let attrs = vec![
            Attribute::new("position", AttributeType::Int32, 3),
            Attribute::new("normal", AttributeType::Float, 3),
            Attribute::new("curvature", AttributeType::Float, 1),
            Attribute::new("gps-time", AttributeType::Double, 1),
            Attribute::new("deviation", AttributeType::Float, 1),
        ];
        let layout = RecordLayout::from_attributes(&attrs).unwrap();
        assert_eq!(layout.normal, Some(12));
        assert_eq!(
            layout.extras,
            vec![("curvature".to_string(), 24), ("deviation".to_string(), 36)]
        );
        assert_eq!(layout.record_size, 40);
    }

    #[test]
    fn missing_or_wrong_position_is_an_attr_error() {
        let no_position = vec![Attribute::new("rgb", AttributeType::Uint16, 3)];
        let err = RecordLayout::from_attributes(&no_position).unwrap_err();
        assert!(matches!(err, crate::Error::Attr { .. }), "got {err:?}");

        let wrong_type = vec![Attribute::new("position", AttributeType::Float, 3)];
        let err = RecordLayout::from_attributes(&wrong_type).unwrap_err();
        assert!(matches!(err, crate::Error::Attr { .. }), "got {err:?}");
    }

    #[test]
    fn declared_attribute_sizes_must_match_their_schema() {
        let mut position = Attribute::new("position", AttributeType::Int32, 3);
        position.size = 0;
        let err = RecordLayout::from_attributes(&[position]).unwrap_err();
        assert!(matches!(err, crate::Error::Attr { .. }), "got {err:?}");

        let mut rgb = Attribute::new("rgb", AttributeType::Uint16, 3);
        rgb.size = 2;
        let attrs = vec![Attribute::new("position", AttributeType::Int32, 3), rgb];
        let err = RecordLayout::from_attributes(&attrs).unwrap_err();
        assert!(matches!(err, crate::Error::Attr { .. }), "got {err:?}");
    }

    #[test]
    fn write_record_then_position_of_roundtrip() {
        let attrs = RecordLayout::standard_attributes(true, true, true, &["curvature".to_string()]);
        let layout = RecordLayout::from_attributes(&attrs).unwrap();
        assert_eq!(layout.record_size, 12 + 6 + 2 + 12 + 4);

        let mut out = Vec::new();
        layout.write_record(
            &mut out,
            [-5, 7, 123_456],
            Some([1, 2, 3]),
            Some(4),
            Some([0.5, -0.5, 1.0]),
            &[2.25],
        );
        layout.write_record(&mut out, [1, 2, 3], None, None, None, &[0.0]);

        assert_eq!(out.len(), 2 * layout.record_size);
        assert_eq!(
            layout.position_of(&out[..layout.record_size]),
            [-5, 7, 123_456]
        );
        assert_eq!(layout.position_of(&out[layout.record_size..]), [1, 2, 3]);

        let rgb_at = layout.rgb.unwrap();
        assert_eq!(
            u16::from_le_bytes(out[rgb_at..rgb_at + 2].try_into().unwrap()),
            1
        );
        let extra_at = layout.extras[0].1;
        assert_eq!(
            f32::from_le_bytes(out[extra_at..extra_at + 4].try_into().unwrap()),
            2.25
        );
        // Attributes not supplied stay zeroed.
        let second = &out[layout.record_size..];
        assert_eq!(
            u16::from_le_bytes(second[rgb_at..rgb_at + 2].try_into().unwrap()),
            0
        );
    }
}
