//! Pass 4: sample retained chunk roots up to the octree root, write upper
//! levels, then emit `hierarchy.bin` and `metadata.json` before publication.

use crate::convert::indexer::{sample_children_into, ChunkNode};
use crate::convert::sampler::{GridConfig, OccupancyGrid};
use crate::convert::writer::{write_node, WriteJob};
use crate::convert::{hash_map_bucket_bound, skeleton_node, UNSET};
use crate::format::hierarchy::{encode_hierarchy, TreeNode};
use crate::format::layout::RecordLayout;
use crate::format::metadata::{HierarchyInfo, Metadata, Quantizer};
use crate::format::node::Aabb;
use crate::{Error, Result};
use std::collections::HashMap;
use std::mem::size_of;
use std::path::{Path, PathBuf};
use std::sync::mpsc::SyncSender;

/// Conservative pass-4 allocation bound beyond pass 3's retained bytes.
///
/// The record-vector factor follows pass 3's sampling model. It covers `rest`
/// and `kept` growth at each upper level without charging retained root
/// capacities a second time. Task 7 uses this estimate for budget admission.
#[cfg(test)]
pub(crate) fn estimate_upper_tree_memory(roots: &HashMap<String, ChunkNode>, level: u32) -> u64 {
    estimate_upper_tree_memory_with_grid(roots, level, GridConfig::default().bytes())
}

pub(crate) fn estimate_upper_tree_memory_with_grid(
    roots: &HashMap<String, ChunkNode>,
    level: u32,
    grid_bytes: u64,
) -> u64 {
    let root_record_capacity = roots.values().fold(0u64, |bytes, root| {
        bytes.saturating_add(root.records.capacity() as u64)
    });
    let record_vector_factor = (level as u64)
        .saturating_add(1)
        .saturating_mul(2)
        .saturating_add(4);
    let record_vectors = root_record_capacity.saturating_mul(record_vector_factor);

    // Shared prefixes make the real count smaller than this bound.
    let upper_nodes = 1u64.saturating_add((roots.len() as u64).saturating_mul(level as u64));
    let structures =
        upper_nodes.saturating_mul((size_of::<ChunkNode>() + size_of::<TreeNode>()) as u64);
    let writer_entry_bytes = (size_of::<String>() + size_of::<(i64, i64)>() + 1) as u64;
    let writer_map = hash_map_bucket_bound(upper_nodes)
        .saturating_mul(writer_entry_bytes)
        .saturating_mul(3);
    let writer_names = upper_nodes.saturating_mul(level as u64 + 1);

    record_vectors
        .saturating_add(grid_bytes)
        .saturating_add(structures)
        .saturating_add(writer_map)
        .saturating_add(writer_names)
}

/// Rebuilds levels `0..=level` around retained chunk roots and samples them
/// bottom-up with the chunk indexer's occupancy rule.
#[cfg(test)]
pub fn build_upper_tree(
    cube_local: &Aabb,
    level: u32,
    roots: HashMap<String, ChunkNode>,
    layout: &RecordLayout,
    quantizer: &Quantizer,
) -> ChunkNode {
    build_upper_tree_with_grid(
        cube_local,
        level,
        roots,
        layout,
        quantizer,
        GridConfig::default(),
    )
}

pub(crate) fn build_upper_tree_with_grid(
    cube_local: &Aabb,
    level: u32,
    roots: HashMap<String, ChunkNode>,
    layout: &RecordLayout,
    quantizer: &Quantizer,
    grid_config: GridConfig,
) -> ChunkNode {
    let mut root = ChunkNode {
        level: 0,
        bbox: *cube_local,
        records: Vec::new(),
        children: Default::default(),
    };

    for (name, mut chunk) in roots {
        let digits: Vec<u8> = name.bytes().skip(1).map(|byte| byte - b'0').collect();
        debug_assert_eq!(
            digits.len() as u32,
            level,
            "chunk name {name} does not match level"
        );
        if digits.is_empty() {
            root = chunk;
            continue;
        }

        let mut current = &mut root;
        for (index, &digit) in digits.iter().enumerate() {
            let child_level = index as u32 + 1;
            let child_bbox = current.bbox.child(digit);
            if index + 1 == digits.len() {
                chunk.level = child_level;
                chunk.bbox = child_bbox;
                current.children[digit as usize] = Some(Box::new(chunk));
                break;
            }
            if current.children[digit as usize].is_none() {
                current.children[digit as usize] = Some(Box::new(ChunkNode {
                    level: child_level,
                    bbox: child_bbox,
                    records: Vec::new(),
                    children: Default::default(),
                }));
            }
            current = current.children[digit as usize].as_mut().unwrap();
        }
    }

    let mut grid = OccupancyGrid::from_config(grid_config);
    sample_up(&mut root, layout, quantizer, &mut grid);
    root
}

