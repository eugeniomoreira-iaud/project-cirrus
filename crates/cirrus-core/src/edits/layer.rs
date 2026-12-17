//! Edit layers: what a lasso or plane selected, the class it assigns, and the
//! `.layer` file that stores it.

use std::io::Write;
use std::path::Path;

use serde::{Deserialize, Serialize};

use super::filter::FilterSpec;
use super::members::{Members, NodeEntry, Stored};
use crate::{Error, Result};

/// Class index: 0–255 are LAS codes, 256 and up are deletion classes.
pub type ClassIndex = u32;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum LayerKind {
    Lasso(LassoGeometry),
    Plane(PlaneGeometry),
    Filter(FilterSpec),
    /// Points whose effective class is this one.
    Class(ClassIndex),
}

/// A screen polygon, fixed to the cloud's local frame when drawn.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LassoGeometry {
    /// Physical pixels, top-left origin.
    pub polygon: Vec<[f64; 2]>,
    /// View-projection × translate(−camera origin) × cloud local-to-world.
    pub local_to_clip: [[f64; 4]; 4],
    pub viewport: [u32; 2],
}

/// Points within `tolerance` of a plane, in cloud-local coordinates.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PlaneGeometry {
    pub point: [f64; 3],
    /// Unit length.
    pub normal: [f64; 3],
    pub tolerance: f64,
    /// Points must also lie in this box (same frame as `point`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bounds: Option<ClipFrame>,
}

/// One step of a selection, folded in order over each point.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum SelectOp {
    Add(LayerKind),
    Subtract(LayerKind),
    /// Flips the set so far.
    Invert,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LayerSpec {
    pub id: u64,
    pub ops: Vec<SelectOp>,
    pub target: ClassIndex,
    /// Classes visible when the layer was created; only their points count.
    pub visible: Vec<ClassIndex>,
    /// The cloud's clip box at creation.
    pub clip: Option<CloudClip>,
    /// The scene's clip box at creation, seen from the cloud's local frame.
    #[serde(default)]
    pub scene_clip: Option<ClipFrame>,
}

/// A cloud's clip box in its local frame. Field order is load-bearing: the
/// old `[min, max, keep_inside]` array deserializes into it with yaw 0.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct CloudClip {
    pub min: [f64; 3],
    pub max: [f64; 3],
    pub keep_inside: bool,
    /// Radians about the cloud frame's Z through the box centre.
    #[serde(default)]
    pub yaw: f64,
}

impl CloudClip {
    pub fn frame(&self) -> ClipFrame {
        ClipFrame::new(
            self.min,
            self.max,
            self.yaw,
            IDENTITY_ROWS,
            self.keep_inside,
        )
    }
}

/// A clip box as a test on positions: `rows` map a position to the box's
/// unit cube, -1 to 1 on each axis.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct ClipFrame {
    pub rows: [[f64; 4]; 3],
    pub keep_inside: bool,
}

impl ClipFrame {
    /// The box `min`..`max`, turned by `yaw` radians about the vertical axis
    /// through its centre, for positions that the affine rows `to_frame` map
    /// into the box's frame.
    pub fn new(
        min: [f64; 3],
        max: [f64; 3],
        yaw: f64,
        to_frame: [[f64; 4]; 3],
        keep_inside: bool,
    ) -> Self {
        let centre: [f64; 3] = std::array::from_fn(|a| 0.5 * (min[a] + max[a]));
        let half: [f64; 3] = std::array::from_fn(|a| (0.5 * (max[a] - min[a])).max(1e-12));
        let (sin, cos) = yaw.sin_cos();
        let unit = [
            [
                cos / half[0],
                sin / half[0],
                0.0,
                -(cos * centre[0] + sin * centre[1]) / half[0],
            ],
            [
                -sin / half[1],
                cos / half[1],
                0.0,
                (sin * centre[0] - cos * centre[1]) / half[1],
            ],
            [0.0, 0.0, 1.0 / half[2], -centre[2] / half[2]],
        ];
        let rows = std::array::from_fn(|i| {
            std::array::from_fn(|j| {
                let through = (0..3).map(|k| unit[i][k] * to_frame[k][j]).sum::<f64>();
                if j == 3 {
                    through + unit[i][3]
                } else {
                    through
                }
            })
        });
        Self { rows, keep_inside }
    }

    /// Keeps points inside the box at `centre` with orthonormal `axes` and
    /// `half` extents.
    pub fn oriented(centre: [f64; 3], axes: [[f64; 3]; 3], half: [f64; 3]) -> Self {
        let rows = std::array::from_fn(|i| {
            let a = axes[i].map(|c| c / half[i]);
            [
                a[0],
                a[1],
                a[2],
                -(a[0] * centre[0] + a[1] * centre[1] + a[2] * centre[2]),
            ]
        });
        Self {
            rows,
            keep_inside: true,
        }
    }

