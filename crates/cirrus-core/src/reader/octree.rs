//! The octree handle: metadata, a lazily expanded node table, and a memory map
//! of `octree.bin`.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, RwLock};

use memmap2::Mmap;

use crate::format::hierarchy::{decode_chunk, NodeRecord, NODE_RECORD_SIZE};
use crate::format::layout::RecordLayout;
use crate::format::metadata::{Metadata, Quantizer};
use crate::format::node::{Aabb, Node, NodeId, NodeType};
use crate::reader::node_data::NodeData;

/// Result of visiting a node during `Octree::traverse`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Descend {
    Yes,
    No,
}

/// One entry of the node table. Children of a node are contiguous: the k-th set
/// bit of `node.child_mask` is the node at `first_child + k`.
#[derive(Debug, Clone, Copy)]
struct NodeSlot {
    node: Node,
    first_child: u32,
}

#[derive(Debug)]
pub struct Octree {
    dir: PathBuf,
    metadata: Metadata,
    layout: RecordLayout,
    quantizer: Quantizer,
    hierarchy: Mutex<File>,
    nodes: RwLock<Vec<NodeSlot>>,
    data: Mmap,
}

/// Compile-time proof that one handle can be shared by renderer and rayon threads.
const _: fn() = || {
    fn assert_send_sync<T: Send + Sync>() {}
    assert_send_sync::<Octree>();
};

/// Applies a decoded hierarchy chunk to the node table, starting at `start`
/// (the chunk root, already present in `nodes`). Record 0 applies to the chunk
/// root itself; children are appended breadth-first, exactly like Potree's
/// `parseHierarchy`, so record `i` always describes the `i`-th appended node.
fn expand_chunk(
    nodes: &mut Vec<NodeSlot>,
    start: usize,
    records: &[NodeRecord],
    path: &Path,
) -> crate::Result<()> {
    let root = records.first().ok_or_else(|| crate::Error::Format {
        path: path.to_path_buf(),
        detail: "hierarchy chunk has no root record".to_string(),
    })?;
    if root.node_type == NodeType::Proxy {
        return Err(crate::Error::Format {
            path: path.to_path_buf(),
            detail: "hierarchy chunk root must not be a proxy".to_string(),
        });
    }
    let expected = nodes[start].node;
    if expected.parent.is_some() && root.num_points != expected.num_points {
        return Err(crate::Error::Format {
            path: path.to_path_buf(),
            detail: "hierarchy chunk root point count does not match its proxy".to_string(),
        });
    }
    let mut pending = 1usize;
    for record in records {
        if pending == 0 {
            return Err(crate::Error::Format {
                path: path.to_path_buf(),
                detail: "hierarchy chunk has more records than its BFS shape".to_string(),
            });
        }
        pending -= 1;
        if record.node_type != NodeType::Proxy {
            pending = pending
                .checked_add(record.child_mask.count_ones() as usize)
                .ok_or_else(|| crate::Error::Format {
                    path: path.to_path_buf(),
                    detail: "hierarchy chunk BFS shape overflows".to_string(),
                })?;
        }
    }
    if pending != 0 {
        return Err(crate::Error::Format {
            path: path.to_path_buf(),
            detail: "hierarchy chunk has fewer records than its BFS shape".to_string(),
        });
    }

    let mut order: Vec<usize> = Vec::with_capacity(records.len());
    order.push(start);

    let mut i = 0usize;
    while i < order.len() {
        let record = records[i];
        let index = order[i];

        {
            let slot = &mut nodes[index];
            slot.node.node_type = record.node_type;
            slot.node.child_mask = record.child_mask;
            slot.node.num_points = record.num_points;
            slot.node.byte_offset = record.byte_offset;
            slot.node.byte_size = record.byte_size;
        }

        // A proxy's children live in its own chunk; do not create them here.
        if record.node_type != NodeType::Proxy && record.child_mask != 0 {
            let parent = nodes[index].node;
            nodes[index].first_child = nodes.len() as u32;
            for child_index in 0..8u8 {
                if record.child_mask & (1 << child_index) == 0 {
                    continue;
                }
                let child = Node {
                    id: NodeId(nodes.len() as u32),
                    parent: Some(parent.id),
                    level: parent.level + 1,
                    child_index,
                    bbox: parent.bbox.child(child_index),
                    num_points: 0,
                    child_mask: 0,
                    node_type: NodeType::Proxy,
                    byte_offset: 0,
                    byte_size: 0,
                };
                order.push(nodes.len());
                nodes.push(NodeSlot {
                    node: child,
                    first_child: 0,
                });
            }
        }
        i += 1;
    }
    Ok(())
}

