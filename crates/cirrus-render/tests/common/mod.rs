#![allow(dead_code)]

use cirrus_core::{Aabb, NodeId};
use cirrus_render::{CloudKey, CloudView, ColorMode, NodeKey, NodeSnapshot, Transform};
use glam::DVec3;
use std::path::Path;
use std::sync::Arc;

use cirrus_core::format::hierarchy::{encode_hierarchy, TreeNode, NODE_RECORD_SIZE};
use cirrus_core::format::layout::RecordLayout;
use cirrus_core::format::metadata::{
    Attribute, AttributeType, BoundingBox, HierarchyInfo, Metadata, Quantizer,
};
use cirrus_core::Octree;

pub fn snapshot(cloud: u64, node: u32, points: u32, children: Vec<NodeKey>) -> NodeSnapshot {
    NodeSnapshot {
        key: NodeKey {
            cloud: CloudKey {
                id: cloud,
                generation: 1,
            },
            node: NodeId(node),
        },
        bounds: Aabb::new([-1.0, -1.0, -1.0], [1.0, 1.0, 1.0]),
        offset: DVec3::ZERO,
        spacing: 1.0,
        points,
        children,
        resident: true,
    }
}

pub fn view(cloud: u64) -> CloudView {
    CloudView {
        scene_clip: None,
        section_clip: None,
        section_dim: false,
        key: CloudKey {
            id: cloud,
            generation: 1,
        },
        visible: true,
        transform: Transform::identity(DVec3::ZERO),
        clip: None,
        color: ColorMode::Uniform([1.0; 3]),
        point_size: 2.0,
        fade: 1.0,
        color_from: None,
        pane: None,
    }
}

struct NodeSpec {
    points: u32,
    children: Vec<(u8, NodeSpec)>,
}

fn build_node(
    spec: &NodeSpec,
    bounds: Aabb,
    layout: &RecordLayout,
    quantizer: &Quantizer,
    data: &mut Vec<u8>,
) -> TreeNode {
    let byte_offset = data.len() as i64;
    let size = bounds.size();
    for index in 0..spec.points {
        let t = (f64::from(index) + 0.5) / f64::from(spec.points);
        let position = [
            bounds.min[0] + size[0] * t,
            bounds.min[1] + size[1] * t,
            bounds.min[2] + size[2] * t,
        ];
        layout.write_record(data, quantizer.quantize(position), None, None, None, &[]);
    }
    let mut node = TreeNode {
        num_points: spec.points,
        byte_offset,
        byte_size: data.len() as i64 - byte_offset,
        children: Default::default(),
    };
    for (child_index, child) in &spec.children {
        node.children[*child_index as usize] = Some(Box::new(build_node(
            child,
            bounds.child(*child_index),
            layout,
            quantizer,
            data,
        )));
    }
    node
}

fn count_points(spec: &NodeSpec) -> u64 {
    u64::from(spec.points)
        + spec
            .children
            .iter()
            .map(|(_, child)| count_points(child))
            .sum::<u64>()
}

fn write_octree(path: &Path, spec: &NodeSpec) {
    write_octree_with_step(path, spec, 8);
}

fn write_octree_with_step(path: &Path, spec: &NodeSpec, step_size: u32) {
    std::fs::create_dir_all(path).unwrap();
    let attributes = RecordLayout::standard_attributes(false, false, false, &[]);
    let layout = RecordLayout::from_attributes(&attributes).unwrap();
    let quantizer = Quantizer {
        offset: [0.0; 3],
        scale: [0.001; 3],
    };
    let bounds = Aabb::new([-1.0; 3], [1.0; 3]);
    let mut data = Vec::new();
    let tree = build_node(spec, bounds, &layout, &quantizer, &mut data);
    let hierarchy = encode_hierarchy(&tree, step_size);
    std::fs::write(path.join("octree.bin"), data).unwrap();
    std::fs::write(path.join("hierarchy.bin"), hierarchy.bytes).unwrap();
    Metadata {
        version: "2.0".to_string(),
        name: "renderer-test".to_string(),
        description: String::new(),
        points: count_points(spec),
        projection: String::new(),
        hierarchy: HierarchyInfo {
            first_chunk_size: hierarchy.first_chunk_size,
            step_size,
            depth: hierarchy.depth,
        },
        offset: [0.0; 3],
        scale: [0.001; 3],
        spacing: 0.5,
        bounding_box: BoundingBox {
            min: bounds.min,
            max: bounds.max,
        },
        encoding: "DEFAULT".to_string(),
        attributes,
        sources: Vec::new(),
    }
    .write(&path.join("metadata.json"))
    .unwrap();
}