    /// `p` in the box's unit cube.
    pub fn unit(&self, p: [f64; 3]) -> [f64; 3] {
        self.rows
            .map(|row| row[0] * p[0] + row[1] * p[1] + row[2] * p[2] + row[3])
    }

    pub fn keeps(&self, p: [f64; 3]) -> bool {
        let inside = self.unit(p).iter().all(|u| u.abs() <= 1.0);
        inside == self.keep_inside
    }
}

/// Affine rows of the identity.
pub const IDENTITY_ROWS: [[f64; 4]; 3] = [
    [1.0, 0.0, 0.0, 0.0],
    [0.0, 1.0, 0.0, 0.0],
    [0.0, 0.0, 1.0, 0.0],
];

#[derive(Clone, Debug, PartialEq)]
pub struct Layer {
    pub spec: LayerSpec,
    pub members: Members,
    /// False while the selection job has not visited every node.
    pub complete: bool,
}

const MAGIC: &[u8; 8] = b"CIRLYR02";
const ENCODING_LIST: u8 = 0;
const ENCODING_BITMAP: u8 = 1;

#[derive(Serialize, Deserialize)]
struct Header {
    spec: LayerSpec,
    complete: bool,
}

/// Effective classes of a node's points: the target of the last layer that
/// contains a point, else its source code.
pub fn merge_classes(base: &[u8], node: &str, layers: &[&Layer]) -> Vec<ClassIndex> {
    let mut classes = base
        .iter()
        .map(|&code| ClassIndex::from(code))
        .collect::<Vec<_>>();
    for layer in layers {
        if let Some(members) = layer.members.get(node) {
            for index in members.iter() {
                if let Some(class) = classes.get_mut(index as usize) {
                    *class = layer.spec.target;
                }
            }
        }
    }
    classes
}

/// Writes `layer` to `path` through a temporary file and a rename, so a
/// reader never sees half a layer.
///
/// Format, little-endian: magic `CIRLYR02`; `u32` JSON length and JSON of the
/// spec and `complete`; then per node: `u16` name length, name, `u8` encoding
/// (0 sorted `u32` list, 1 bitmap), `u32` node point count, `u32` payload
/// length, payload.
pub fn write_layer(path: &Path, layer: &Layer) -> Result<()> {
    let header = serde_json::to_vec(&Header {
        spec: layer.spec.clone(),
        complete: layer.complete,
    })
    .map_err(|error| format_error(path, error.to_string()))?;
    let mut bytes = Vec::with_capacity(16 + header.len());
    bytes.extend_from_slice(MAGIC);
    bytes.extend_from_slice(&len_u32(path, header.len())?.to_le_bytes());
    bytes.extend_from_slice(&header);
    for (name, entry) in layer.members.entries() {
        let name_len = u16::try_from(name.len())
            .map_err(|_| format_error(path, format!("node name too long: {name}")))?;
        bytes.extend_from_slice(&name_len.to_le_bytes());
        bytes.extend_from_slice(name.as_bytes());
        let (encoding, payload) = match &entry.stored {
            Stored::List(list) => (
                ENCODING_LIST,
                list.iter().flat_map(|index| index.to_le_bytes()).collect(),
            ),
            Stored::Bitmap(bits) => (ENCODING_BITMAP, bits.clone()),
        };
        bytes.push(encoding);
        bytes.extend_from_slice(&entry.points.to_le_bytes());
        bytes.extend_from_slice(&len_u32(path, payload.len())?.to_le_bytes());
        bytes.extend_from_slice(&payload);
    }

    let mut temp = path.as_os_str().to_owned();
    temp.push(".tmp");
    let temp = Path::new(&temp);
    let mut file = std::fs::File::create(temp)?;
    file.write_all(&bytes)?;
    file.sync_all()?;
    drop(file);
    std::fs::rename(temp, path)?;
    Ok(())
}

