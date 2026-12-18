//! Scalar field files: one `f32` per point of a cloud, stored per octree node.
//!
//! Layout: magic `CIRFLD01`, `u32` JSON header length, JSON [`FieldHeader`],
//! `u32` node count, per node `u16` name length, name, `u64` absolute byte
//! offset, `u32` point count; then little-endian `f32` values per node in table
//! order. `NaN` means "no value".
//!
//! Counts and positions are the cache's, so clouds of one cache share a file.
//! A masked writer scatters its own numbering into them; readers of a masked
//! cloud pass values through [`Octree::compact`].

use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::edits::Members;
use crate::{Error, NodeId, Octree, Result};

const MAGIC: &[u8; 8] = b"CIRFLD01";
const FILL_CHUNK: usize = 1 << 18; // 1 MiB of f32

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FieldHeader {
    pub name: String,
    pub unit: String,
}

pub struct FieldWriter {
    file: Option<File>,
    temp: PathBuf,
    path: PathBuf,
    nodes: HashMap<String, (u64, u32)>,
    mask: Option<Arc<Members>>,
}

fn temp_path(path: &Path) -> PathBuf {
    let mut s = path.as_os_str().to_owned();
    s.push(".tmp");
    s.into()
}

fn invalid(detail: &str) -> Error {
    Error::Invalid(format!("field file: {detail}"))
}

impl FieldWriter {
    /// Writes header and table to `<path>.tmp` and fills every value with NaN.
    /// The table lists every cache node with points.
    pub fn create(path: &Path, header: &FieldHeader, octree: &Octree) -> Result<FieldWriter> {
        Self::create_for(path, header, octree, |_| true)
    }

    /// As `create`, with only the nodes `wanted` accepts in the table.
    pub fn create_for(
        path: &Path,
        header: &FieldHeader,
        octree: &Octree,
        wanted: impl Fn(&str) -> bool,
    ) -> Result<FieldWriter> {
        let mut nodes = walk(octree, |id| octree.cache_node_points(id))?;
        nodes.retain(|(name, _)| wanted(name));
        let temp = temp_path(path);
        let json = serde_json::to_vec(header).map_err(|e| invalid(&e.to_string()))?;
        let table_len: usize = nodes.iter().map(|(n, _)| 2 + n.len() + 8 + 4).sum();
        let mut offset = (8 + 4 + json.len() + 4 + table_len) as u64;
        let mut head = Vec::with_capacity(offset as usize);
        head.extend_from_slice(MAGIC);
        head.extend_from_slice(&(json.len() as u32).to_le_bytes());
        head.extend_from_slice(&json);
        head.extend_from_slice(&(nodes.len() as u32).to_le_bytes());
        let mut table = HashMap::new();
        for (name, count) in &nodes {
            let len = u16::try_from(name.len()).map_err(|_| invalid("node name too long"))?;
            head.extend_from_slice(&len.to_le_bytes());
            head.extend_from_slice(name.as_bytes());
            head.extend_from_slice(&offset.to_le_bytes());
            head.extend_from_slice(&count.to_le_bytes());
            table.insert(name.clone(), (offset, *count));
            offset += u64::from(*count) * 4;
        }
        let mut file = File::create(&temp)?;
        // From here the writer owns the temp file; Drop removes it on any error.
        let mut writer = FieldWriter {
            file: None,
            temp,
            path: path.to_owned(),
            nodes: table,
            mask: octree.mask().cloned(),
        };
        file.write_all(&head)?;
        let nan = f32::NAN.to_le_bytes();
        let mut left = (offset - head.len() as u64) / 4;
        let chunk: Vec<u8> = nan.iter().copied().cycle().take(FILL_CHUNK * 4).collect();
        while left > 0 {
            let n = left.min(FILL_CHUNK as u64) as usize;
            file.write_all(&chunk[..n * 4])?;
            left -= n as u64;
        }
        writer.file = Some(file);
        Ok(writer)
    }

    /// Writes `values` at points `start..start + values.len()` of `node`, in the
    /// numbering of the octree given to `create`; `Error::Invalid` for an unknown node or a range past its count.
    pub fn write(&mut self, node: &str, start: u32, values: &[f32]) -> Result<()> {
        let &(offset, count) = self
            .nodes
            .get(node)
            .ok_or_else(|| invalid(&format!("unknown node {node}")))?;
        let past = || invalid(&format!("range past the end of node {node}"));
        let Some(mask) = &self.mask else {
            if u64::from(start) + values.len() as u64 > u64::from(count) {
                return Err(past());
            }
            return self.write_at(offset + u64::from(start) * 4, values);
        };
        let at: Vec<u32> = mask.get(node).map_or_else(Vec::new, |members| {
            let members = members.iter().skip(start as usize);
            members.take(values.len()).collect()
        });
        if at.len() != values.len() {
            return Err(past());
        }
        let mut done = 0;
        for run in at.chunk_by(|a, b| a + 1 == *b) {
            self.write_at(
                offset + u64::from(run[0]) * 4,
                &values[done..done + run.len()],
            )?;
            done += run.len();
        }
        Ok(())
    }

    fn write_at(&mut self, offset: u64, values: &[f32]) -> Result<()> {
        let bytes: Vec<u8> = values.iter().flat_map(|v| v.to_le_bytes()).collect();
        let file = self.file.as_mut().expect("file open until finish");
        file.seek(SeekFrom::Start(offset))?;
        file.write_all(&bytes)?;
        Ok(())
    }

    /// Flushes, syncs and renames over `path`.
    pub fn finish(mut self) -> Result<()> {
        let file = self.file.take().expect("file open until finish");
        file.sync_all()?;
        drop(file);
        fs::rename(&self.temp, &self.path)?;
        self.temp = PathBuf::new(); // renamed: nothing for Drop to remove
        Ok(())
    }
}