fn hierarchy_chunk_range(
    path: &Path,
    file_len: u64,
    byte_offset: u64,
    byte_size: u64,
) -> crate::Result<(u64, usize)> {
    if byte_size == 0 || byte_size % NODE_RECORD_SIZE as u64 != 0 {
        return Err(crate::Error::Format {
            path: path.to_path_buf(),
            detail: format!(
                "hierarchy chunk at {byte_offset} with size {byte_size} is not a positive multiple of {NODE_RECORD_SIZE}"
            ),
        });
    }
    let end = byte_offset
        .checked_add(byte_size)
        .ok_or_else(|| crate::Error::Format {
            path: path.to_path_buf(),
            detail: format!("hierarchy chunk range at {byte_offset} overflows"),
        })?;
    if end > file_len {
        return Err(crate::Error::Format {
            path: path.to_path_buf(),
            detail: format!(
                "hierarchy chunk range {byte_offset}..{end} exceeds the file length {file_len}"
            ),
        });
    }
    let byte_size = usize::try_from(byte_size).map_err(|_| crate::Error::Format {
        path: path.to_path_buf(),
        detail: "hierarchy chunk size does not fit this platform".to_string(),
    })?;
    Ok((byte_offset, byte_size))
}

impl Octree {
    /// Reads `metadata.json` and the first hierarchy chunk, and memory-maps `octree.bin`.
    pub fn open(dir: &Path) -> crate::Result<Self> {
        let metadata_path = dir.join("metadata.json");
        let metadata = Metadata::read(&metadata_path)?;
        if metadata.version != "2.0" {
            return Err(crate::Error::Format {
                path: metadata_path,
                detail: format!("unsupported Potree version {:?}", metadata.version),
            });
        }
        if metadata.encoding != "DEFAULT" {
            return Err(crate::Error::Format {
                path: metadata_path,
                detail: format!("unsupported Potree encoding {:?}", metadata.encoding),
            });
        }
        let layout = RecordLayout::from_attributes(&metadata.attributes)?;
        let quantizer = Quantizer::from_metadata(&metadata);

        let hierarchy_path = dir.join("hierarchy.bin");
        let mut hierarchy_file = File::open(&hierarchy_path)?;
        let (_, first_chunk_size) = hierarchy_chunk_range(
            &hierarchy_path,
            hierarchy_file.metadata()?.len(),
            0,
            metadata.hierarchy.first_chunk_size,
        )?;
        let mut buffer = vec![0u8; first_chunk_size];
        hierarchy_file.read_exact(&mut buffer)?;
        let records = decode_chunk(&buffer)?;

        let data_file = File::open(dir.join("octree.bin"))?;
        // Safety: the mapping is read-only and the file is not modified while open.
        let data = unsafe { Mmap::map(&data_file)? };

        let root = Node {
            id: NodeId(0),
            parent: None,
            level: 0,
            child_index: 0,
            bbox: Aabb::new(metadata.bounding_box.min, metadata.bounding_box.max),
            num_points: 0,
            child_mask: 0,
            node_type: NodeType::Proxy,
            byte_offset: 0,
            byte_size: 0,
        };
        let mut nodes = vec![NodeSlot {
            node: root,
            first_child: 0,
        }];
        expand_chunk(&mut nodes, 0, &records, &hierarchy_path)?;

        Ok(Octree {
            dir: dir.to_path_buf(),
            metadata,
            layout,
            quantizer,
            hierarchy: Mutex::new(hierarchy_file),
            nodes: RwLock::new(nodes),
            data,
        })
    }

    pub fn metadata(&self) -> &Metadata {
        &self.metadata
    }

    pub fn layout(&self) -> &RecordLayout {
        &self.layout
    }

    pub fn quantizer(&self) -> &Quantizer {
        &self.quantizer
    }

    pub fn root(&self) -> NodeId {
        NodeId(0)
    }

    pub fn node(&self, id: NodeId) -> Node {
        self.nodes.read().unwrap()[id.0 as usize].node
    }

