//! The octree handle: metadata, a lazily expanded node table, and a memory map
//! of `octree.bin`.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, RwLock};

use memmap2::Mmap;

use crate::edits::{Members, NodeMembers};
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
/// bit of `node.child_mask` is the node at `first_child + k`. Under a mask
/// `node.num_points` is the kept count and `raw_points` the cache's.
#[derive(Debug, Clone, Copy)]
struct NodeSlot {
    node: Node,
    first_child: u32,
    raw_points: u32,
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
    /// Cache record indices that exist for this handle; `None` keeps all.
    mask: Option<Arc<Members>>,
    /// `metadata.json`'s point total, before a mask recomputes it.
    cache_points: u64,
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
    mask: Option<&Members>,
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
    let expected = nodes[start];
    if expected.node.parent.is_some() && root.num_points != expected.raw_points {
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
    // Names parallel to `order`, only needed to look up the mask.
    let mut names = mask.map(|_| vec![slot_name(nodes, start)]);

    let mut i = 0usize;
    while i < order.len() {
        let record = records[i];
        let index = order[i];

        {
            let slot = &mut nodes[index];
            slot.node.node_type = record.node_type;
            slot.node.child_mask = record.child_mask;
            slot.raw_points = record.num_points;
            slot.node.num_points = match (mask, &names) {
                (Some(mask), Some(names)) => kept_points(mask, &names[i]),
                _ => record.num_points,
            };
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
                if let Some(names) = names.as_mut() {
                    let name = format!("{}{child_index}", names[i]);
                    names.push(name);
                }
                order.push(nodes.len());
                nodes.push(NodeSlot {
                    node: child,
                    first_child: 0,
                    raw_points: 0,
                });
            }
        }
        i += 1;
    }
    Ok(())
}

fn kept_points(mask: &Members, name: &str) -> u32 {
    mask.entry(name).map_or(0, |entry| entry.count)
}