pub struct TestOctree {
    pub directory: tempfile::TempDir,
    pub octree: Arc<Octree>,
}

pub fn test_octree(root_points: u32, child_points: &[u32]) -> TestOctree {
    assert!(child_points.len() <= 8);
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("test.octree");
    let spec = NodeSpec {
        points: root_points,
        children: child_points
            .iter()
            .enumerate()
            .map(|(index, points)| {
                (
                    index as u8,
                    NodeSpec {
                        points: *points,
                        children: Vec::new(),
                    },
                )
            })
            .collect(),
    };
    write_octree(&path, &spec);
    TestOctree {
        directory,
        octree: Arc::new(Octree::open(&path).unwrap()),
    }
}

/// A root-only octree whose records sit exactly at `points`, in order.
pub fn point_octree(points: &[[f64; 3]]) -> TestOctree {
    let TestOctree { directory, octree } = test_octree(points.len() as u32, &[]);
    drop(octree);
    let path = directory.path().join("test.octree");
    let attributes = RecordLayout::standard_attributes(false, false, false, &[]);
    let layout = RecordLayout::from_attributes(&attributes).unwrap();
    let quantizer = Quantizer {
        offset: [0.0; 3],
        scale: [0.001; 3],
    };
    let mut data = Vec::new();
    for point in points {
        layout.write_record(&mut data, quantizer.quantize(*point), None, None, None, &[]);
    }
    std::fs::write(path.join("octree.bin"), data).unwrap();
    TestOctree {
        octree: Arc::new(Octree::open(&path).unwrap()),
        directory,
    }
}

/// Like `point_octree`, with the same `normal` on every record.
pub fn normal_octree(points: &[[f64; 3]], normal: [f32; 3]) -> TestOctree {
    let points = points.iter().map(|p| (*p, normal)).collect::<Vec<_>>();
    normals_octree(&points)
}

/// Like `point_octree`, with a `normal` per record.
pub fn normals_octree(points: &[([f64; 3], [f32; 3])]) -> TestOctree {
    let positions = points.iter().map(|(p, _)| *p).collect::<Vec<_>>();
    let TestOctree { directory, octree } = point_octree(&positions);
    drop(octree);
    let path = directory.path().join("test.octree");
    let attributes = RecordLayout::standard_attributes(false, false, true, &[]);
    let layout = RecordLayout::from_attributes(&attributes).unwrap();
    let quantizer = Quantizer {
        offset: [0.0; 3],
        scale: [0.001; 3],
    };
    let mut data = Vec::new();
    for (point, normal) in points {
        layout.write_record(
            &mut data,
            quantizer.quantize(*point),
            None,
            None,
            Some(*normal),
            &[],
        );
    }
    let tree = TreeNode {
        num_points: points.len() as u32,
        byte_offset: 0,
        byte_size: data.len() as i64,
        children: Default::default(),
    };
    std::fs::write(path.join("hierarchy.bin"), encode_hierarchy(&tree, 8).bytes).unwrap();
    std::fs::write(path.join("octree.bin"), data).unwrap();
    let mut metadata = Metadata::read(&path.join("metadata.json")).unwrap();
    metadata.attributes = attributes;
    metadata.write(&path.join("metadata.json")).unwrap();
    TestOctree {
        octree: Arc::new(Octree::open(&path).unwrap()),
        directory,
    }
}