    /// `"r"`, `"r0"`, `"r07"` — walks the parent chain.
    pub fn node_name(&self, id: NodeId) -> String {
        let nodes = self.nodes.read().unwrap();
        let mut digits = Vec::new();
        let mut current = id;
        while let Some(parent) = nodes[current.0 as usize].node.parent {
            digits.push(nodes[current.0 as usize].node.child_index);
            current = parent;
        }
        let mut name = String::with_capacity(digits.len() + 1);
        name.push('r');
        for &digit in digits.iter().rev() {
            name.push((b'0' + digit) as char);
        }
        name
    }

    pub fn node_count_loaded(&self) -> usize {
        self.nodes.read().unwrap().len()
    }

    /// Reads and applies this node's hierarchy chunk if it is still a proxy.
    fn ensure_expanded(&self, id: NodeId) -> crate::Result<()> {
        let (byte_offset, byte_size) = {
            let nodes = self.nodes.read().unwrap();
            let node = nodes[id.0 as usize].node;
            if node.node_type != NodeType::Proxy {
                return Ok(());
            }
            (node.byte_offset, node.byte_size)
        };

        if byte_offset < 0 || byte_size < 0 {
            return Err(crate::Error::Format {
                path: self.dir.join("hierarchy.bin"),
                detail: format!("proxy chunk at {byte_offset} has a negative byte range"),
            });
        }

        let hierarchy_path = self.dir.join("hierarchy.bin");
        {
            let mut file = self.hierarchy.lock().unwrap();
            let (start, byte_size) = hierarchy_chunk_range(
                &hierarchy_path,
                file.metadata()?.len(),
                byte_offset as u64,
                byte_size as u64,
            )?;
            let mut buffer = vec![0u8; byte_size];
            file.seek(SeekFrom::Start(start))?;
            file.read_exact(&mut buffer)?;
            let records = decode_chunk(&buffer)?;

            let mut nodes = self.nodes.write().unwrap();
            // Another thread may have expanded this node while we were reading.
            if nodes[id.0 as usize].node.node_type != NodeType::Proxy {
                return Ok(());
            }
            expand_chunk(&mut nodes, id.0 as usize, &records, &hierarchy_path)?;
        }
        Ok(())
    }

    fn node_byte_range(&self, node: Node) -> crate::Result<Range<usize>> {
        let path = self.dir.join("octree.bin");
        if node.byte_offset < 0 || node.byte_size < 0 {
            return Err(crate::Error::Format {
                path,
                detail: format!(
                    "node {} has a negative byte range ({}, {})",
                    node.id.0, node.byte_offset, node.byte_size
                ),
            });
        }
        let start = usize::try_from(node.byte_offset).map_err(|_| crate::Error::Format {
            path: path.clone(),
            detail: format!("node {} byte offset does not fit this platform", node.id.0),
        })?;
        let byte_size = usize::try_from(node.byte_size).map_err(|_| crate::Error::Format {
            path: path.clone(),
            detail: format!("node {} byte size does not fit this platform", node.id.0),
        })?;
        let expected_byte_size = usize::try_from(node.num_points)
            .map_err(|_| crate::Error::Format {
                path: path.clone(),
                detail: format!("node {} point count does not fit this platform", node.id.0),
            })?
            .checked_mul(self.layout.record_size)
            .ok_or_else(|| crate::Error::Format {
                path: path.clone(),
                detail: format!("node {} point range overflows", node.id.0),
            })?;
        if byte_size != expected_byte_size {
            return Err(crate::Error::Format {
                path: path.clone(),
                detail: format!(
                    "node {} byte_size {} does not match {} points with record size {}",
                    node.id.0, node.byte_size, node.num_points, self.layout.record_size
                ),
            });
        }
        if start % self.layout.record_size != 0 {
            return Err(crate::Error::Format {
                path: path.clone(),
                detail: format!(
                    "node {} byte offset {} is not aligned to record size {}",
                    node.id.0, node.byte_offset, self.layout.record_size
                ),
            });
        }
        let end = start
            .checked_add(byte_size)
            .ok_or_else(|| crate::Error::Format {
                path: path.clone(),
                detail: format!("node {} byte range overflows", node.id.0),
            })?;
        if end > self.data.len() {
            return Err(crate::Error::Format {
                path,
                detail: format!(
                    "node {} range {start}..{end} exceeds the file length {}",
                    node.id.0,
                    self.data.len()
                ),
            });
        }
        Ok(start..end)
    }