fn sample_up(
    node: &mut ChunkNode,
    layout: &RecordLayout,
    quantizer: &Quantizer,
    grid: &mut OccupancyGrid,
) {
    for child in node.children.iter_mut().flatten() {
        sample_up(child, layout, quantizer, grid);
    }
    if !node.is_leaf() {
        sample_children_into(node, layout, quantizer, grid);
    }
}

/// Moves every upper-tree record buffer into the acknowledged writer and
/// returns its hierarchy skeleton with sentinel byte ranges.
pub fn write_upper_tree(
    root: ChunkNode,
    layout: &RecordLayout,
    tx: &SyncSender<WriteJob>,
) -> Result<TreeNode> {
    let mut name = String::from("r");
    emit_upper(root, &mut name, layout, tx)
}

fn emit_upper(
    node: ChunkNode,
    name: &mut String,
    layout: &RecordLayout,
    tx: &SyncSender<WriteJob>,
) -> Result<TreeNode> {
    let num_points = node.num_points(layout);
    write_node(tx, name.clone(), node.records)?;

    let mut tree = skeleton_node(num_points);
    for (index, child) in node.children.into_iter().enumerate() {
        if let Some(child) = child {
            name.push((b'0' + index as u8) as char);
            tree.children[index] = Some(Box::new(emit_upper(*child, name, layout, tx)?));
            name.pop();
        }
    }
    Ok(tree)
}

/// Hangs each pass-3 subtree below its pass-4 chunk root.
pub fn graft_chunk_trees(tree: &mut TreeNode, skeletons: HashMap<String, TreeNode>) -> Result<()> {
    for (name, skeleton) in skeletons {
        let mut current = &mut *tree;
        for byte in name.bytes().skip(1) {
            let digit = (byte - b'0') as usize;
            current = current
                .children
                .get_mut(digit)
                .and_then(Option::as_mut)
                .ok_or_else(|| Error::Format {
                    path: PathBuf::from(&name),
                    detail: "chunk root missing from the upper tree".to_string(),
                })?;
        }
        current.children = skeleton.children;
    }
    Ok(())
}

/// Resolves every hierarchy node's byte range from the writer map.
pub fn fill_ranges(tree: &mut TreeNode, map: &HashMap<String, (i64, i64)>) -> Result<()> {
    let mut name = String::from("r");
    fill_rec(tree, &mut name, map)
}

fn fill_rec(
    node: &mut TreeNode,
    name: &mut String,
    map: &HashMap<String, (i64, i64)>,
) -> Result<()> {
    let (offset, size) = *map.get(name.as_str()).ok_or_else(|| Error::Format {
        path: PathBuf::from(name.as_str()),
        detail: format!("node {name} was never written to octree.bin"),
    })?;
    node.byte_offset = offset;
    node.byte_size = size;
    debug_assert_ne!(node.byte_offset, UNSET);

    for (index, slot) in node.children.iter_mut().enumerate() {
        if let Some(child) = slot.as_mut() {
            name.push((b'0' + index as u8) as char);
            fill_rec(child, name, map)?;
            name.pop();
        }
    }
    Ok(())
}

/// Total points held by all hierarchy nodes.
pub fn sum_points(node: &TreeNode) -> u64 {
    node.num_points as u64
        + node
            .children
            .iter()
            .flatten()
            .map(|child| sum_points(child))
            .sum::<u64>()
}

/// Writes final metadata and hierarchy, removes temporary files, then publishes
/// the completed directory with a rename.
pub fn finalize(
    partial_dir: &Path,
    out_dir: &Path,
    mut metadata: Metadata,
    tree: &TreeNode,
    step_size: u32,
    force: bool,
) -> Result<()> {
    let encoded = encode_hierarchy(tree, step_size);
    std::fs::write(partial_dir.join("hierarchy.bin"), &encoded.bytes)?;
    metadata.hierarchy = HierarchyInfo {
        first_chunk_size: encoded.first_chunk_size,
        step_size,
        depth: encoded.depth,
    };
    metadata.points = sum_points(tree);
    metadata.write(&partial_dir.join("metadata.json"))?;

    let tmp = partial_dir.join("tmp");
    if tmp.exists() {
        std::fs::remove_dir_all(tmp)?;
    }
    if force {
        remove_existing(out_dir)?;
    }
    std::fs::rename(partial_dir, out_dir)?;
    Ok(())
}