/// Like `point_octree`, with a LAS class code per record.
pub fn classified_octree(points: &[([f64; 3], u8)]) -> TestOctree {
    let positions = points.iter().map(|(p, _)| *p).collect::<Vec<_>>();
    let TestOctree { directory, octree } = point_octree(&positions);
    drop(octree);
    let path = directory.path().join("test.octree");
    let mut attributes = RecordLayout::standard_attributes(false, false, false, &[]);
    attributes.push(Attribute::new("classification", AttributeType::Uint8, 1));
    let layout = RecordLayout::from_attributes(&attributes).unwrap();
    let quantizer = Quantizer {
        offset: [0.0; 3],
        scale: [0.001; 3],
    };
    let mut data = Vec::new();
    for (point, class) in points {
        let start = data.len();
        layout.write_record(&mut data, quantizer.quantize(*point), None, None, None, &[]);
        layout.set_classification(&mut data[start..], *class);
    }
    let tree = TreeNode {
        num_points: points.len() as u32,
        byte_offset: 0,
        byte_size: data.len() as i64,
        children: Default::default(),
    };
    std::fs::write(path.join("hierarchy.bin"), encode_hierarchy(&tree, 8).bytes).unwrap();
    std::fs::write(path.join("octree.bin"), data).unwrap();
    let mut metadata = Metadata::read(&path.join("metadata.json")).unwrap();
    metadata.attributes = attributes;
    metadata.write(&path.join("metadata.json")).unwrap();
    TestOctree {
        octree: Arc::new(Octree::open(&path).unwrap()),
        directory,
    }
}

pub fn real_device() -> Result<(wgpu::AdapterInfo, wgpu::Device, wgpu::Queue), String> {
    let instance = wgpu::Instance::new(&wgpu::InstanceDescriptor {
        backends: wgpu::Backends::PRIMARY,
        ..Default::default()
    });
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::HighPerformance,
        compatible_surface: None,
        force_fallback_adapter: false,
    }))
    .map_err(|error| format!("no compatible wgpu adapter: {error}"))?;
    let info = adapter.get_info();
    let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        label: Some("cirrus gpu test device"),
        ..Default::default()
    }))
    .map_err(|error| format!("cannot request wgpu device: {error}"))?;
    Ok((info, device, queue))
}

fn full_tree(depth: u32, points: u32) -> NodeSpec {
    NodeSpec {
        points,
        children: if depth == 0 {
            Vec::new()
        } else {
            (0..8)
                .map(|index| (index, full_tree(depth - 1, points)))
                .collect()
        },
    }
}

pub fn wide_test_octree(depth: u32, points_per_node: u32) -> TestOctree {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("wide.octree");
    write_octree(&path, &full_tree(depth, points_per_node));
    TestOctree {
        directory,
        octree: Arc::new(Octree::open(&path).unwrap()),
    }
}

pub struct CorruptOctree {
    pub directory: tempfile::TempDir,
    pub path: std::path::PathBuf,
    pub octree: Arc<Octree>,
    hierarchy: Vec<u8>,
}

impl CorruptOctree {
    pub fn repair(&self) {
        std::fs::write(self.path.join("hierarchy.bin"), &self.hierarchy).unwrap();
    }
}

pub fn corrupt_proxy_octree() -> CorruptOctree {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("corrupt.octree");
    let spec = NodeSpec {
        points: 1,
        children: vec![(
            0,
            NodeSpec {
                points: 1,
                children: vec![(
                    0,
                    NodeSpec {
                        points: 1,
                        children: Vec::new(),
                    },
                )],
            },
        )],
    };
    write_octree_with_step(&path, &spec, 1);
    let hierarchy_path = path.join("hierarchy.bin");
    let hierarchy = std::fs::read(&hierarchy_path).unwrap();
    let mut corrupt = hierarchy.clone();
    let proxy_record = NODE_RECORD_SIZE;
    let bad_size = corrupt.len() as i64 + NODE_RECORD_SIZE as i64;
    corrupt[proxy_record + 14..proxy_record + NODE_RECORD_SIZE]
        .copy_from_slice(&bad_size.to_le_bytes());
    std::fs::write(&hierarchy_path, corrupt).unwrap();
    let octree = Arc::new(Octree::open(&path).unwrap());
    CorruptOctree {
        directory,
        path,
        octree,
        hierarchy,
    }
}