pub fn read_layer(path: &Path) -> Result<Layer> {
    let bytes = std::fs::read(path)?;
    let mut reader = Reader {
        bytes: &bytes,
        at: 0,
    };
    let truncated = || format_error(path, "truncated layer file".into());

    if reader.take(MAGIC.len()).ok_or_else(truncated)? != MAGIC {
        return Err(format_error(path, "not a layer file".into()));
    }
    let header_len = reader.u32().ok_or_else(truncated)? as usize;
    let header: Header = serde_json::from_slice(reader.take(header_len).ok_or_else(truncated)?)
        .map_err(|error| format_error(path, error.to_string()))?;

    let mut members = Members::default();
    while reader.at < bytes.len() {
        let name_len = usize::from(reader.u16().ok_or_else(truncated)?);
        let name = std::str::from_utf8(reader.take(name_len).ok_or_else(truncated)?)
            .map_err(|_| format_error(path, "node name is not UTF-8".into()))?
            .to_owned();
        let encoding = reader.take(1).ok_or_else(truncated)?[0];
        let points = reader.u32().ok_or_else(truncated)?;
        let payload_len = reader.u32().ok_or_else(truncated)? as usize;
        let payload = reader.take(payload_len).ok_or_else(truncated)?;
        let invalid = |detail: &str| format_error(path, format!("node {name}: {detail}"));
        let entry = match encoding {
            ENCODING_LIST => {
                if payload.len() % 4 != 0 {
                    return Err(invalid("list length is not a multiple of 4"));
                }
                let list = payload
                    .chunks_exact(4)
                    .map(|chunk| u32::from_le_bytes(chunk.try_into().unwrap()))
                    .collect::<Vec<_>>();
                if !list.windows(2).all(|pair| pair[0] < pair[1])
                    || list.last().is_some_and(|&last| last >= points)
                {
                    return Err(invalid("list is not sorted within the node"));
                }
                NodeEntry {
                    points,
                    count: list.len() as u32,
                    stored: Stored::List(list),
                }
            }
            ENCODING_BITMAP => {
                if payload.len() != points.div_ceil(8) as usize {
                    return Err(invalid("bitmap length does not match the node"));
                }
                NodeEntry {
                    points,
                    count: payload.iter().map(|byte| byte.count_ones()).sum(),
                    stored: Stored::Bitmap(payload.to_vec()),
                }
            }
            _ => return Err(invalid("unknown encoding")),
        };
        members.insert_entry(name, entry);
    }

    Ok(Layer {
        spec: header.spec,
        members,
        complete: header.complete,
    })
}

struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    fn take(&mut self, len: usize) -> Option<&'a [u8]> {
        let slice = self.bytes.get(self.at..self.at.checked_add(len)?)?;
        self.at += len;
        Some(slice)
    }

    fn u16(&mut self) -> Option<u16> {
        Some(u16::from_le_bytes(self.take(2)?.try_into().ok()?))
    }

    fn u32(&mut self) -> Option<u32> {
        Some(u32::from_le_bytes(self.take(4)?.try_into().ok()?))
    }
}

fn len_u32(path: &Path, len: usize) -> Result<u32> {
    u32::try_from(len).map_err(|_| format_error(path, format!("section of {len} bytes")))
}

fn format_error(path: &Path, detail: String) -> Error {
    Error::Format {
        path: path.to_owned(),
        detail,
    }
}

#[cfg(test)]
mod clip_frame_tests {
    use super::{ClipFrame, CloudClip, LayerSpec, IDENTITY_ROWS};

    #[test]
    fn legacy_clip_tuples_load_unturned() {
        let clip: CloudClip = serde_json::from_str("[[-1,-1,-1],[1,1,1],true]").unwrap();
        assert_eq!(
            clip,
            CloudClip {
                min: [-1.0; 3],
                max: [1.0; 3],
                keep_inside: true,
                yaw: 0.0
            }
        );
        let spec: LayerSpec = serde_json::from_str(
            r#"{"id":1,"ops":[],"target":2,"visible":[2],"clip":[[0,0,0],[1,1,1],false]}"#,
        )
        .unwrap();
        assert_eq!(
            spec.clip,
            Some(CloudClip {
                min: [0.0; 3],
                max: [1.0; 3],
                keep_inside: false,
                yaw: 0.0
            })
        );
        assert_eq!(spec.scene_clip, None);
        let turned = CloudClip { yaw: 0.5, ..clip };
        let text = serde_json::to_string(&turned).unwrap();
        assert_eq!(serde_json::from_str::<CloudClip>(&text).unwrap(), turned);
    }

    #[test]
    fn a_yawed_box_keeps_points_along_its_own_axes() {
        // 4 m by 1 m box at (10, 0, 0), turned 90°: long along world Y.
        let quarter = std::f64::consts::FRAC_PI_2;
        let frame = ClipFrame::new(
            [8.0, -0.5, 0.0],
            [12.0, 0.5, 1.0],
            quarter,
            IDENTITY_ROWS,
            true,
        );
        assert!(frame.keeps([10.0, 1.9, 0.5]));
        assert!(!frame.keeps([11.9, 0.0, 0.5]));
        assert!(!frame.keeps([10.0, 0.0, 1.5]));
        let outside = ClipFrame {
            keep_inside: false,
            ..frame
        };
        assert!(outside.keeps([11.9, 0.0, 0.5]));
    }

    #[test]
    fn to_frame_maps_positions_before_the_test() {
        // Local positions shifted by +100 on X reach the box's frame.
        let mut shift = IDENTITY_ROWS;
        shift[0][3] = 100.0;
        let frame = ClipFrame::new([99.0; 3], [101.0; 3], 0.0, shift, true);
        assert!(frame.keeps([0.0, 100.0, 100.0]));
        assert!(!frame.keeps([100.0, 100.0, 100.0]));
    }
}
