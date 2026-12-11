//! Per-node member sets of an edit layer: sorted index lists or bitmaps,
//! whichever is smaller.

use std::collections::BTreeMap;

/// Points of one layer, keyed by node name (`r`, `r0`, `r07`…).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Members {
    nodes: BTreeMap<String, NodeEntry>,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct NodeEntry {
    /// Points in the node, which sizes the bitmap.
    pub(crate) points: u32,
    pub(crate) count: u32,
    pub(crate) stored: Stored,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Stored {
    /// Sorted, unique indices.
    List(Vec<u32>),
    /// Bit `i % 8` of byte `i / 8` marks index `i`.
    Bitmap(Vec<u8>),
}

/// One node's members, borrowed from `Members`.
#[derive(Clone, Copy, Debug)]
pub enum NodeMembers<'a> {
    List(&'a [u32]),
    Bitmap(&'a [u8]),
}

impl NodeMembers<'_> {
    pub fn contains(&self, index: u32) -> bool {
        match self {
            NodeMembers::List(list) => list.binary_search(&index).is_ok(),
            NodeMembers::Bitmap(bits) => bits
                .get(index as usize / 8)
                .is_some_and(|byte| byte & (1 << (index % 8)) != 0),
        }
    }

    /// Member indices in ascending order.
    pub fn iter(&self) -> Box<dyn Iterator<Item = u32> + '_> {
        match *self {
            NodeMembers::List(list) => Box::new(list.iter().copied()),
            NodeMembers::Bitmap(bits) => Box::new(
                (0..bits.len() as u32 * 8)
                    .filter(move |&index| NodeMembers::Bitmap(bits).contains(index)),
            ),
        }
    }
}

impl Members {
    /// Records `indices` (any order, duplicates allowed) of node `node`, which
    /// holds `node_points` points, replacing what the node had. A bitmap is
    /// kept when it is smaller than the list: `count * 4 > ceil(points / 8)`.
    /// Indices at or past `node_points` are dropped. Returns whether the
    /// node's members changed.
    pub fn insert(&mut self, node: &str, node_points: u32, mut indices: Vec<u32>) -> bool {
        indices.retain(|&index| index < node_points);
        indices.sort_unstable();
        indices.dedup();
        if indices.is_empty() {
            return self.nodes.remove(node).is_some();
        }
        let count = indices.len() as u32;
        let bitmap_bytes = node_points.div_ceil(8) as usize;
        let stored = if indices.len() * 4 > bitmap_bytes {
            let mut bits = vec![0u8; bitmap_bytes];
            for index in indices {
                bits[index as usize / 8] |= 1 << (index % 8);
            }
            Stored::Bitmap(bits)
        } else {
            Stored::List(indices)
        };
        let entry = NodeEntry {
            points: node_points,
            count,
            stored,
        };
        if self.nodes.get(node) == Some(&entry) {
            return false;
        }
        self.nodes.insert(node.to_owned(), entry);
        true
    }

    pub fn get(&self, node: &str) -> Option<NodeMembers<'_>> {
        self.nodes.get(node).map(|entry| entry.stored.borrow())
    }

    pub fn point_count(&self) -> u64 {
        self.nodes
            .values()
            .map(|entry| u64::from(entry.count))
            .sum()
    }

    /// Node names in sorted order.
    pub fn nodes(&self) -> impl Iterator<Item = &str> {
        self.nodes.keys().map(String::as_str)
    }

    pub(crate) fn entries(&self) -> impl Iterator<Item = (&str, &NodeEntry)> {
        self.nodes
            .iter()
            .map(|(name, entry)| (name.as_str(), entry))
    }

    /// Inserts a decoded entry as read from a layer file.
    pub(crate) fn insert_entry(&mut self, node: String, entry: NodeEntry) {
        self.nodes.insert(node, entry);
    }
}

impl Stored {
    pub(crate) fn borrow(&self) -> NodeMembers<'_> {
        match self {
            Stored::List(list) => NodeMembers::List(list),
            Stored::Bitmap(bits) => NodeMembers::Bitmap(bits),
        }
    }
}
