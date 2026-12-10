//! LAS / LAZ input. `las::Reader` is not `Send`, so [`LasSource`] keeps only the
//! parsed header state and opens a fresh reader inside `read_batches`.

use std::path::{Path, PathBuf};

use las::Reader;

use super::{PointBatch, PointSource, SourceInfo};
use crate::format::node::Aabb;
use crate::{Error, Result};

pub const EXTRA_BYTES_DESCRIPTOR_SIZE: usize = 192;

#[derive(Debug, Clone, PartialEq)]
pub struct ExtraByteDescriptor {
    pub name: String,
    pub data_type: u8,
    pub size: usize,
    pub byte_offset: usize,
    pub scale: f64,
    pub value_offset: f64,
}

pub fn parse_extra_bytes_vlr(vlrs: &[las::Vlr]) -> Vec<ExtraByteDescriptor> {
    let Some(vlr) = vlrs
        .iter()
        .find(|v| v.user_id.trim_end_matches('\0') == "LASF_Spec" && v.record_id == 4)
    else {
        return Vec::new();
    };

    if vlr.data.is_empty() || vlr.data.len() % EXTRA_BYTES_DESCRIPTOR_SIZE != 0 {
        log::warn!(
            "Extra Bytes VLR payload is {} bytes, not a multiple of {}; ignoring extra attributes",
            vlr.data.len(),
            EXTRA_BYTES_DESCRIPTOR_SIZE
        );
        return Vec::new();
    }

    let mut out = Vec::new();
    let mut byte_offset = 0;
    for raw in vlr.data.chunks_exact(EXTRA_BYTES_DESCRIPTOR_SIZE) {
        let data_type = raw[2];
        let options = raw[3];
        let Some(size) = extra_byte_size(data_type) else {
            log::warn!("Extra Bytes descriptor '{}' has unsupported data_type {}; ignoring all extra attributes from this file", nul_terminated(&raw[4..36]), data_type);
            return Vec::new();
        };
        let scale = if options & 0x08 != 0 {
            f64::from_le_bytes(raw[112..120].try_into().expect("8 bytes"))
        } else {
            1.0
        };
        let value_offset = if options & 0x10 != 0 {
            f64::from_le_bytes(raw[136..144].try_into().expect("8 bytes"))
        } else {
            0.0
        };
        out.push(ExtraByteDescriptor {
            name: nul_terminated(&raw[4..36]),
            data_type,
            size,
            byte_offset,
            scale,
            value_offset,
        });
        byte_offset += size;
    }
    out
}

fn extra_byte_size(data_type: u8) -> Option<usize> {
    Some(match data_type {
        1 | 2 => 1,
        3 | 4 => 2,
        5 | 6 | 9 => 4,
        7 | 8 | 10 => 8,
        _ => return None,
    })
}

fn nul_terminated(bytes: &[u8]) -> String {
    let end = bytes.iter().position(|b| *b == 0).unwrap_or(bytes.len());
    String::from_utf8_lossy(&bytes[..end]).into_owned()
}

fn extra_value(d: &ExtraByteDescriptor, bytes: &[u8]) -> f32 {
    let s = &bytes[d.byte_offset..d.byte_offset + d.size];
    let raw = match d.data_type {
        1 => s[0] as f64,
        2 => s[0] as i8 as f64,
        3 => u16::from_le_bytes(s.try_into().expect("2 bytes")) as f64,
        4 => i16::from_le_bytes(s.try_into().expect("2 bytes")) as f64,
        5 => u32::from_le_bytes(s.try_into().expect("4 bytes")) as f64,
        6 => i32::from_le_bytes(s.try_into().expect("4 bytes")) as f64,
        7 => u64::from_le_bytes(s.try_into().expect("8 bytes")) as f64,
        8 => i64::from_le_bytes(s.try_into().expect("8 bytes")) as f64,
        9 => f32::from_le_bytes(s.try_into().expect("4 bytes")) as f64,
        10 => f64::from_le_bytes(s.try_into().expect("8 bytes")),
        _ => unreachable!("parser rejects other data types"),
    };
    (raw * d.scale + d.value_offset) as f32
}

pub struct LasSource {
    info: SourceInfo,
    descriptors: Vec<ExtraByteDescriptor>,
    extra_stride: usize,
}

impl LasSource {
    pub fn open(path: &Path) -> Result<LasSource> {
        let reader = Reader::from_path(path).map_err(|e| source_error(path, 0, &e))?;
        let header = reader.header();
        let bounds = header.bounds();
        let bbox = Aabb::new(
            [bounds.min.x, bounds.min.y, bounds.min.z],
            [bounds.max.x, bounds.max.y, bounds.max.z],
        );
        let mut vlrs = header.vlrs().clone();
        vlrs.extend(header.evlrs().iter().cloned());
        let descriptors = parse_extra_bytes_vlr(&vlrs);
        let extra_stride = descriptors.iter().map(|d| d.size).sum();
        let info = SourceInfo {
            path: path.to_path_buf(),
            num_points: Some(header.number_of_points()),
            bbox: Some(bbox),
            has_rgb: header.point_format().has_color,
            has_intensity: true,
            has_normals: false,
            has_classification: true,
            extras: descriptors.iter().map(|d| d.name.clone()).collect(),
        };
        Ok(Self {
            info,
            descriptors,
            extra_stride,
        })
    }

    fn new_batch(&self, cap: usize) -> PointBatch {
        PointBatch {
            xyz: Vec::with_capacity(cap),
            rgb: self.info.has_rgb.then(|| Vec::with_capacity(cap)),
            intensity: Some(Vec::with_capacity(cap)),
            normals: None,
            classification: Some(Vec::with_capacity(cap)),
            extras: self
                .descriptors
                .iter()
                .map(|d| (d.name.clone(), Vec::with_capacity(cap)))
                .collect(),
        }
    }
}

