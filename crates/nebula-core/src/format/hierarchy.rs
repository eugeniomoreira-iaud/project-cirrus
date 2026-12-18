//! `hierarchy.bin`: 22-byte little-endian node records, grouped into chunks of
//! `stepSize` levels and linked by type-2 proxy records.

use std::collections::VecDeque;
use std::path::PathBuf;

pub use super::node::NodeType;

pub const NODE_RECORD_SIZE: usize = 22;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NodeRecord {
    pub node_type: NodeType,
    pub child_mask: u8,
    pub num_points: u32,
    /// Into `octree.bin`, or into `hierarchy.bin` for a proxy.
    pub byte_offset: i64,
    pub byte_size: i64,
}

impl NodeRecord {
    pub fn encode(&self) -> [u8; NODE_RECORD_SIZE] {
        let mut out = [0u8; NODE_RECORD_SIZE];
        out[0] = self.node_type as u8;
        out[1] = self.child_mask;
        out[2..6].copy_from_slice(&self.num_points.to_le_bytes());
        out[6..14].copy_from_slice(&self.byte_offset.to_le_bytes());
        out[14..22].copy_from_slice(&self.byte_size.to_le_bytes());
        out
    }

    /// `Error::Format` if the type byte is greater than 2.
    pub fn decode(bytes: &[u8; NODE_RECORD_SIZE]) -> crate::Result<Self> {
        let node_type = match bytes[0] {
            0 => NodeType::Normal,
            1 => NodeType::Leaf,
            2 => NodeType::Proxy,
            other => {
                return Err(crate::Error::Format {
                    path: PathBuf::from("hierarchy.bin"),
                    detail: format!("unknown node type {other}"),
                })
            }
        };
        Ok(NodeRecord {
            node_type,
            child_mask: bytes[1],
            num_points: u32::from_le_bytes(bytes[2..6].try_into().unwrap()),
            byte_offset: i64::from_le_bytes(bytes[6..14].try_into().unwrap()),
            byte_size: i64::from_le_bytes(bytes[14..22].try_into().unwrap()),
        })
    }
}

/// Splits a chunk buffer into records. `Error::Format` if the length is not a
/// multiple of `NODE_RECORD_SIZE`.
pub fn decode_chunk(bytes: &[u8]) -> crate::Result<Vec<NodeRecord>> {
    if bytes.len() % NODE_RECORD_SIZE != 0 {
        return Err(crate::Error::Format {
            path: PathBuf::from("hierarchy.bin"),
            detail: format!(
                "chunk length {} is not a multiple of {NODE_RECORD_SIZE}",
                bytes.len()
            ),
        });
    }
    let mut out = Vec::with_capacity(bytes.len() / NODE_RECORD_SIZE);
    for record in bytes.chunks_exact(NODE_RECORD_SIZE) {
        let array: &[u8; NODE_RECORD_SIZE] = record.try_into().unwrap();
        out.push(NodeRecord::decode(array)?);
    }
    Ok(out)
}

/// Converter-side in-memory tree used to emit `hierarchy.bin`.
#[derive(Debug, Clone, Default)]
pub struct TreeNode {
    pub num_points: u32,
    pub byte_offset: i64,
    pub byte_size: i64,
    pub children: [Option<Box<TreeNode>>; 8],
}

impl TreeNode {
    pub fn child_mask(&self) -> u8 {
        let mut mask = 0u8;
        for (i, child) in self.children.iter().enumerate() {
            if child.is_some() {
                mask |= 1 << i;
            }
        }
        mask
    }

    pub fn is_leaf(&self) -> bool {
        self.children.iter().all(|c| c.is_none())
    }

    /// 0 for a single node.
    pub fn depth(&self) -> u32 {
        self.children
            .iter()
            .flatten()
            .map(|c| c.depth() + 1)
            .max()
            .unwrap_or(0)
    }

    pub fn count_nodes(&self) -> usize {
        1 + self
            .children
            .iter()
            .flatten()
            .map(|c| c.count_nodes())
            .sum::<usize>()
    }
}