fn remove_existing(path: &Path) -> Result<()> {
    if path.is_dir() {
        std::fs::remove_dir_all(path)?;
    } else if path.exists() {
        std::fs::remove_file(path)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::convert::writer::OctreeWriter;
    use crate::format::metadata::{Attribute, BoundingBox, HierarchyInfo};
    use crate::source::AttributeSet;

    fn layout_and_quantizer() -> (Vec<Attribute>, RecordLayout, Quantizer) {
        let attrs = AttributeSet {
            rgb: false,
            intensity: false,
            normals: false,
            classification: false,
            extras: Vec::new(),
        };
        let attributes = attrs.to_attributes();
        let layout = RecordLayout::from_attributes(&attributes).unwrap();
        let quantizer = Quantizer {
            offset: [0.0, 0.0, 0.0],
            scale: [0.001, 0.001, 0.001],
        };
        (attributes, layout, quantizer)
    }

    fn chunk_with(
        points: &[[f64; 3]],
        bbox: Aabb,
        level: u32,
        layout: &RecordLayout,
        quantizer: &Quantizer,
    ) -> ChunkNode {
        let mut records = Vec::new();
        for point in points {
            layout.write_record(
                &mut records,
                quantizer.quantize(*point),
                None,
                None,
                None,
                &[],
            );
        }
        ChunkNode {
            level,
            bbox,
            records,
            children: Default::default(),
        }
    }

    fn metadata(attributes: Vec<Attribute>) -> Metadata {
        Metadata {
            version: "2.0".into(),
            name: "cloud".into(),
            description: String::new(),
            points: 0,
            projection: String::new(),
            hierarchy: HierarchyInfo {
                first_chunk_size: 0,
                step_size: 5,
                depth: 0,
            },
            offset: [0.0; 3],
            scale: [0.001; 3],
            spacing: 1.0,
            bounding_box: BoundingBox {
                min: [0.0; 3],
                max: [128.0; 3],
            },
            encoding: "DEFAULT".into(),
            attributes,
            sources: Vec::new(),
        }
    }

    #[test]
    fn parent_takes_one_point_per_occupied_grid_cell() {
        let (_attributes, layout, quantizer) = layout_and_quantizer();
        let cube = Aabb::new([0.0, 0.0, 0.0], [128.0, 128.0, 128.0]);
        let r0 = chunk_with(
            &[
                [0.1, 0.1, 0.1],
                [0.2, 0.2, 0.2],
                [0.3, 0.3, 0.3],
                [10.5, 0.1, 0.1],
            ],
            cube.child(0),
            1,
            &layout,
            &quantizer,
        );
        let r7 = chunk_with(
            &[[64.1, 64.1, 64.1], [64.4, 64.4, 64.4]],
            cube.child(7),
            1,
            &layout,
            &quantizer,
        );
        let mut roots = HashMap::new();
        roots.insert("r0".to_string(), r0);
        roots.insert("r7".to_string(), r7);

        let root = build_upper_tree(&cube, 1, roots, &layout, &quantizer);

        assert_eq!(root.num_points(&layout), 3);
        assert_eq!(root.children[0].as_ref().unwrap().num_points(&layout), 2);
        assert_eq!(root.children[7].as_ref().unwrap().num_points(&layout), 1);
        assert_eq!(
            root.num_points(&layout)
                + root.children[0].as_ref().unwrap().num_points(&layout)
                + root.children[7].as_ref().unwrap().num_points(&layout),
            6
        );
    }

    #[test]
    fn configured_spacing_samples_multiple_upper_levels() {
        let (_attributes, layout, quantizer) = layout_and_quantizer();
        let cube = Aabb::new([0.0; 3], [1.0; 3]);
        let mut roots = HashMap::new();
        roots.insert(
            "r00".to_string(),
            chunk_with(
                &[[0.05, 0.05, 0.05], [0.20, 0.20, 0.20]],
                cube.child(0).child(0),
                2,
                &layout,
                &quantizer,
            ),
        );
        roots.insert(
            "r07".to_string(),
            chunk_with(
                &[[0.20, 0.20, 0.40]],
                cube.child(0).child(7),
                2,
                &layout,
                &quantizer,
            ),
        );
        roots.insert(
            "r70".to_string(),
            chunk_with(
                &[[0.60, 0.60, 0.10], [0.70, 0.70, 0.20]],
                cube.child(7).child(0),
                2,
                &layout,
                &quantizer,
            ),
        );
        let config = GridConfig::for_spacing(1.0, 0.5, 8).unwrap();

        let root = build_upper_tree_with_grid(&cube, 2, roots, &layout, &quantizer, config);

        assert_eq!(root.num_points(&layout), 2);
        assert_eq!(root.children[0].as_ref().unwrap().num_points(&layout), 1);
        assert_eq!(root.children[7].as_ref().unwrap().num_points(&layout), 0);
        let mut total = 0u32;
        root.for_each(&mut |node| total += node.num_points(&layout));
        assert_eq!(total, 5);
    }

    #[test]
    fn level_zero_chunk_is_the_octree_root() {
        let (_attributes, layout, quantizer) = layout_and_quantizer();
        let cube = Aabb::new([0.0, 0.0, 0.0], [128.0, 128.0, 128.0]);
        let mut roots = HashMap::new();
        roots.insert(
            "r".to_string(),
            chunk_with(
                &[[1.0, 1.0, 1.0], [2.0, 2.0, 2.0]],
                cube,
                0,
                &layout,
                &quantizer,
            ),
        );

        let root = build_upper_tree(&cube, 0, roots, &layout, &quantizer);

        assert_eq!(root.level, 0);
        assert_eq!(root.bbox, cube);
        assert_eq!(root.num_points(&layout), 2);
        assert!(root.is_leaf());
    }

    #[test]
    fn upper_tree_memory_estimate_charges_record_capacity() {
        let (_attributes, layout, quantizer) = layout_and_quantizer();
        let cube = Aabb::new([0.0, 0.0, 0.0], [128.0, 128.0, 128.0]);
        let empty = HashMap::new();
        let empty_estimate = estimate_upper_tree_memory(&empty, 1);
        let mut roots = HashMap::new();
        roots.insert(
            "r0".to_string(),
            chunk_with(
                &[[1.0, 1.0, 1.0], [2.0, 2.0, 2.0]],
                cube.child(0),
                1,
                &layout,
                &quantizer,
            ),
        );
        let record_capacity = roots["r0"].records.capacity() as u64;

        assert!(empty_estimate > 0);
        assert!(
            estimate_upper_tree_memory(&roots, 1) >= empty_estimate.saturating_add(record_capacity)
        );
        assert_eq!(
            estimate_upper_tree_memory_with_grid(&roots, 1, 2_097_152)
                - estimate_upper_tree_memory_with_grid(&roots, 1, 262_144),
            2_097_152 - 262_144
        );
    }

    #[test]
    fn writing_the_upper_tree_fills_every_byte_range() {
        let dir = tempfile::tempdir().unwrap();
        let (_attributes, layout, quantizer) = layout_and_quantizer();
        let cube = Aabb::new([0.0, 0.0, 0.0], [128.0, 128.0, 128.0]);
        let mut roots = HashMap::new();
        roots.insert(
            "r0".to_string(),
            chunk_with(
                &[[1.0, 1.0, 1.0], [2.0, 2.0, 2.0]],
                cube.child(0),
                1,
                &layout,
                &quantizer,
            ),
        );
        roots.insert(
            "r7".to_string(),
            chunk_with(
                &[[100.0, 100.0, 100.0]],
                cube.child(7),
                1,
                &layout,
                &quantizer,
            ),
        );
        let root = build_upper_tree(&cube, 1, roots, &layout, &quantizer);

        let writer = OctreeWriter::new(dir.path()).unwrap();
        let tx = writer.sender();
        let mut tree = write_upper_tree(root, &layout, &tx).unwrap();
        drop(tx);
        let map = writer.finish().unwrap();

        assert_eq!(tree.byte_offset, UNSET);
        fill_ranges(&mut tree, &map).unwrap();
        assert_no_sentinels(&tree);
        assert_eq!(sum_points(&tree), 3);
    }

    #[test]
    fn sparse_graft_keeps_empty_chunk_root_with_descendants() {
        let dir = tempfile::tempdir().unwrap();
        let (_attributes, layout, quantizer) = layout_and_quantizer();
        let cube = Aabb::new([0.0, 0.0, 0.0], [128.0, 128.0, 128.0]);
        let mut roots = HashMap::new();
        roots.insert(
            "r507".to_string(),
            chunk_with(&[], cube.child(5).child(0).child(7), 3, &layout, &quantizer),
        );
        let root = build_upper_tree(&cube, 3, roots, &layout, &quantizer);
        let writer = OctreeWriter::new(dir.path()).unwrap();
        let tx = writer.sender();
        let mut tree = write_upper_tree(root, &layout, &tx).unwrap();
        drop(tx);
        writer.finish().unwrap();

        let mut skeleton = crate::convert::skeleton_node(0);
        skeleton.children[2] = Some(Box::new(crate::convert::skeleton_node(42)));
        let mut skeletons = HashMap::new();
        skeletons.insert("r507".to_string(), skeleton);
        graft_chunk_trees(&mut tree, skeletons).unwrap();

        let chunk_root = tree.children[5].as_ref().unwrap().children[0]
            .as_ref()
            .unwrap()
            .children[7]
            .as_ref()
            .unwrap();
        assert_eq!(chunk_root.num_points, 0);
        assert_eq!(chunk_root.children[2].as_ref().unwrap().num_points, 42);
    }

    #[test]
    fn grafting_errors_when_chunk_root_is_missing() {
        let mut tree = crate::convert::skeleton_node(1);
        let mut skeletons = HashMap::new();
        skeletons.insert("r7".to_string(), crate::convert::skeleton_node(0));

        let error = graft_chunk_trees(&mut tree, skeletons).unwrap_err();

        assert!(
            matches!(error, crate::Error::Format { path, .. } if path.as_path() == Path::new("r7"))
        );
    }

    #[test]
    fn fill_ranges_errors_when_a_node_was_not_written() {
        let mut tree = crate::convert::skeleton_node(1);
        tree.children[3] = Some(Box::new(crate::convert::skeleton_node(2)));
        let map = HashMap::from([("r".to_string(), (0, 12))]);

        let error = fill_ranges(&mut tree, &map).unwrap_err();

        assert!(
            matches!(error, crate::Error::Format { path, .. } if path.as_path() == Path::new("r3"))
        );
    }

    #[test]
    fn finalize_removes_tmp_and_renames_partial() {
        let dir = tempfile::tempdir().unwrap();
        let partial = dir.path().join("cloud.octree.partial");
        let out = dir.path().join("cloud.octree");
        std::fs::create_dir_all(partial.join("tmp/chunks")).unwrap();
        std::fs::write(partial.join("octree.bin"), b"xx").unwrap();
        std::fs::write(partial.join("tmp/chunks/r0.bin"), b"leftover").unwrap();

        let (attributes, _layout, _quantizer) = layout_and_quantizer();
        let mut tree = crate::convert::skeleton_node(7);
        tree.byte_offset = 0;
        tree.byte_size = 2;
        finalize(&partial, &out, metadata(attributes), &tree, 5, false).unwrap();

        assert!(!partial.exists());
        assert!(out.is_dir());
        assert!(!out.join("tmp").exists());
        assert!(out.join("hierarchy.bin").is_file());
        let written = Metadata::read(&out.join("metadata.json")).unwrap();
        assert_eq!(written.points, 7);
        assert_eq!(written.hierarchy.step_size, 5);
        assert!(written.hierarchy.first_chunk_size > 0);
    }

    #[test]
    fn forced_finalize_replaces_existing_output_after_partial_is_ready() {
        let dir = tempfile::tempdir().unwrap();
        let partial = dir.path().join("cloud.octree.partial");
        let out = dir.path().join("cloud.octree");
        std::fs::create_dir_all(partial.join("tmp/chunks")).unwrap();
        std::fs::write(partial.join("octree.bin"), b"new").unwrap();
        std::fs::create_dir(&out).unwrap();
        std::fs::write(out.join("KEEP"), b"old").unwrap();

        let (attributes, _layout, _quantizer) = layout_and_quantizer();
        let mut tree = crate::convert::skeleton_node(1);
        tree.byte_offset = 0;
        tree.byte_size = 3;
        finalize(&partial, &out, metadata(attributes), &tree, 5, true).unwrap();

        assert!(!partial.exists());
        assert!(!out.join("KEEP").exists());
        assert_eq!(std::fs::read(out.join("octree.bin")).unwrap(), b"new");
        assert!(out.join("metadata.json").is_file());
        assert!(out.join("hierarchy.bin").is_file());
    }

    fn assert_no_sentinels(node: &TreeNode) {
        assert_ne!(node.byte_offset, UNSET);
        assert_ne!(node.byte_size, UNSET);
        for child in node.children.iter().flatten() {
            assert_no_sentinels(child);
        }
    }
}
