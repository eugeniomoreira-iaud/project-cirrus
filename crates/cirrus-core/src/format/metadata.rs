//! `metadata.json`: the Potree 2.0 schema plus our `sources` extension,
//! and the quantizer mapping global f64 coordinates to stored i32.

use std::path::Path;
use std::time::UNIX_EPOCH;

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Metadata {
    /// Always `"2.0"`.
    pub version: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub description: String,
    pub points: u64,
    #[serde(default)]
    pub projection: String,
    pub hierarchy: HierarchyInfo,
    pub offset: [f64; 3],
    pub scale: [f64; 3],
    pub spacing: f64,
    pub bounding_box: BoundingBox,
    /// Always `"DEFAULT"` (uncompressed) in v1.
    pub encoding: String,
    pub attributes: Vec<Attribute>,
    /// cirrus-core extension: one fingerprint per input file, used for cache validation.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sources: Vec<SourceFingerprint>,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HierarchyInfo {
    pub first_chunk_size: u64,
    pub step_size: u32,
    pub depth: u32,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct BoundingBox {
    pub min: [f64; 3],
    pub max: [f64; 3],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AttributeType {
    Int8,
    Int16,
    Int32,
    Int64,
    Uint8,
    Uint16,
    Uint32,
    Uint64,
    Float,
    Double,
    Undefined,
}

impl AttributeType {
    pub fn element_size(self) -> u32 {
        match self {
            AttributeType::Int8 | AttributeType::Uint8 | AttributeType::Undefined => 1,
            AttributeType::Int16 | AttributeType::Uint16 => 2,
            AttributeType::Int32 | AttributeType::Uint32 | AttributeType::Float => 4,
            AttributeType::Int64 | AttributeType::Uint64 | AttributeType::Double => 8,
        }
    }
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Attribute {
    pub name: String,
    #[serde(default)]
    pub description: String,
    pub size: u32,
    pub num_elements: u32,
    pub element_size: u32,
    #[serde(rename = "type")]
    pub attr_type: AttributeType,
    #[serde(default)]
    pub min: Vec<f64>,
    #[serde(default)]
    pub max: Vec<f64>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub scale: Vec<f64>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub offset: Vec<f64>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub histogram: Vec<i64>,
}

impl Attribute {
    /// Standard attribute: `size = num_elements * element_size`, empty `min`/`max`
    /// (the converter fills them), `scale` all ones, `offset` all zeros.
    pub fn new(name: &str, attr_type: AttributeType, num_elements: u32) -> Self {
        let element_size = attr_type.element_size();
        Attribute {
            name: name.to_string(),
            description: String::new(),
            size: num_elements * element_size,
            num_elements,
            element_size,
            attr_type,
            min: Vec::new(),
            max: Vec::new(),
            scale: vec![1.0; num_elements as usize],
            offset: vec![0.0; num_elements as usize],
            histogram: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct SourceFingerprint {
    /// Absolute path with forward slashes.
    pub path: String,
    pub size: u64,
    /// Seconds since the Unix epoch.
    pub mtime: i64,
}

/// Canonical path as a string with forward slashes, without the Windows `\\?\` prefix.
fn normalize_path(p: &Path) -> String {
    let s = p.to_string_lossy().replace('\\', "/");
    match s.strip_prefix("//?/UNC/") {
        Some(rest) => format!("//{rest}"),
        None => match s.strip_prefix("//?/") {
            Some(rest) => rest.to_string(),
            None => s,
        },
    }
}

fn mtime_secs(meta: &std::fs::Metadata) -> i64 {
    meta.modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

impl SourceFingerprint {
    pub fn of(path: &Path) -> crate::Result<Self> {
        let canonical = std::fs::canonicalize(path)?;
        let meta = std::fs::metadata(&canonical)?;
        Ok(SourceFingerprint {
            path: normalize_path(&canonical),
            size: meta.len(),
            mtime: mtime_secs(&meta),
        })
    }

    /// False if the file is missing or its size or mtime differs.
    pub fn matches_disk(&self) -> bool {
        match std::fs::metadata(Path::new(&self.path)) {
            Ok(meta) => meta.len() == self.size && mtime_secs(&meta) == self.mtime,
            Err(_) => false,
        }
    }
}

impl Metadata {
    /// `path` is `.../metadata.json`.
    pub fn read(path: &Path) -> crate::Result<Self> {
        let text = std::fs::read_to_string(path)?;
        serde_json::from_str(&text).map_err(|e| crate::Error::Format {
            path: path.to_path_buf(),
            detail: format!("metadata.json: {e}"),
        })
    }

    /// Writes pretty JSON.
    pub fn write(&self, path: &Path) -> crate::Result<()> {
        let text = serde_json::to_string_pretty(self).map_err(|e| crate::Error::Format {
            path: path.to_path_buf(),
            detail: format!("serializing metadata: {e}"),
        })?;
        std::fs::write(path, text)?;
        Ok(())
    }

    /// Edge length of the cubic root box.
    pub fn cube_edge(&self) -> f64 {
        self.bounding_box.max[0] - self.bounding_box.min[0]
    }

    pub fn level_spacing(&self, level: u32) -> f64 {
        self.spacing / 2f64.powi(level as i32)
    }
}

/// Quantization between global f64 and stored i32.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Quantizer {
    pub offset: [f64; 3],
    pub scale: [f64; 3],
}

impl Quantizer {
    pub fn from_metadata(m: &Metadata) -> Self {
        Quantizer {
            offset: m.offset,
            scale: m.scale,
        }
    }

    pub fn quantize(&self, p: [f64; 3]) -> [i32; 3] {
        [
            ((p[0] - self.offset[0]) / self.scale[0]).round() as i32,
            ((p[1] - self.offset[1]) / self.scale[1]).round() as i32,
            ((p[2] - self.offset[2]) / self.scale[2]).round() as i32,
        ]
    }

    /// Local coordinates, relative to `Metadata::offset`.
    pub fn dequantize_local(&self, q: [i32; 3]) -> [f32; 3] {
        [
            (q[0] as f64 * self.scale[0]) as f32,
            (q[1] as f64 * self.scale[1]) as f32,
            (q[2] as f64 * self.scale[2]) as f32,
        ]
    }

    pub fn dequantize_global(&self, q: [i32; 3]) -> [f64; 3] {
        [
            q[0] as f64 * self.scale[0] + self.offset[0],
            q[1] as f64 * self.scale[1] + self.offset[1],
            q[2] as f64 * self.scale[2] + self.offset[2],
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn attribute_type_names_match_potree() {
        let cases = [
            (AttributeType::Int8, "int8", 1u32),
            (AttributeType::Int16, "int16", 2),
            (AttributeType::Int32, "int32", 4),
            (AttributeType::Int64, "int64", 8),
            (AttributeType::Uint8, "uint8", 1),
            (AttributeType::Uint16, "uint16", 2),
            (AttributeType::Uint32, "uint32", 4),
            (AttributeType::Uint64, "uint64", 8),
            (AttributeType::Float, "float", 4),
            (AttributeType::Double, "double", 8),
            (AttributeType::Undefined, "undefined", 1),
        ];
        for (ty, name, size) in cases {
            let json = serde_json::to_string(&ty).unwrap();
            assert_eq!(json, format!("\"{name}\""));
            assert_eq!(serde_json::from_str::<AttributeType>(&json).unwrap(), ty);
            assert_eq!(ty.element_size(), size, "{name}");
        }
    }

    #[test]
    fn attribute_new_fills_size_scale_and_offset() {
        let a = Attribute::new("rgb", AttributeType::Uint16, 3);
        assert_eq!(a.size, 6);
        assert_eq!(a.element_size, 2);
        assert_eq!(a.num_elements, 3);
        assert_eq!(a.scale, vec![1.0, 1.0, 1.0]);
        assert_eq!(a.offset, vec![0.0, 0.0, 0.0]);
        assert!(a.min.is_empty() && a.max.is_empty() && a.histogram.is_empty());
    }

    #[test]
    fn quantize_roundtrip_at_utm_scale() {
        let q = Quantizer {
            offset: [500000.0, 4000000.0, 100.0],
            scale: [0.001, 0.001, 0.001],
        };
        let p = [500123.456789, 4000987.654321, 187.5];
        let qi = q.quantize(p);
        assert_eq!(qi, [123457, 987654, 87500]);
        let g = q.dequantize_global(qi);
        for a in 0..3 {
            assert!(
                (g[a] - p[a]).abs() <= 0.0005,
                "axis {a}: {} vs {}",
                g[a],
                p[a]
            );
        }
    }

    #[test]
    fn dequantize_local_f32_error_stays_under_one_centimeter() {
        // 1 km cube anchored at a UTM origin: local coordinates run 0..1000 m.
        let q = Quantizer {
            offset: [500000.0, 4000000.0, 100.0],
            scale: [0.001, 0.001, 0.001],
        };
        for i in 0..=1000 {
            let step = i as f64;
            let p = [500000.0 + step, 4000000.0 + step, 100.0 + step];
            let qi = q.quantize(p);
            let local = q.dequantize_local(qi);
            for a in 0..3 {
                let exact = qi[a] as f64 * q.scale[a];
                assert!(
                    (local[a] as f64 - exact).abs() <= 0.01,
                    "axis {a} at {step} m: f32 {} vs exact {exact}",
                    local[a]
                );
            }
        }
    }

    #[test]
    fn fingerprint_matches_then_detects_a_changed_file() {
        use std::io::Write;

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("cloud.laz");
        std::fs::write(&path, b"hello").unwrap();

        let fp = SourceFingerprint::of(&path).unwrap();
        assert_eq!(fp.size, 5);
        assert!(
            !fp.path.contains('\\'),
            "path must use forward slashes: {}",
            fp.path
        );
        assert!(fp.path.ends_with("cloud.laz"));
        assert!(fp.matches_disk());

        let mut f = std::fs::OpenOptions::new()
            .append(true)
            .open(&path)
            .unwrap();
        f.write_all(b"!").unwrap();
        f.sync_all().unwrap();
        drop(f);

        assert!(!fp.matches_disk());
    }

    #[test]
    fn fingerprint_of_a_missing_file_does_not_match() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("gone.laz");
        std::fs::write(&path, b"x").unwrap();
        let fp = SourceFingerprint::of(&path).unwrap();
        std::fs::remove_file(&path).unwrap();
        assert!(!fp.matches_disk());
    }

    #[test]
    fn normalize_path_preserves_extended_unc_authority() {
        assert_eq!(
            normalize_path(std::path::Path::new(r"\\?\UNC\server\share\cloud.laz")),
            "//server/share/cloud.laz"
        );
    }

    #[test]
    fn cube_edge_and_level_spacing() {
        let mut m = sample_metadata();
        m.bounding_box = BoundingBox {
            min: [0.0, 0.0, 0.0],
            max: [128.0, 128.0, 128.0],
        };
        m.spacing = 1.0;
        assert_eq!(m.cube_edge(), 128.0);
        assert_eq!(m.level_spacing(0), 1.0);
        assert_eq!(m.level_spacing(3), 0.125);
    }

    /// Minimal valid metadata used by the tests above.
    fn sample_metadata() -> Metadata {
        Metadata {
            version: "2.0".to_string(),
            name: "test".to_string(),
            description: String::new(),
            points: 0,
            projection: String::new(),
            hierarchy: HierarchyInfo {
                first_chunk_size: 22,
                step_size: 5,
                depth: 0,
            },
            offset: [0.0, 0.0, 0.0],
            scale: [0.001, 0.001, 0.001],
            spacing: 1.0,
            bounding_box: BoundingBox {
                min: [0.0, 0.0, 0.0],
                max: [1.0, 1.0, 1.0],
            },
            encoding: "DEFAULT".to_string(),
            attributes: vec![Attribute::new("position", AttributeType::Int32, 3)],
            sources: Vec::new(),
        }
    }
}