pub struct EncodedHierarchy {
    pub bytes: Vec<u8>,
    pub first_chunk_size: u64,
    pub depth: u32,
}

/// One record slot inside a chunk. `proxy_chunk` is `Some(index)` when this
/// node sits at the chunk's bottom level and continues in its own chunk.
struct HEntry<'a> {
    node: &'a TreeNode,
    proxy_chunk: Option<usize>,
}

/// One chunk: the nodes of levels `[root_level, root_level + step]`.
struct HChunk<'a> {
    root: &'a TreeNode,
    root_level: u32,
    entries: Vec<HEntry<'a>>,
    byte_offset: i64,
}

/// Implements the PotreeConverter chunking rule (see the module docs).
pub fn encode_hierarchy(root: &TreeNode, step_size: u32) -> EncodedHierarchy {
    let step = step_size.max(1);

    let mut chunks: Vec<HChunk> = vec![HChunk {
        root,
        root_level: 0,
        entries: Vec::new(),
        byte_offset: 0,
    }];

    // Pass 1: lay out the records of every chunk, creating a new chunk for each proxy.
    let mut ci = 0usize;
    while ci < chunks.len() {
        let chunk_root = chunks[ci].root;
        let root_level = chunks[ci].root_level;
        let mut entries: Vec<HEntry> = Vec::new();
        let mut queue: VecDeque<(&TreeNode, u32)> = VecDeque::new();
        queue.push_back((chunk_root, root_level));
        while let Some((node, level)) = queue.pop_front() {
            if level == root_level + step {
                let chunk_index = chunks.len();
                chunks.push(HChunk {
                    root: node,
                    root_level: level,
                    entries: Vec::new(),
                    byte_offset: 0,
                });
                entries.push(HEntry {
                    node,
                    proxy_chunk: Some(chunk_index),
                });
            } else {
                entries.push(HEntry {
                    node,
                    proxy_chunk: None,
                });
                for child in node.children.iter().flatten() {
                    queue.push_back((child, level + 1));
                }
            }
        }
        chunks[ci].entries = entries;
        ci += 1;
    }

    // Pass 2: assign byte offsets in chunk order; the first chunk starts at 0.
    let mut offset = 0i64;
    for chunk in chunks.iter_mut() {
        chunk.byte_offset = offset;
        offset += (chunk.entries.len() * NODE_RECORD_SIZE) as i64;
    }

    // Pass 3: emit.
    let mut bytes = Vec::with_capacity(offset as usize);
    for chunk in &chunks {
        for entry in &chunk.entries {
            let record = match entry.proxy_chunk {
                Some(index) => NodeRecord {
                    node_type: NodeType::Proxy,
                    child_mask: entry.node.child_mask(),
                    num_points: entry.node.num_points,
                    byte_offset: chunks[index].byte_offset,
                    byte_size: (chunks[index].entries.len() * NODE_RECORD_SIZE) as i64,
                },
                None => NodeRecord {
                    node_type: if entry.node.is_leaf() {
                        NodeType::Leaf
                    } else {
                        NodeType::Normal
                    },
                    child_mask: entry.node.child_mask(),
                    num_points: entry.node.num_points,
                    byte_offset: entry.node.byte_offset,
                    byte_size: entry.node.byte_size,
                },
            };
            bytes.extend_from_slice(&record.encode());
        }
    }

    EncodedHierarchy {
        bytes,
        first_chunk_size: (chunks[0].entries.len() * NODE_RECORD_SIZE) as u64,
        depth: root.depth(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn record_roundtrip_for_all_three_types() {
        let cases = [
            NodeRecord {
                node_type: NodeType::Normal,
                child_mask: 0b1010_0001,
                num_points: 0,
                byte_offset: 0,
                byte_size: 0,
            },
            NodeRecord {
                node_type: NodeType::Leaf,
                child_mask: 0,
                num_points: 4_294_967_295,
                byte_offset: 5_000_000_000,
                byte_size: 1_234_567,
            },
            NodeRecord {
                node_type: NodeType::Proxy,
                child_mask: 0xFF,
                num_points: 10_000,
                byte_offset: 22,
                byte_size: 110,
            },
        ];
        for rec in cases {
            let bytes = rec.encode();
            assert_eq!(bytes.len(), NODE_RECORD_SIZE);
            assert_eq!(NodeRecord::decode(&bytes).unwrap(), rec);
        }
    }

    #[test]
    fn record_encodes_little_endian_in_the_documented_order() {
        let rec = NodeRecord {
            node_type: NodeType::Proxy,
            child_mask: 0x81,
            num_points: 0x0403_0201,
            byte_offset: 0x0807_0605,
            byte_size: 0x0C0B_0A09,
        };
        let bytes = rec.encode();
        assert_eq!(bytes[0], 2);
        assert_eq!(bytes[1], 0x81);
        assert_eq!(&bytes[2..6], &[0x01, 0x02, 0x03, 0x04]);
        assert_eq!(&bytes[6..14], &[0x05, 0x06, 0x07, 0x08, 0, 0, 0, 0]);
        assert_eq!(&bytes[14..22], &[0x09, 0x0A, 0x0B, 0x0C, 0, 0, 0, 0]);
    }

    #[test]
    fn unknown_record_type_is_a_format_error() {
        let mut bytes = [0u8; NODE_RECORD_SIZE];
        bytes[0] = 3;
        let err = NodeRecord::decode(&bytes).unwrap_err();
        assert!(matches!(err, crate::Error::Format { .. }), "got {err:?}");
    }

    #[test]
    fn decode_chunk_rejects_a_partial_record() {
        let bytes = vec![0u8; NODE_RECORD_SIZE + 3];
        let err = decode_chunk(&bytes).unwrap_err();
        assert!(matches!(err, crate::Error::Format { .. }), "got {err:?}");
        assert_eq!(decode_chunk(&[]).unwrap().len(), 0);
    }

    #[test]
    fn tree_node_shape_helpers() {
        let tree = three_level_tree();
        assert_eq!(tree.child_mask(), 0b0000_1001);
        assert!(!tree.is_leaf());
        assert_eq!(tree.depth(), 2);
        assert_eq!(tree.count_nodes(), 4);

        let leaf = TreeNode {
            num_points: 1,
            ..Default::default()
        };
        assert!(leaf.is_leaf());
        assert_eq!(leaf.depth(), 0);
        assert_eq!(leaf.count_nodes(), 1);
        assert_eq!(leaf.child_mask(), 0);
    }

    /// root (children 0 and 3) -> child 0 (child 5) -> grandchild.
    fn three_level_tree() -> TreeNode {
        let grandchild = TreeNode {
            num_points: 30,
            byte_offset: 3800,
            byte_size: 600,
            children: Default::default(),
        };
        let mut child0 = TreeNode {
            num_points: 50,
            byte_offset: 2000,
            byte_size: 1000,
            children: Default::default(),
        };
        child0.children[5] = Some(Box::new(grandchild));
        let child3 = TreeNode {
            num_points: 40,
            byte_offset: 3000,
            byte_size: 800,
            children: Default::default(),
        };
        let mut root = TreeNode {
            num_points: 100,
            byte_offset: 0,
            byte_size: 2000,
            children: Default::default(),
        };
        root.children[0] = Some(Box::new(child0));
        root.children[3] = Some(Box::new(child3));
        root
    }

    #[test]
    fn step_size_one_writes_one_chunk_per_level() {
        let tree = three_level_tree();
        let enc = encode_hierarchy(&tree, 1);

        // 4 real nodes + 3 proxies = 7 records.
        assert_eq!(enc.bytes.len(), 7 * NODE_RECORD_SIZE);
        assert_eq!(enc.first_chunk_size, 3 * NODE_RECORD_SIZE as u64);
        assert_eq!(enc.depth, 2);

        // First chunk: root, then proxies for children 0 and 3.
        let first = decode_chunk(&enc.bytes[..enc.first_chunk_size as usize]).unwrap();
        assert_eq!(first.len(), 3);
        assert_eq!(first[0].node_type, NodeType::Normal);
        assert_eq!(first[0].child_mask, 0b0000_1001);
        assert_eq!(first[0].num_points, 100);
        assert_eq!((first[0].byte_offset, first[0].byte_size), (0, 2000));

        assert_eq!(first[1].node_type, NodeType::Proxy);
        assert_eq!(
            first[1].child_mask, 0b0010_0000,
            "proxy keeps its real child mask"
        );
        assert_eq!(first[1].num_points, 50);
        assert_eq!((first[1].byte_offset, first[1].byte_size), (66, 44));

        assert_eq!(first[2].node_type, NodeType::Proxy);
        assert_eq!(first[2].child_mask, 0);
        assert_eq!(first[2].num_points, 40);
        assert_eq!((first[2].byte_offset, first[2].byte_size), (110, 22));

        // Chunk of child 0: the node itself (with its octree.bin range), then a proxy.
        let c0 = decode_chunk(&enc.bytes[66..66 + 44]).unwrap();
        assert_eq!(c0.len(), 2);
        assert_eq!(c0[0].node_type, NodeType::Normal);
        assert_eq!(c0[0].child_mask, 0b0010_0000);
        assert_eq!((c0[0].byte_offset, c0[0].byte_size), (2000, 1000));
        assert_eq!(c0[1].node_type, NodeType::Proxy);
        assert_eq!((c0[1].byte_offset, c0[1].byte_size), (132, 22));

        // Chunk of child 3: a single leaf record.
        let c3 = decode_chunk(&enc.bytes[110..110 + 22]).unwrap();
        assert_eq!(c3.len(), 1);
        assert_eq!(c3[0].node_type, NodeType::Leaf);
        assert_eq!(c3[0].num_points, 40);
        assert_eq!((c3[0].byte_offset, c3[0].byte_size), (3000, 800));

        // Chunk of the grandchild.
        let g = decode_chunk(&enc.bytes[132..132 + 22]).unwrap();
        assert_eq!(g.len(), 1);
        assert_eq!(g[0].node_type, NodeType::Leaf);
        assert_eq!((g[0].byte_offset, g[0].byte_size), (3800, 600));
    }

    /// A chain of `levels + 1` nodes, each holding one child at index 0.
    fn chain(levels: u32) -> TreeNode {
        let mut node = TreeNode {
            num_points: 1,
            byte_offset: 0,
            byte_size: 20,
            ..Default::default()
        };
        for _ in 0..levels {
            let mut parent = TreeNode {
                num_points: 1,
                byte_offset: 0,
                byte_size: 20,
                ..Default::default()
            };
            parent.children[0] = Some(Box::new(node));
            node = parent;
        }
        node
    }

    #[test]
    fn step_size_five_puts_levels_zero_to_five_in_the_root_chunk() {
        let tree = chain(7);
        assert_eq!(tree.depth(), 7);
        assert_eq!(tree.count_nodes(), 8);

        let enc = encode_hierarchy(&tree, 5);
        assert_eq!(enc.depth, 7);
        // 8 real nodes + 1 proxy (the level-5 node) = 9 records.
        assert_eq!(enc.bytes.len(), 9 * NODE_RECORD_SIZE);
        assert_eq!(enc.first_chunk_size, 6 * NODE_RECORD_SIZE as u64);

        let first = decode_chunk(&enc.bytes[..enc.first_chunk_size as usize]).unwrap();
        assert_eq!(first.len(), 6, "levels 0..=5");
        for (level, rec) in first.iter().enumerate().take(5) {
            assert_eq!(rec.node_type, NodeType::Normal, "level {level}");
            assert_eq!(rec.child_mask, 1, "level {level}");
        }
        assert_eq!(first[5].node_type, NodeType::Proxy, "level 5 is a proxy");
        assert_eq!(first[5].child_mask, 1, "proxy keeps its child mask");
        assert_eq!((first[5].byte_offset, first[5].byte_size), (132, 66));

        let deep = decode_chunk(&enc.bytes[132..132 + 66]).unwrap();
        assert_eq!(deep.len(), 3, "levels 5..=7");
        assert_eq!(deep[0].node_type, NodeType::Normal);
        assert_eq!(deep[2].node_type, NodeType::Leaf);
    }
}