    /// Validates every hierarchy chunk and node byte range without decoding points.
    pub(crate) fn validate_storage(&self) -> crate::Result<()> {
        let mut stack = vec![self.root()];
        let mut proxy_ranges = std::collections::HashSet::new();
        let mut points = 0u64;
        while let Some(id) = stack.pop() {
            let proxy_range = {
                let nodes = self.nodes.read().unwrap();
                let node = nodes[id.0 as usize].node;
                (node.parent.is_some() && node.node_type == NodeType::Proxy)
                    .then_some((node.byte_offset, node.byte_size))
            };
            if let Some(range) = proxy_range {
                if !proxy_ranges.insert(range) {
                    return Err(crate::Error::Format {
                        path: self.dir.join("hierarchy.bin"),
                        detail: format!(
                            "repeated hierarchy proxy range ({}, {})",
                            range.0, range.1
                        ),
                    });
                }
            }
            self.ensure_expanded(id)?;
            let (node, children) = {
                let nodes = self.nodes.read().unwrap();
                let slot = nodes[id.0 as usize];
                let children = (0..slot.node.child_mask.count_ones() as usize)
                    .map(|offset| NodeId(slot.first_child + offset as u32))
                    .collect::<Vec<_>>();
                (slot.node, children)
            };
            self.node_byte_range(node)?;
            points =
                points
                    .checked_add(node.num_points as u64)
                    .ok_or_else(|| crate::Error::Format {
                        path: self.dir.join("metadata.json"),
                        detail: "hierarchy point count overflows u64".to_string(),
                    })?;
            stack.extend(children);
        }
        if points != self.metadata.points {
            return Err(crate::Error::Format {
                path: self.dir.join("metadata.json"),
                detail: format!(
                    "hierarchy contains {points} points but metadata records {}",
                    self.metadata.points
                ),
            });
        }
        Ok(())
    }

    /// Children in child-index order, expanding this node's hierarchy chunk on demand.
    pub fn try_children(&self, id: NodeId) -> crate::Result<Vec<NodeId>> {
        self.ensure_expanded(id)?;
        let (child_mask, first_child) = {
            let nodes = self.nodes.read().unwrap();
            let slot = nodes[id.0 as usize];
            (slot.node.child_mask, slot.first_child)
        };
        Ok((0..8u8)
            .filter(move |i| child_mask & (1 << i) != 0)
            .enumerate()
            .map(move |(k, _)| NodeId(first_child + k as u32))
            .collect())
    }

    /// Legacy infallible access. Expansion failures are logged and yield no children.
    pub fn children(&self, id: NodeId) -> impl Iterator<Item = NodeId> {
        self.try_children(id)
            .unwrap_or_else(|e| {
                log::warn!("cannot expand hierarchy chunk of node {}: {e}", id.0);
                Vec::new()
            })
            .into_iter()
    }

    /// Slices this node's records out of the memory map and deinterleaves them.
    pub fn read_node(&self, id: NodeId) -> crate::Result<NodeData> {
        self.ensure_expanded(id)?;
        let node = self.node(id);
        let range = self.node_byte_range(node)?;
        if range.is_empty() {
            return Ok(NodeData::default());
        }

        Ok(NodeData::decode(
            &self.data[range],
            &self.layout,
            &self.quantizer,
        ))
    }

    /// The stored integers of this node's records, in record order.
    pub fn read_positions(&self, id: NodeId) -> crate::Result<Vec<[i32; 3]>> {
        self.ensure_expanded(id)?;
        let node = self.node(id);
        let range = self.node_byte_range(node)?;
        if range.is_empty() || self.layout.record_size == 0 {
            return Ok(Vec::new());
        }
        Ok(self.data[range]
            .chunks_exact(self.layout.record_size)
            .map(|record| self.layout.position_of(record))
            .collect())
    }

    /// Depth-first, pre-order, children in index order. Returning `Descend::No`
    /// skips the visited node's subtree.
    pub fn traverse(&self, mut visit: impl FnMut(&Node) -> Descend) {
        let mut stack = vec![self.root()];
        while let Some(id) = stack.pop() {
            let node = self.node(id);
            if visit(&node) == Descend::Yes {
                let children: Vec<NodeId> = self.children(id).collect();
                for child in children.into_iter().rev() {
                    stack.push(child);
                }
            }
        }
    }
}