impl PointSource for LasSource {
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
        let mut reader = Reader::from_path(&path).map_err(|e| source_error(&path, 0, &e))?;
        let mut point_index = 0;
        loop {
            let data = reader
                .read_points(batch_size as u64)
                .map_err(|e| source_error(&path, point_index, &e))?;
            if data.is_empty() {
                break;
            }
            let mut batch = self.new_batch(data.len());
            for point in data.points() {
                let point = point.map_err(|e| source_error(&path, point_index, &e))?;
                batch.xyz.push([point.x, point.y, point.z]);
                if let Some(rgb) = batch.rgb.as_mut() {
                    let c = point.color.unwrap_or(las::Color {
                        red: 0,
                        green: 0,
                        blue: 0,
                    });
                    rgb.push([c.red, c.green, c.blue]);
                }
                batch
                    .intensity
                    .as_mut()
                    .expect("intensity exists")
                    .push(point.intensity);
                batch
                    .classification
                    .as_mut()
                    .expect("classification exists")
                    .push(u8::from(point.classification));
                if !self.descriptors.is_empty() {
                    if point.extra_bytes.len() < self.extra_stride {
                        return Err(Error::Source {
                            file: path.clone(),
                            offset: point_index,
                            detail: format!(
                                "point carries {} extra bytes but the Extra Bytes VLR describes {}",
                                point.extra_bytes.len(),
                                self.extra_stride
                            ),
                        });
                    }
                    for (i, d) in self.descriptors.iter().enumerate() {
                        batch.extras[i].1.push(extra_value(d, &point.extra_bytes));
                    }
                }
                point_index += 1;
            }
            f(batch)?;
        }
        Ok(())
    }
}

fn source_error(path: &Path, offset: u64, error: &las::Error) -> Error {
    Error::Source {
        file: PathBuf::from(path),
        offset,
        detail: error.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use las::Vlr;

    fn descriptor_vlr(descriptors: Vec<[u8; EXTRA_BYTES_DESCRIPTOR_SIZE]>) -> Vlr {
        let mut data = Vec::new();
        for d in descriptors {
            data.extend_from_slice(&d);
        }
        Vlr {
            user_id: "LASF_Spec".to_string(),
            record_id: 4,
            description: String::new(),
            data,
        }
    }

    #[test]
    fn parses_an_f32_extra_byte_descriptor() {
        let mut d = [0u8; EXTRA_BYTES_DESCRIPTOR_SIZE];
        d[2] = 9;
        d[3] = 0;
        d[4..14].copy_from_slice(b"curvature\0");
        let vlrs = vec![descriptor_vlr(vec![d])];

        assert_eq!(
            parse_extra_bytes_vlr(&vlrs),
            vec![ExtraByteDescriptor {
                name: "curvature".to_string(),
                data_type: 9,
                size: 4,
                byte_offset: 0,
                scale: 1.0,
                value_offset: 0.0,
            }]
        );
    }

    #[test]
    fn applies_scale_and_offset_flags_and_stacks_byte_offsets() {
        let mut a = [0u8; EXTRA_BYTES_DESCRIPTOR_SIZE];
        a[2] = 3;
        a[3] = 0x08 | 0x10;
        a[4..12].copy_from_slice(b"deviate\0");
        a[112..120].copy_from_slice(&0.5f64.to_le_bytes());
        a[136..144].copy_from_slice(&(-3.0f64).to_le_bytes());
        let mut b = [0u8; EXTRA_BYTES_DESCRIPTOR_SIZE];
        b[2] = 10;
        b[4..13].copy_from_slice(b"amplitude");
        let got = parse_extra_bytes_vlr(&[descriptor_vlr(vec![a, b])]);
        assert_eq!(got.len(), 2);
        assert_eq!(
            (
                &got[0].name,
                got[0].size,
                got[0].byte_offset,
                got[0].scale,
                got[0].value_offset
            ),
            (&"deviate".to_string(), 2, 0, 0.5, -3.0)
        );
        assert_eq!(
            (
                &got[1].name,
                got[1].size,
                got[1].byte_offset,
                got[1].scale,
                got[1].value_offset
            ),
            (&"amplitude".to_string(), 8, 2, 1.0, 0.0)
        );
    }

    #[test]
    fn one_unsupported_data_type_drops_every_extra() {
        let mut a = [0u8; EXTRA_BYTES_DESCRIPTOR_SIZE];
        a[2] = 9;
        a[4..8].copy_from_slice(b"ok\0\0");
        let mut b = [0u8; EXTRA_BYTES_DESCRIPTOR_SIZE];
        b[2] = 0;
        b[4..10].copy_from_slice(b"blob\0\0");
        assert!(parse_extra_bytes_vlr(&[descriptor_vlr(vec![a, b])]).is_empty());
    }

    #[test]
    fn missing_vlr_yields_no_extras() {
        assert!(parse_extra_bytes_vlr(&[]).is_empty());
    }

    #[test]
    fn decodes_scaled_u16_extra_value() {
        let d = ExtraByteDescriptor {
            name: "deviate".to_string(),
            data_type: 3,
            size: 2,
            byte_offset: 1,
            scale: 0.5,
            value_offset: -3.0,
        };
        let bytes = [0u8, 0x00, 0x04];
        assert_eq!(extra_value(&d, &bytes), 1024.0 * 0.5 - 3.0);
    }
}