/// `"r"`, `"r0"`, `"r07"`: walks the parent chain.
fn slot_name(nodes: &[NodeSlot], index: usize) -> String {
    let mut digits = Vec::new();
    let mut current = index;
    while let Some(parent) = nodes[current].node.parent {
        digits.push(nodes[current].node.child_index);
        current = parent.0 as usize;
    }
    let mut name = String::with_capacity(digits.len() + 1);
    name.push('r');
    for &digit in digits.iter().rev() {
        name.push((b'0' + digit) as char);
    }
    name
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
            raw_points: 0,
        }];
        expand_chunk(&mut nodes, 0, &records, &hierarchy_path, None)?;
        let cache_points = metadata.points;

        Ok(Octree {
            dir: dir.to_path_buf(),
            metadata,
            layout,
            quantizer,
            hierarchy: Mutex::new(hierarchy_file),
            nodes: RwLock::new(nodes),
            data,
            mask: None,
            cache_points,
        })
    }

    pub fn metadata(&self) -> &Metadata {
        &self.metadata
    }

    /// The octree folder this was opened from.
    pub fn dir(&self) -> &Path {
        &self.dir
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
        slot_name(&self.nodes.read().unwrap(), id.0 as usize)
    }

    fn slot(&self, id: NodeId) -> NodeSlot {
        self.nodes.read().unwrap()[id.0 as usize]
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
            expand_chunk(
                &mut nodes,
                id.0 as usize,
                &records,
                &hierarchy_path,
                self.mask.as_deref(),
            )?;
        }
        Ok(())
    }

    /// Checked against the cache's own point count, whatever a mask keeps.
    fn node_byte_range(&self, slot: NodeSlot) -> crate::Result<Range<usize>> {
        let node = slot.node;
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
        let expected_byte_size = usize::try_from(slot.raw_points)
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
                    node.id.0, node.byte_size, slot.raw_points, self.layout.record_size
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
            let (slot, children) = {
                let nodes = self.nodes.read().unwrap();
                let slot = nodes[id.0 as usize];
                let children = (0..slot.node.child_mask.count_ones() as usize)
                    .map(|offset| NodeId(slot.first_child + offset as u32))
                    .collect::<Vec<_>>();
                (slot, children)
            };
            self.node_byte_range(slot)?;
            points =
                points
                    .checked_add(slot.raw_points as u64)
                    .ok_or_else(|| crate::Error::Format {
                        path: self.dir.join("metadata.json"),
                        detail: "hierarchy point count overflows u64".to_string(),
                    })?;
            stack.extend(children);
        }
        if points != self.cache_points {
            return Err(crate::Error::Format {
                path: self.dir.join("metadata.json"),
                detail: format!(
                    "hierarchy contains {points} points but metadata records {}",
                    self.cache_points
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
        let slot = self.slot(id);
        let range = self.node_byte_range(slot)?;
        if range.is_empty() || slot.node.num_points == 0 {
            return Ok(NodeData::default());
        }
        let records = &self.data[range];
        let Some(members) = self.members(id) else {
            return Ok(NodeData::decode(records, &self.layout, &self.quantizer));
        };
        let size = self.layout.record_size;
        let kept: Vec<u8> = members
            .iter()
            .flat_map(|index| &records[index as usize * size..][..size])
            .copied()
            .collect();
        Ok(NodeData::decode(&kept, &self.layout, &self.quantizer))
    }

    /// The stored integers of this node's records, in record order.
    pub fn read_positions(&self, id: NodeId) -> crate::Result<Vec<[i32; 3]>> {
        self.ensure_expanded(id)?;
        let slot = self.slot(id);
        let range = self.node_byte_range(slot)?;
        let size = self.layout.record_size;
        if range.is_empty() || size == 0 || slot.node.num_points == 0 {
            return Ok(Vec::new());
        }
        let records = &self.data[range];
        Ok(match self.members(id) {
            Some(members) => members
                .iter()
                .map(|index| self.layout.position_of(&records[index as usize * size..]))
                .collect(),
            None => records
                .chunks_exact(size)
                .map(|record| self.layout.position_of(record))
                .collect(),
        })
    }

    /// This node's kept cache indices, or `None` without a mask.
    fn members(&self, id: NodeId) -> Option<NodeMembers<'_>> {
        self.mask.as_ref()?.get(&self.node_name(id))
    }

    /// The cache's own point count of the node, whatever a mask keeps.
    pub(crate) fn cache_node_points(&self, id: NodeId) -> u32 {
        self.slot(id).raw_points
    }

    pub fn mask(&self) -> Option<&Arc<Members>> {
        self.mask.as_ref()
    }

    /// Per-point values of node `node` in cache numbering, reduced to the
    /// kept points when `values.len()` is the cache's count; other lengths
    /// are returned unchanged.
    pub fn compact(&self, node: &str, values: Vec<f32>) -> Vec<f32> {
        let Some(mask) = &self.mask else {
            return values;
        };
        match self.find(node) {
            Ok(Some(slot)) if values.len() == slot.raw_points as usize => {
                mask.get(node).map_or_else(Vec::new, |members| {
                    members.iter().map(|index| values[index as usize]).collect()
                })
            }
            _ => values,
        }
    }

    /// Hides every point outside `mask` (cache record indices per node name):
    /// node counts, reads and the metadata's point count, position range and
    /// class histogram then cover the kept points only. Nothing changes on error.
    pub fn apply_mask(&mut self, mask: Arc<Members>) -> crate::Result<()> {
        let path = self.dir.join("hierarchy.bin");
        let error = |detail: String| crate::Error::Format {
            path: path.clone(),
            detail,
        };
        let size = self.layout.record_size;
        let mut points = 0u64;
        let (mut min, mut max) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
        let mut histogram = vec![0i64; 256];
        for (name, entry) in mask.entries() {
            let slot = self
                .find(name)?
                .ok_or_else(|| error(format!("masked node {name} is not in the cache")))?;
            if slot.raw_points != entry.points {
                return Err(error(format!(
                    "masked node {name} has {} points, the cache has {}",
                    entry.points, slot.raw_points
                )));
            }
            let records = &self.data[self.node_byte_range(slot)?];
            let mut count = 0u32;
            for index in entry.stored.borrow().iter() {
                let start = index as usize * size;
                let record = records
                    .get(start..start + size)
                    .ok_or_else(|| error(format!("masked node {name} has no point {index}")))?;
                let position = self
                    .quantizer
                    .dequantize_global(self.layout.position_of(record));
                for axis in 0..3 {
                    min[axis] = min[axis].min(position[axis]);
                    max[axis] = max[axis].max(position[axis]);
                }
                if let Some(offset) = self.layout.classification {
                    histogram[record[offset] as usize] += 1;
                }
                count += 1;
            }
            if count != entry.count {
                return Err(error(format!(
                    "masked node {name} lists {count} points but records {}",
                    entry.count
                )));
            }
            points += u64::from(count);
        }

        // Parents precede their children, so names build in one pass.
        let nodes = self.nodes.get_mut().unwrap();
        let mut names: Vec<String> = Vec::with_capacity(nodes.len());
        for slot in nodes.iter_mut() {
            let name = match slot.node.parent {
                Some(parent) => format!("{}{}", names[parent.0 as usize], slot.node.child_index),
                None => "r".to_string(),
            };
            slot.node.num_points = kept_points(&mask, &name);
            names.push(name);
        }

        self.metadata.points = points;
        for attribute in &mut self.metadata.attributes {
            match attribute.name.as_str() {
                "position" if points > 0 => {
                    attribute.min = min.to_vec();
                    attribute.max = max.to_vec();
                }
                "classification" => attribute.histogram = histogram.clone(),
                _ => {}
            }
        }
        self.mask = Some(mask);
        Ok(())
    }

    /// The slot of node `name`, expanding chunks along the way; `None` when
    /// the hierarchy has no such node.
    fn find(&self, name: &str) -> crate::Result<Option<NodeSlot>> {
        let Some(digits) = name.strip_prefix('r') else {
            return Ok(None);
        };
        let mut id = self.root();
        for digit in digits.bytes() {
            if !(b'0'..=b'7').contains(&digit) {
                return Ok(None);
            }
            let child = digit - b'0';
            self.ensure_expanded(id)?;
            let slot = self.slot(id);
            if slot.node.child_mask & (1 << child) == 0 {
                return Ok(None);
            }
            let rank = (slot.node.child_mask & ((1 << child) - 1)).count_ones();
            id = NodeId(slot.first_child + rank);
        }
        self.ensure_expanded(id)?;
        Ok(Some(self.slot(id)))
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