impl Drop for FieldWriter {
    fn drop(&mut self) {
        if !self.temp.as_os_str().is_empty() {
            self.file = None;
            let _ = fs::remove_file(&self.temp);
        }
    }
}

#[derive(Debug)]
pub struct FieldFile {
    path: PathBuf,
    header: FieldHeader,
    nodes: HashMap<String, (u64, u32)>,
}

fn read_u32(r: &mut impl Read) -> Result<u32> {
    let mut b = [0; 4];
    r.read_exact(&mut b)?;
    Ok(u32::from_le_bytes(b))
}

impl FieldFile {
    pub fn open(path: &Path) -> Result<FieldFile> {
        let mut r = std::io::BufReader::new(File::open(path)?);
        let mut magic = [0; 8];
        r.read_exact(&mut magic)?;
        if &magic != MAGIC {
            return Err(invalid("bad magic"));
        }
        let mut json = vec![0; read_u32(&mut r)? as usize];
        r.read_exact(&mut json)?;
        let header = serde_json::from_slice(&json).map_err(|e| invalid(&e.to_string()))?;
        let mut nodes = HashMap::new();
        for _ in 0..read_u32(&mut r)? {
            let mut len = [0; 2];
            r.read_exact(&mut len)?;
            let mut name = vec![0; u16::from_le_bytes(len) as usize];
            r.read_exact(&mut name)?;
            let mut offset = [0; 8];
            r.read_exact(&mut offset)?;
            let count = read_u32(&mut r)?;
            let name = String::from_utf8(name).map_err(|_| invalid("node name not UTF-8"))?;
            nodes.insert(name, (u64::from_le_bytes(offset), count));
        }
        Ok(FieldFile {
            path: path.to_owned(),
            header,
            nodes,
        })
    }

    pub fn header(&self) -> &FieldHeader {
        &self.header
    }

    /// One open + seek + read; `None` for a node the table lacks.
    pub fn values(&self, node: &str) -> Result<Option<Vec<f32>>> {
        let Some(&(offset, count)) = self.nodes.get(node) else {
            return Ok(None);
        };
        let mut file = File::open(&self.path)?;
        file.seek(SeekFrom::Start(offset))?;
        let mut bytes = vec![0; count as usize * 4];
        file.read_exact(&mut bytes)?;
        Ok(Some(
            bytes
                .chunks_exact(4)
                .map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]))
                .collect(),
        ))
    }
}

/// (name, point count) of every node with points, in export order.
pub fn field_nodes(octree: &Octree) -> Result<Vec<(String, u32)>> {
    walk(octree, |id| octree.node(id).num_points)
}

fn walk(octree: &Octree, points: impl Fn(NodeId) -> u32) -> Result<Vec<(String, u32)>> {
    let mut out = Vec::new();
    let mut stack = vec![octree.root()];
    while let Some(id) = stack.pop() {
        stack.extend(octree.try_children(id)?.into_iter().rev());
        let count = points(id);
        if count > 0 {
            out.push((octree.node_name(id), count));
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn header() -> FieldHeader {
        FieldHeader {
            name: "C2C".into(),
            unit: "m".into(),
        }
    }

    /// A one-node cache of three points.
    fn cache(dir: &Path) -> Octree {
        let ply = "ply\nformat ascii 1.0\nelement vertex 3\nproperty double x\n\
                   property double y\nproperty double z\nend_header\n0 0 0\n1 0 0\n2 0 0\n";
        std::fs::write(dir.join("a.ply"), ply).unwrap();
        let options = crate::ConvertOptions {
            inputs: vec![dir.join("a.ply")],
            output: dir.join("a.octree"),
            spacing: None,
            memory_budget: None,
            threads: Some(1),
            force: false,
            normals: Default::default(),
        };
        crate::convert(&options, &|_| {}, &Default::default()).unwrap();
        Octree::open(&options.output).unwrap()
    }

    #[test]
    fn round_trip_keeps_nan() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.field");
        let mut w = FieldWriter::create(&path, &header(), &cache(dir.path())).unwrap();
        w.write("r", 0, &[1.5, f32::NAN]).unwrap();
        w.write("r", 2, &[-0.0]).unwrap();
        w.finish().unwrap();
        let f = FieldFile::open(&path).unwrap();
        assert_eq!(f.header(), &header());
        let bits: Vec<u32> = f
            .values("r")
            .unwrap()
            .unwrap()
            .iter()
            .map(|v| v.to_bits())
            .collect();
        assert_eq!(bits, [1.5f32, f32::NAN, -0.0].map(f32::to_bits));
        assert_eq!(f.values("x").unwrap(), None);
        assert!(!temp_path(&path).exists());
    }

    #[test]
    fn write_rejects_unknown_node_and_overflow() {
        let dir = tempfile::tempdir().unwrap();
        let mut w = FieldWriter::create(&dir.path().join("a.field"), &header(), &cache(dir.path()))
            .unwrap();
        assert!(matches!(w.write("x", 0, &[1.0]), Err(Error::Invalid(_))));
        assert!(matches!(
            w.write("r", 2, &[1.0, 2.0]),
            Err(Error::Invalid(_))
        ));
    }

    #[test]
    fn dropped_writer_leaves_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.field");
        drop(FieldWriter::create(&path, &header(), &cache(dir.path())).unwrap());
        assert!(!path.exists() && !temp_path(&path).exists());
    }

    #[test]
    fn open_rejects_a_bad_magic() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.field");
        fs::write(&path, b"NOTAFILE").unwrap();
        assert!(FieldFile::open(&path).is_err());
    }
}
