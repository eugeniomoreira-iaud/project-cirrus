use std::collections::{HashMap, HashSet, VecDeque};
use std::num::NonZeroU64;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::Instant;

use bytemuck::{Pod, Zeroable};
use cirrus_core::format::metadata::Metadata;
use cirrus_core::NodeData;
use glam::{DQuat, DVec3};

use crate::budget::{Budget, Reservation};
use crate::picking::{crop_to_window, nearest_hit, PickId, PickSnapshot, PICK_WINDOW};
use crate::streaming::DecodedNode;
use crate::{
    Camera, ClassStyle, CloudKey, CloudView, ColorMode, DrawNode, EdlSettings, NodeKey, Projection,
    RenderLimits, ScalarRamp,
};

/// 256 class styles packed as `0xVVBBGGRR` u32s.
const PALETTE_BYTES: u64 = 256 * 8;
pub(crate) const POINT_BYTES: u64 = std::mem::size_of::<GpuPoint>() as u64;
pub(crate) const POINT_ATTRIBUTES: [wgpu::VertexAttribute; 5] = wgpu::vertex_attr_array![
    0 => Float32x3,
    1 => Uint32,
    2 => Float32x4,
    3 => Uint32,
    4 => Uint32
];
const FRAME_UPLOAD_BYTES: u64 = 8 * 1024 * 1024;
const FRAME_UPLOAD_MILLIS: u128 = 2;
/// Staging room kept free for an upload in flight: one full copy chunk.
const UPLOAD_CHUNK_RECORDS: usize = 4_096;
const UPLOAD_CHUNK_BYTES: u64 = UPLOAD_CHUNK_RECORDS as u64 * POINT_BYTES;
const COMPLETION_DRAIN_RESOURCES: usize = 8;
const COMPLETION_DRAIN_BYTES: u64 = 8 * 1024 * 1024;
const PICKS_IN_FLIGHT: usize = 2;
/// One aligned 256-byte row per window row, for the IDs and then the depths.
const PICK_ROW_BYTES: u64 = 256;
const PICK_READBACK_BYTES: u64 = 2 * PICK_WINDOW as u64 * PICK_ROW_BYTES;
/// Rg32Uint, R32Float and Depth32Float for every window pixel.
const PICK_TARGET_BYTES: u64 = 16 * PICK_WINDOW as u64 * PICK_WINDOW as u64;
/// Strength, radius, near/far ratio and projection flag as four f32s.
const EDL_UNIFORM_BYTES: u64 = 16;

pub(crate) struct FrameUploadBudget {
    started: Instant,
    uploaded_bytes: u64,
    /// Multiple of the base 2 ms / 8 MiB allowance.
    scale: u32,
}

impl FrameUploadBudget {
    #[cfg(test)]
    pub(crate) fn new() -> Self {
        Self::scaled(1)
    }

    /// A larger allowance for slow frames, where 2 ms of a long frame would
    /// starve loading.
    pub(crate) fn scaled(scale: u32) -> Self {
        Self {
            started: Instant::now(),
            uploaded_bytes: 0,
            scale: scale.max(1),
        }
    }

    fn bytes(&self) -> u64 {
        FRAME_UPLOAD_BYTES * u64::from(self.scale)
    }

    fn time_available(&self) -> bool {
        self.started.elapsed().as_millis() < FRAME_UPLOAD_MILLIS * u128::from(self.scale)
    }

    fn point_bytes_available(&self, reserved_uniform_bytes: u64) -> u64 {
        self.bytes()
            .saturating_sub(self.uploaded_bytes)
            .saturating_sub(reserved_uniform_bytes)
    }

    fn charge_uniform(&mut self, bytes: u64) -> bool {
        if bytes > self.bytes().saturating_sub(self.uploaded_bytes) {
            return false;
        }
        self.uploaded_bytes += bytes;
        true
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum AdmissionError {
    DeviceBufferLimit,
    GpuBudgetImpossible,
    CpuStagingImpossible,
}

#[derive(Clone, Copy)]
struct NodeAdmission {
    node_bytes: u64,
    gpu_limit: u64,
    max_buffer_size: u64,
    decoded_bytes: u64,
    cpu_limit: u64,
    uniform_resident_bytes: u64,
    replaced_uniform_bytes: u64,
    uniform_staging_bytes: u64,
}

fn admit_node(admission: NodeAdmission) -> Result<(), AdmissionError> {
    if admission.node_bytes > admission.max_buffer_size {
        return Err(AdmissionError::DeviceBufferLimit);
    }
    let growth_peak = admission
        .uniform_resident_bytes
        .checked_add(admission.replaced_uniform_bytes);
    let render_peak = admission
        .uniform_resident_bytes
        .checked_add(admission.node_bytes)
        .and_then(|bytes| bytes.checked_add(admission.uniform_staging_bytes))
        .and_then(|bytes| bytes.checked_add(POINT_BYTES));
    if growth_peak
        .zip(render_peak)
        .map(|(growth, render)| growth.max(render))
        .is_none_or(|bytes| bytes > admission.gpu_limit)
    {
        return Err(AdmissionError::GpuBudgetImpossible);
    }
    if admission
        .decoded_bytes
        .checked_add(admission.uniform_staging_bytes)
        .and_then(|bytes| bytes.checked_add(POINT_BYTES))
        .is_none_or(|bytes| bytes > admission.cpu_limit)
    {
        return Err(AdmissionError::CpuStagingImpossible);
    }
    Ok(())
}

fn staging_records(remaining: usize, cpu_headroom: u64, gpu_headroom: u64) -> usize {
    let bounded_bytes = FRAME_UPLOAD_BYTES.min(cpu_headroom).min(gpu_headroom);
    remaining.min((bounded_bytes / POINT_BYTES) as usize)
}

#[derive(Clone, Debug)]
pub(crate) struct CloudMetadata {
    offset: [f64; 3],
    bounds_min: [f64; 3],
    bounds_max: [f64; 3],
    intensity_range: [f32; 2],
    has_rgb: bool,
    has_intensity: bool,
}

impl CloudMetadata {
    /// `root` is the root node's positions, a sample of the whole cloud.
    pub(crate) fn from_metadata(metadata: &Metadata, root: &[[f32; 3]]) -> Self {
        let intensity = metadata
            .attributes
            .iter()
            .find(|attribute| attribute.name.eq_ignore_ascii_case("intensity"));
        let intensity_range = intensity
            .and_then(|attribute| Some([*attribute.min.first()?, *attribute.max.first()?]))
            .map(|range| [range[0] as f32, range[1] as f32])
            .unwrap_or([0.0, 65_535.0]);
        // `bounding_box` is the octree cube; the position attribute has the tight extent.
        let position = metadata.attributes.iter().find(|a| a.name == "position");
        let local = |values: Option<&Vec<f64>>, cube: [f64; 3]| -> [f64; 3] {
            std::array::from_fn(|axis| {
                values.and_then(|v| v.get(axis)).unwrap_or(&cube[axis]) - metadata.offset[axis]
            })
        };
        let mut bounds_min = local(position.map(|a| &a.min), metadata.bounding_box.min);
        let mut bounds_max = local(position.map(|a| &a.max), metadata.bounding_box.max);
        // Z only colours elevation: drop 2 % at each end so strays do not flatten the ramp.
        let mut z: Vec<f32> = root.iter().map(|p| p[2]).collect();
        z.sort_unstable_by(f32::total_cmp);
        let cut = z.len() / 50;
        if let (Some(&low), Some(&high)) = (z.get(cut), z.iter().rev().nth(cut)) {
            if low < high {
                bounds_min[2] = f64::from(low);
                bounds_max[2] = f64::from(high);
            }
        }
        Self {
            offset: metadata.offset,
            bounds_min,
            bounds_max,
            intensity_range,
            has_rgb: metadata
                .attributes
                .iter()
                .any(|attribute| attribute.name.eq_ignore_ascii_case("rgb")),
            has_intensity: intensity.is_some(),
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, PartialEq, Pod, Zeroable)]
pub(crate) struct Uniforms {
    pub(crate) view_projection: [[f32; 4]; 4],
    rotation_0: [f32; 4],
    rotation_1: [f32; 4],
    rotation_2: [f32; 4],
    base_relative: [f32; 4],
    pub(crate) pivot_point_size: [f32; 4],
    pub(crate) viewport: [f32; 2],
    pick_slot: [u32; 2],
    uniform_color: [f32; 4],
    intensity_range: [f32; 4],
    elevation: [f32; 4],
    /// Local position to the unit cube of the cloud's box, the scene's box
    /// and the applied section's slab, three affine rows each.
    clip_rows: [[f32; 4]; 9],
    flags: [u32; 4],
    /// World to view rotation rows; row 0's w is 1 for orthographic.
    view_rows: [[f32; 4]; 3],
    /// See-through stills only: view-space toward-sun direction and
    /// lighting mix, sun colour, sky colour; zero elsewhere.
    pub(crate) light: [[f32; 4]; 3],
    /// The cloud's fade, then the fades of the three clip boxes.
    fade: [f32; 4],
    /// The previous uniform colour and the weight of the current colour;
    /// a weight of 1 skips the blend.
    blend_color: [f32; 4],
    /// The previous colour mode, the low 32 bits of the cloud key and the
    /// previous scalar low and high bits.
    blend_flags: [u32; 4],
    /// The scalar ramp's five stops, then the previous colour mode's; display
    /// colours in xyz.
    ramp: [[f32; 4]; 10],
}

const _: () = assert!(std::mem::size_of::<Uniforms>() == 672);

struct ResidentNode {
    buffer: wgpu::Buffer,
    count: u32,
    /// The decoded node while only a share of it is uploaded, so the share
    /// can grow without a reload.
    partial: Option<Arc<DecodedNode>>,
    bytes: u64,
    reservation: Reservation,
    last_used: u64,
}

struct UploadNode {
    decoded: Arc<DecodedNode>,
    buffer: wgpu::Buffer,
    reservation: Reservation,
    /// Slots uploaded: the node's share, at most its record count.
    len: usize,
    next_record: usize,
    bytes: u64,
    staging_reserve: u64,
}

struct ViewportTargets {
    _color: wgpu::Texture,
    render_view: wgpu::TextureView,
    sample_view: wgpu::TextureView,
    _depth: wgpu::Texture,
    depth_view: wgpu::TextureView,
    edl: Option<EdlTarget>,
    size: [u32; 2],
    _usage: CompletionCharge,
}

/// Point colors render here first when EDL is on; the EDL pass writes the
/// shaded result into the viewport color target.
struct EdlTarget {
    _color: wgpu::Texture,
    view: wgpu::TextureView,
    uniforms: wgpu::Buffer,
    bind_group: wgpu::BindGroup,
}

struct CompletionCharge {
    used: Arc<AtomicU64>,
    bytes: u64,
}

impl CompletionCharge {
    fn new(used: &Arc<AtomicU64>, bytes: u64) -> Self {
        used.fetch_add(bytes, Ordering::AcqRel);
        Self {
            used: Arc::clone(used),
            bytes,
        }
    }
}

impl Drop for CompletionCharge {
    fn drop(&mut self) {
        self.used.fetch_sub(self.bytes, Ordering::AcqRel);
    }
}

enum SubmissionResource {
    Staging {
        _buffer: wgpu::Buffer,
        _staged: CompletionCharge,
        _gpu: Reservation,
        _cpu: Reservation,
        _decoded: Arc<DecodedNode>,
    },
    UniformStaging {
        _buffer: wgpu::Buffer,
        _gpu: Reservation,
        _cpu: Reservation,
    },
    RetiredNode {
        _buffer: wgpu::Buffer,
        _reservation: Reservation,
        _retired: CompletionCharge,
    },
    RetiredTargets {
        _targets: Box<ViewportTargets>,
    },
}

impl SubmissionResource {
    fn cleanup_bytes(&self) -> u64 {
        match self {
            Self::Staging {
                _gpu: gpu,
                _cpu: cpu,
                _decoded: decoded,
                ..
            } => gpu
                .bytes()
                .saturating_add(cpu.bytes())
                .saturating_add(decoded.reservation.bytes()),
            Self::UniformStaging {
                _gpu: gpu,
                _cpu: cpu,
                ..
            } => gpu.bytes().saturating_add(cpu.bytes()),
            Self::RetiredNode {
                _reservation: reservation,
                ..
            } => reservation.bytes(),
            Self::RetiredTargets { _targets: targets } => targets._usage.bytes,
        }
    }
}

#[derive(Default)]
struct CompletionQueue {
    batches: Mutex<VecDeque<Vec<SubmissionResource>>>,
    pending_resources: AtomicU32,
}

impl CompletionQueue {
    fn enqueue(&self, resources: Vec<SubmissionResource>) {
        let count = u32::try_from(resources.len()).unwrap_or(u32::MAX);
        if count == 0 {
            return;
        }
        self.pending_resources.fetch_add(count, Ordering::AcqRel);
        self.batches
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .push_back(resources);
    }

    fn drain_bounded(&self) -> usize {
        let mut drained = Vec::with_capacity(COMPLETION_DRAIN_RESOURCES);
        let mut drained_bytes = 0u64;
        {
            let mut batches = self
                .batches
                .lock()
                .unwrap_or_else(|poison| poison.into_inner());
            while drained.len() < COMPLETION_DRAIN_RESOURCES {
                while batches.front().is_some_and(Vec::is_empty) {
                    batches.pop_front();
                }
                let Some(resource) = batches.front().and_then(|batch| batch.last()) else {
                    break;
                };
                let bytes = resource.cleanup_bytes();
                if !drained.is_empty()
                    && drained_bytes.saturating_add(bytes) > COMPLETION_DRAIN_BYTES
                {
                    break;
                }
                drained_bytes = drained_bytes.saturating_add(bytes);
                drained.push(batches.front_mut().unwrap().pop().unwrap());
                if drained_bytes >= COMPLETION_DRAIN_BYTES {
                    break;
                }
            }
            while batches.front().is_some_and(Vec::is_empty) {
                batches.pop_front();
            }
        }
        let count = drained.len();
        drop(drained);
        self.pending_resources
            .fetch_sub(u32::try_from(count).unwrap(), Ordering::AcqRel);
        count
    }

    fn pending(&self) -> u32 {
        self.pending_resources.load(Ordering::Acquire)
    }
}

struct QueuedPick {
    snapshot: PickSnapshot,
    draws: Vec<(wgpu::Buffer, u32)>,
    uniforms: Vec<u8>,
}

struct InFlightPick {
    id: u64,
    snapshot: PickSnapshot,
    readback: wgpu::Buffer,
    _draws: Vec<wgpu::Buffer>,
    _uniforms: wgpu::Buffer,
    _targets: [wgpu::Texture; 3],
    _gpu: Reservation,
    _cpu: Reservation,
}

pub(crate) struct FrameView<'a> {
    pub camera: &'a Camera,
    pub viewport: [u32; 2],
    pub clouds: &'a [CloudView],
    pub draws: &'a [DrawNode],
    pub revision: u64,
    /// Adaptive point spacing per node in cloud units; absent means fixed size.
    pub spacing: &'a HashMap<NodeKey, f32>,
}

pub(crate) struct UploadResult {
    pub resident_changed: bool,
    pub release_decoded: Vec<NodeKey>,
    pub retry_decoded: Vec<NodeKey>,
    pub errors: Vec<(NodeKey, String)>,
}

pub(crate) struct GpuState {
    pipeline: wgpu::RenderPipeline,
    pick_pipeline: wgpu::RenderPipeline,
    edl_pipeline: wgpu::RenderPipeline,
    edl_layout: wgpu::BindGroupLayout,
    edl: EdlSettings,
    /// Linear RGB the viewport pass clears to.
    background: [f64; 3],
    /// Alpha the viewport pass clears to: 0 marks empty pixels for export.
    clear_alpha: f64,
    pub(crate) uniform_layout: wgpu::BindGroupLayout,
    uniform_buffer: wgpu::Buffer,
    uniform_bind_group: wgpu::BindGroup,
    // ponytail: 1 KiB, not charged to the GPU budget.
    pub(crate) palette_buffer: wgpu::Buffer,
    /// At least 256 entries; the buffer is replaced when it grows.
    palette: Vec<u32>,
    palette_dirty: bool,
    uniform_reservation: Option<Reservation>,
    pub(crate) uniform_stride: u64,
    uniform_capacity: usize,
    /// Uniform slots: cloud and adaptive spacing bits.
    uniform_clouds: Vec<(CloudKey, u32)>,
    /// Column (left, width) of each cloud of the frame that has a pane.
    panes: HashMap<CloudKey, (u32, u32)>,
    uniform_view_revision: u64,
    uniform_metadata_revision: u64,
    uniform_dirty: bool,
    targets: Option<ViewportTargets>,
    viewport_revision: u64,
    gpu_budget: Budget,
    gpu_limit: u64,
    cpu_limit: u64,
    max_buffer_size: u64,
    residents: HashMap<NodeKey, ResidentNode>,
    /// Points the selection wants drawn per node, set each frame.
    wanted: HashMap<NodeKey, u32>,
    pending: VecDeque<Arc<DecodedNode>>,
    upload: Option<UploadNode>,
    pub(crate) metadata: HashMap<CloudKey, CloudMetadata>,
    metadata_revision: u64,
    submission_resources: Vec<SubmissionResource>,
    retired_bytes: Arc<AtomicU64>,
    /// Point staging bytes still charged to the GPU budget.
    staging_bytes: Arc<AtomicU64>,
    viewport_bytes: Arc<AtomicU64>,
    completion_callbacks: Arc<AtomicU32>,
    completion_queue: Arc<CompletionQueue>,
    use_counter: u64,
    pick_queued: Option<QueuedPick>,
    picks_in_flight: Vec<InFlightPick>,
    picks_done: Vec<PickSnapshot>,
    pick_counter: u64,
    pick_sender: mpsc::SyncSender<(u64, bool)>,
    pick_receiver: mpsc::Receiver<(u64, bool)>,
}

impl GpuState {
    pub(crate) fn new(
        device: &wgpu::Device,
        _format: wgpu::TextureFormat,
        limits: RenderLimits,
    ) -> Result<Self, String> {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("cirrus point splats"),
            source: wgpu::ShaderSource::Wgsl(include_str!("points.wgsl").into()),
        });
        let uniform_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("cirrus point uniform layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: true,
                        min_binding_size: NonZeroU64::new(std::mem::size_of::<Uniforms>() as u64),
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: NonZeroU64::new(PALETTE_BYTES),
                    },
                    count: None,
                },
            ],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("cirrus point pipeline layout"),
            bind_group_layouts: &[&uniform_layout],
            push_constant_ranges: &[],
        });
        let create_pipeline = |label, fragment, targets: &[Option<wgpu::ColorTargetState>]| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(&pipeline_layout),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some("vertex_main"),
                    compilation_options: Default::default(),
                    buffers: &[wgpu::VertexBufferLayout {
                        array_stride: std::mem::size_of::<GpuPoint>() as u64,
                        step_mode: wgpu::VertexStepMode::Instance,
                        attributes: &POINT_ATTRIBUTES,
                    }],
                },
                primitive: wgpu::PrimitiveState {
                    topology: wgpu::PrimitiveTopology::TriangleList,
                    cull_mode: None,
                    ..Default::default()
                },
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: wgpu::TextureFormat::Depth32Float,
                    depth_write_enabled: true,
                    depth_compare: wgpu::CompareFunction::Less,
                    stencil: Default::default(),
                    bias: Default::default(),
                }),
                multisample: wgpu::MultisampleState::default(),
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some(fragment),
                    compilation_options: Default::default(),
                    targets,
                }),
                multiview: None,
                cache: None,
            })
        };
        let target = |format| {
            Some(wgpu::ColorTargetState {
                format,
                blend: None,
                write_mask: wgpu::ColorWrites::ALL,
            })
        };
        let pipeline = create_pipeline(
            "cirrus point pipeline",
            "fragment_main",
            &[target(wgpu::TextureFormat::Rgba8UnormSrgb)],
        );
        let pick_pipeline = create_pipeline(
            "cirrus pick pipeline",
            "fragment_pick",
            &[
                target(wgpu::TextureFormat::Rg32Uint),
                target(wgpu::TextureFormat::R32Float),
            ],
        );
        let edl_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("cirrus eye-dome lighting"),
            source: wgpu::ShaderSource::Wgsl(include_str!("edl.wgsl").into()),
        });
        let edl_texture = |binding, sample_type| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type,
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        };
        let edl_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("cirrus EDL layout"),
            entries: &[
                edl_texture(0, wgpu::TextureSampleType::Float { filterable: false }),
                edl_texture(1, wgpu::TextureSampleType::Depth),
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: NonZeroU64::new(EDL_UNIFORM_BYTES),
                    },
                    count: None,
                },
            ],
        });
        let edl_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("cirrus EDL pipeline"),
            layout: Some(
                &device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                    label: Some("cirrus EDL pipeline layout"),
                    bind_group_layouts: &[&edl_layout],
                    push_constant_ranges: &[],
                }),
            ),
            vertex: wgpu::VertexState {
                module: &edl_shader,
                entry_point: Some("vertex_main"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: &edl_shader,
                entry_point: Some("fragment_main"),
                compilation_options: Default::default(),
                targets: &[target(wgpu::TextureFormat::Rgba8UnormSrgb)],
            }),
            multiview: None,
            cache: None,
        });
        let uniform_stride = align_up(
            std::mem::size_of::<Uniforms>() as u64,
            u64::from(device.limits().min_uniform_buffer_offset_alignment),
        );
        let gpu_budget = Budget::new(limits.gpu_bytes);
        let uniform_reservation = gpu_budget.reserve(uniform_stride).ok_or_else(|| {
            format!("GPU budget must fit the {uniform_stride}-byte renderer uniform buffer")
        })?;
        let uniform_buffer = create_uniform_buffer(device, uniform_stride);
        let palette = [pack_class_style(DEFAULT_CLASS_STYLE); 256].concat();
        let palette_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("cirrus class palette"),
            size: PALETTE_BYTES,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: true,
        });
        palette_buffer
            .slice(..)
            .get_mapped_range_mut()
            .copy_from_slice(bytemuck::cast_slice(&palette));
        palette_buffer.unmap();
        let uniform_bind_group =
            create_uniform_bind_group(device, &uniform_layout, &uniform_buffer, &palette_buffer);
        let (pick_sender, pick_receiver) = mpsc::sync_channel(PICKS_IN_FLIGHT);
        Ok(Self {
            pipeline,
            pick_pipeline,
            edl_pipeline,
            edl_layout,
            edl: EdlSettings::default(),
            background: [0.015, 0.02, 0.03],
            clear_alpha: 1.0,
            uniform_layout,
            uniform_buffer,
            uniform_bind_group,
            palette_buffer,
            palette,
            palette_dirty: false,
            uniform_reservation: Some(uniform_reservation),
            uniform_stride,
            uniform_capacity: 1,
            uniform_clouds: Vec::new(),
            panes: HashMap::new(),
            uniform_view_revision: 0,
            uniform_metadata_revision: 0,
            uniform_dirty: false,
            targets: None,
            viewport_revision: 0,
            gpu_budget,
            gpu_limit: limits.gpu_bytes,
            cpu_limit: limits.cpu_bytes,
            max_buffer_size: device.limits().max_buffer_size,
            residents: HashMap::new(),
            wanted: HashMap::new(),
            pending: VecDeque::new(),
            upload: None,
            metadata: HashMap::new(),
            metadata_revision: 0,
            submission_resources: Vec::new(),
            retired_bytes: Arc::new(AtomicU64::new(0)),
            staging_bytes: Arc::new(AtomicU64::new(0)),
            viewport_bytes: Arc::new(AtomicU64::new(0)),
            completion_callbacks: Arc::new(AtomicU32::new(0)),
            completion_queue: Arc::new(CompletionQueue::default()),
            use_counter: 0,
            pick_queued: None,
            picks_in_flight: Vec::new(),
            picks_done: Vec::new(),
            pick_counter: 0,
            pick_sender,
            pick_receiver,
        })
    }

    pub(crate) fn set_class_styles(&mut self, styles: &[ClassStyle]) {
        let mut palette = styles
            .iter()
            .copied()
            .flat_map(pack_class_style)
            .collect::<Vec<_>>();
        while palette.len() < 512 {
            palette.extend(pack_class_style(DEFAULT_CLASS_STYLE));
        }
        if palette != self.palette {
            self.palette = palette;
            self.palette_dirty = true;
        }
    }

    /// Queued writes land before the frame's submission, so draw and pick
    /// passes both see the new palette.
    pub(crate) fn write_palette(&mut self, device: &wgpu::Device, queue: &wgpu::Queue) {
        if !std::mem::take(&mut self.palette_dirty) {
            return;
        }
        let bytes = (self.palette.len() * 4) as u64;
        if bytes > self.palette_buffer.size() {
            self.palette_buffer = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("cirrus class palette"),
                size: bytes,
                usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            self.uniform_bind_group = create_uniform_bind_group(
                device,
                &self.uniform_layout,
                &self.uniform_buffer,
                &self.palette_buffer,
            );
        }
        queue.write_buffer(&self.palette_buffer, 0, bytemuck::cast_slice(&self.palette));
    }

    pub(crate) fn set_metadata(&mut self, key: CloudKey, metadata: CloudMetadata) {
        self.metadata.insert(key, metadata);
        self.metadata_revision = self.metadata_revision.wrapping_add(1).max(1);
    }

    /// Slots to upload for `key` with `len` records: its wanted share.
    fn share(&self, key: NodeKey, len: usize) -> usize {
        self.wanted
            .get(&key)
            .map_or(len, |&wanted| upload_share(wanted, len))
    }

    /// Whether `key` is missing, or resident in part with a share smaller
    /// than the selection now wants.
    fn needs_upload(&self, key: NodeKey) -> bool {
        self.residents.get(&key).is_none_or(|resident| {
            resident.partial.as_ref().is_some_and(|decoded| {
                self.share(key, decoded.data.len()) > resident.count as usize
            })
        })
    }

    /// Records the selection's wanted counts and queues partial residents
    /// whose share they outgrew; the old buffer draws until the new one lands.
    pub(crate) fn set_wanted(&mut self, wanted: HashMap<NodeKey, u32>) {
        self.wanted = wanted;
        let outgrown = self
            .residents
            .iter()
            .filter_map(|(key, resident)| {
                resident.partial.clone().filter(|_| self.needs_upload(*key))
            })
            .collect::<Vec<_>>();
        if !outgrown.is_empty() {
            self.enqueue(outgrown);
        }
    }

    pub(crate) fn enqueue(&mut self, decoded: Vec<Arc<DecodedNode>>) {
        for node in decoded {
            let key = node.key;
            if self.needs_upload(key)
                && self
                    .upload
                    .as_ref()
                    .is_none_or(|upload| upload.decoded.key != key)
                && !self.pending.iter().any(|pending| pending.key == key)
            {
                self.pending.push_back(node);
            }
        }
        // Coarse first, so the whole view fills before any region refines.
        self.pending.make_contiguous().sort_by_key(|node| {
            (
                node.key.node.0,
                node.key.cloud.id,
                node.key.cloud.generation,
            )
        });
    }

    pub(crate) fn remove_cloud_id(&mut self, id: u64) {
        let mut clouds = self
            .metadata
            .keys()
            .filter(|key| key.id == id)
            .copied()
            .collect::<Vec<_>>();
        clouds.extend(
            self.residents
                .keys()
                .filter(|key| key.cloud.id == id)
                .map(|key| key.cloud),
        );
        clouds.extend(
            self.pending
                .iter()
                .filter(|node| node.key.cloud.id == id)
                .map(|node| node.key.cloud),
        );
        if let Some(upload) = &self.upload {
            if upload.decoded.key.cloud.id == id {
                clouds.push(upload.decoded.key.cloud);
            }
        }
        clouds.sort_by_key(|key| (key.id, key.generation));
        clouds.dedup();
        for cloud in clouds {
            self.remove_cloud(cloud);
        }
    }

    /// Drops the buffers and queued uploads of `keys` so they upload again.
    pub(crate) fn remove_nodes(&mut self, keys: &HashSet<NodeKey>) {
        self.pending.retain(|node| !keys.contains(&node.key));
        if self
            .upload
            .as_ref()
            .is_some_and(|upload| keys.contains(&upload.decoded.key))
        {
            let upload = self.upload.take().unwrap();
            self.retire_buffer(upload.buffer, upload.reservation, upload.bytes);
        }
        for key in keys {
            self.retire_resident(*key);
        }
    }

    pub(crate) fn remove_cloud(&mut self, cloud: CloudKey) {
        if self.metadata.remove(&cloud).is_some() {
            self.metadata_revision = self.metadata_revision.wrapping_add(1).max(1);
        }
        self.pending.retain(|node| node.key.cloud != cloud);
        if self
            .upload
            .as_ref()
            .is_some_and(|upload| upload.decoded.key.cloud == cloud)
        {
            let upload = self.upload.take().unwrap();
            self.retire_buffer(upload.buffer, upload.reservation, upload.bytes);
        }
        let keys = self
            .residents
            .keys()
            .filter(|key| key.cloud == cloud)
            .copied()
            .collect::<Vec<_>>();
        for key in keys {
            self.retire_resident(key);
        }
    }

    pub(crate) fn upload_frame(
        &mut self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        cpu_budget: &Budget,
        frame_budget: &mut FrameUploadBudget,
        reserved_staging: u64,
    ) -> UploadResult {
        let mut result = UploadResult {
            resident_changed: false,
            release_decoded: Vec::new(),
            retry_decoded: Vec::new(),
            errors: Vec::new(),
        };

        if self.upload.is_none() {
            self.start_next_upload(device, cpu_budget, reserved_staging, &mut result);
        }
        if let Some(upload) = &self.upload {
            // Residents can fill the budget after the destination buffer was
            // admitted; the copies into it still need room of their own.
            let remaining = (upload.len - upload.next_record) as u64 * POINT_BYTES;
            let needed = upload
                .staging_reserve
                .max(reserved_staging)
                .saturating_add(remaining.min(UPLOAD_CHUNK_BYTES));
            self.make_room(needed, &mut result);
        }

        while self.upload.is_some() && frame_budget.time_available() {
            let (remaining, decoded, staging_reserve) = {
                let upload = self.upload.as_ref().unwrap();
                (
                    upload.len - upload.next_record,
                    Arc::clone(&upload.decoded),
                    upload.staging_reserve.max(reserved_staging),
                )
            };
            let records = staging_records(
                remaining,
                cpu_budget.available().saturating_sub(staging_reserve),
                self.gpu_budget.available().saturating_sub(staging_reserve),
            )
            .min((frame_budget.point_bytes_available(staging_reserve) / POINT_BYTES) as usize)
            .min(UPLOAD_CHUNK_RECORDS);
            if records == 0 {
                if cpu_budget.available() < POINT_BYTES.saturating_add(staging_reserve) {
                    self.release_pending_for_cpu(&mut result);
                }
                break;
            }
            let bytes = u64::try_from(records).unwrap() * POINT_BYTES;
            let Some(cpu_reservation) = cpu_budget.reserve(bytes) else {
                break;
            };
            let Some(gpu_reservation) = self.gpu_budget.reserve(bytes) else {
                drop(cpu_reservation);
                break;
            };
            let upload = self.upload.as_mut().unwrap();
            let start = upload.next_record;
            let end = start + records;
            let packed = pack_node_range(&upload.decoded.data, start, end);
            let staging = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("cirrus point staging"),
                size: bytes,
                usage: wgpu::BufferUsages::COPY_SRC,
                mapped_at_creation: true,
            });
            {
                let mut mapped = staging.slice(..).get_mapped_range_mut();
                mapped.copy_from_slice(bytemuck::cast_slice(&packed));
            }
            staging.unmap();
            encoder.copy_buffer_to_buffer(
                &staging,
                0,
                &upload.buffer,
                u64::try_from(start).unwrap() * POINT_BYTES,
                bytes,
            );
            upload.next_record = end;
            frame_budget.uploaded_bytes += bytes;
            self.submission_resources.push(SubmissionResource::Staging {
                _buffer: staging,
                _staged: CompletionCharge::new(&self.staging_bytes, bytes),
                _gpu: gpu_reservation,
                _cpu: cpu_reservation,
                _decoded: decoded,
            });

            if end == upload.len {
                let upload = self.upload.take().unwrap();
                let key = upload.decoded.key;
                let count = u32::try_from(upload.len).unwrap_or(u32::MAX);
                let partial =
                    (upload.len < upload.decoded.data.len()).then(|| Arc::clone(&upload.decoded));
                // A grown share replaces the smaller buffer that drew meanwhile.
                self.retire_resident(key);
                self.residents.insert(
                    key,
                    ResidentNode {
                        buffer: upload.buffer,
                        count,
                        partial,
                        bytes: upload.bytes,
                        reservation: upload.reservation,
                        last_used: self.use_counter,
                    },
                );
                result.resident_changed = true;
                result.release_decoded.push(key);
                if frame_budget.time_available() {
                    self.start_next_upload(device, cpu_budget, reserved_staging, &mut result);
                }
            }
        }
        result
    }

    fn start_next_upload(
        &mut self,
        device: &wgpu::Device,
        cpu_budget: &Budget,
        reserved_staging: u64,
        result: &mut UploadResult,
    ) {
        loop {
            let Some(decoded) = self.pending.pop_front() else {
                return;
            };
            let key = decoded.key;
            if !self.needs_upload(key) {
                continue;
            }
            // The view moved on: uploading would evict nodes it does draw.
            if !self.wanted.is_empty() && !self.wanted.contains_key(&key) {
                result.release_decoded.push(key);
                continue;
            }
            let len = self.share(key, decoded.data.len());
            let Some(bytes) = u64::try_from(len)
                .ok()
                .and_then(|count| count.checked_mul(POINT_BYTES))
            else {
                result
                    .errors
                    .push((key, format!("GPU size overflows for node {}", key.node.0)));
                continue;
            };
            if bytes == 0 {
                result.release_decoded.push(key);
                continue;
            }
            let cloud_count = self
                .residents
                .keys()
                .map(|resident| resident.cloud)
                .chain(std::iter::once(key.cloud))
                .collect::<std::collections::HashSet<_>>()
                .len();
            let uniform_capacity = cloud_count.max(1).next_power_of_two();
            let uniform_resident_bytes = self.uniform_stride * uniform_capacity as u64;
            let replaced_uniform_bytes = if uniform_capacity > self.uniform_capacity {
                self.uniform_stride * self.uniform_capacity as u64
            } else {
                0
            };
            let uniform_staging_bytes = self.uniform_stride * cloud_count as u64;
            if let Err(error) = admit_node(NodeAdmission {
                node_bytes: bytes,
                gpu_limit: self.gpu_limit,
                max_buffer_size: self.max_buffer_size,
                decoded_bytes: decoded.reservation.bytes(),
                cpu_limit: self.cpu_limit,
                uniform_resident_bytes,
                replaced_uniform_bytes,
                uniform_staging_bytes,
            }) {
                let reason = match error {
                    AdmissionError::DeviceBufferLimit => "exceeds device max_buffer_size",
                    AdmissionError::GpuBudgetImpossible => {
                        "leaves no staging record within the GPU budget"
                    }
                    AdmissionError::CpuStagingImpossible => {
                        "leaves no staging record within the CPU budget"
                    }
                };
                result.errors.push((
                    key,
                    format!(
                        "GPU upload for node {} requires {bytes} bytes and {reason}",
                        key.node.0
                    ),
                ));
                continue;
            }
            if uniform_capacity > self.uniform_capacity
                && !self.ensure_uniform_capacity(device, cloud_count)
            {
                self.pending.push_front(decoded);
                if let Some(key) = self.least_recent_resident() {
                    self.retire_resident(key);
                    result.resident_changed = true;
                }
                return;
            }
            let staging_reserve = reserved_staging.max(uniform_staging_bytes);
            if cpu_budget.available() < POINT_BYTES.saturating_add(staging_reserve) {
                self.pending.push_front(decoded);
                self.release_pending_for_cpu(result);
                return;
            }
            if self.gpu_budget.available()
                < bytes
                    .saturating_add(POINT_BYTES)
                    .saturating_add(staging_reserve)
            {
                self.pending.push_front(decoded);
                self.make_room(
                    bytes
                        .saturating_add(bytes.min(UPLOAD_CHUNK_BYTES))
                        .saturating_add(staging_reserve),
                    result,
                );
                return;
            }
            let Some(reservation) = self.gpu_budget.reserve(bytes) else {
                self.pending.push_front(decoded);
                return;
            };
            let buffer = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("cirrus resident points"),
                size: bytes,
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            self.upload = Some(UploadNode {
                decoded,
                buffer,
                reservation,
                len,
                next_record: 0,
                bytes,
                staging_reserve,
            });
            return;
        }
    }

    fn release_pending_for_cpu(&mut self, result: &mut UploadResult) {
        if let Some(node) = self.pending.pop_back() {
            result.retry_decoded.push(node.key);
        }
    }

    /// Marks selected residents as recently used, drawn or not.
    pub(crate) fn mark_used(&mut self, draws: &[DrawNode]) {
        for draw in draws {
            if let Some(resident) = self.residents.get_mut(&draw.key) {
                self.use_counter = self.use_counter.wrapping_add(1);
                resident.last_used = self.use_counter;
            }
        }
    }

    /// Retires least recent residents until `needed` bytes are free or on
    /// their way back through the completion queue, so one frame evicts what
    /// an upload needs and no more.
    fn make_room(&mut self, needed: u64, result: &mut UploadResult) {
        // ponytail: linear scan per victim; keep an ordered index if profiles show it.
        while self
            .gpu_budget
            .available()
            .saturating_add(self.retired_bytes.load(Ordering::Acquire))
            .saturating_add(self.staging_bytes.load(Ordering::Acquire))
            < needed
        {
            let Some(key) = self.least_recent_resident() else {
                break;
            };
            self.retire_resident(key);
            result.resident_changed = true;
        }
    }

    fn least_recent_resident(&self) -> Option<NodeKey> {
        self.residents
            .iter()
            .min_by_key(|(key, node)| (node.last_used, key.cloud.id, key.node.0))
            .map(|(key, _)| *key)
    }

    fn retire_resident(&mut self, key: NodeKey) {
        if let Some(node) = self.residents.remove(&key) {
            self.retire_buffer(node.buffer, node.reservation, node.bytes);
        }
    }

    fn retire_buffer(&mut self, buffer: wgpu::Buffer, reservation: Reservation, bytes: u64) {
        self.submission_resources
            .push(SubmissionResource::RetiredNode {
                _buffer: buffer,
                _reservation: reservation,
                _retired: CompletionCharge::new(&self.retired_bytes, bytes),
            });
    }

    pub(crate) fn ensure_targets(&mut self, device: &wgpu::Device, size: [u32; 2]) {
        if size[0] == 0 || size[1] == 0 {
            return;
        }
        if self.targets.as_ref().is_some_and(|targets| {
            targets.size == size && targets.edl.is_some() == self.edl.enabled
        }) {
            return;
        }
        if let Some(targets) = self.targets.take() {
            self.submission_resources
                .push(SubmissionResource::RetiredTargets {
                    _targets: Box::new(targets),
                });
        }
        let pixels = u64::from(size[0]) * u64::from(size[1]);
        let bytes = pixels * 8 + u64::from(self.edl.enabled) * (pixels * 4 + EDL_UNIFORM_BYTES);
        let extent = wgpu::Extent3d {
            width: size[0],
            height: size[1],
            depth_or_array_layers: 1,
        };
        let color = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("cirrus viewport color"),
            size: extent,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8UnormSrgb,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[wgpu::TextureFormat::Rgba8Unorm],
        });
        let render_view = color.create_view(&wgpu::TextureViewDescriptor {
            label: Some("cirrus viewport sRGB render view"),
            format: Some(wgpu::TextureFormat::Rgba8UnormSrgb),
            ..Default::default()
        });
        let sample_view = color.create_view(&wgpu::TextureViewDescriptor {
            label: Some("cirrus viewport non-sRGB sample view"),
            format: Some(wgpu::TextureFormat::Rgba8Unorm),
            ..Default::default()
        });
        let depth = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("cirrus viewport depth"),
            size: extent,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Depth32Float,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let depth_view = depth.create_view(&wgpu::TextureViewDescriptor::default());
        let edl = self.edl.enabled.then(|| {
            let color = device.create_texture(&wgpu::TextureDescriptor {
                label: Some("cirrus EDL input color"),
                size: extent,
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8UnormSrgb,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                    | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            });
            let view = color.create_view(&wgpu::TextureViewDescriptor::default());
            let uniforms = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("cirrus EDL uniforms"),
                size: EDL_UNIFORM_BYTES,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("cirrus EDL bind group"),
                layout: &self.edl_layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::TextureView(&view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::TextureView(&depth_view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: uniforms.as_entire_binding(),
                    },
                ],
            });
            EdlTarget {
                _color: color,
                view,
                uniforms,
                bind_group,
            }
        });
        self.targets = Some(ViewportTargets {
            _color: color,
            render_view,
            sample_view,
            _depth: depth,
            depth_view,
            edl,
            size,
            _usage: CompletionCharge::new(&self.viewport_bytes, bytes),
        });
        self.viewport_revision = self.viewport_revision.wrapping_add(1).max(1);
    }

    pub(crate) fn render(
        &mut self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        cpu_budget: &Budget,
        frame_budget: &mut FrameUploadBudget,
        frame: FrameView<'_>,
    ) {
        let views = frame
            .clouds
            .iter()
            .map(|view| (view.key, view))
            .collect::<HashMap<_, _>>();
        self.panes = frame
            .clouds
            .iter()
            .filter_map(|view| Some((view.key, view.pane.as_ref()?)))
            .map(|(key, pane)| (key, (pane.x, pane.width)))
            .collect();
        let mut commands = Vec::new();
        let mut frame_clouds = Vec::new();
        let mut cloud_slots = HashMap::new();
        let mut uniforms_incomplete = false;
        for draw in frame.draws {
            if !views.contains_key(&draw.key.cloud) {
                continue;
            }
            if !self.metadata.contains_key(&draw.key.cloud) {
                continue;
            }
            let Some(resident) = self.residents.get_mut(&draw.key) else {
                continue;
            };
            self.use_counter = self.use_counter.wrapping_add(1);
            resident.last_used = self.use_counter;
            let slot_key = (draw.key.cloud, spacing_bits(frame.spacing, draw.key));
            let slot = *cloud_slots.entry(slot_key).or_insert_with(|| {
                let slot = frame_clouds.len();
                frame_clouds.push(slot_key);
                slot
            });
            commands.push((draw.key, draw.count.min(resident.count), slot));
        }
        let cached_revisions_current = self.uniform_view_revision == frame.revision
            && self.uniform_metadata_revision == self.metadata_revision;
        if !self.ensure_uniform_capacity(device, frame_clouds.len()) {
            commands.retain(|(_, _, slot)| {
                cached_revisions_current
                    && self.uniform_clouds.get(*slot) == frame_clouds.get(*slot)
            });
            frame_clouds.truncate(self.uniform_capacity);
            uniforms_incomplete = true;
        }
        if !frame_clouds.is_empty() {
            let total = self.uniform_stride as usize * frame_clouds.len();
            let changed = self.uniform_dirty
                || self.uniform_view_revision != frame.revision
                || self.uniform_metadata_revision != self.metadata_revision
                || self.uniform_clouds != frame_clouds;
            if changed {
                let total = total as u64;
                if !frame_budget.charge_uniform(total) {
                    commands.retain(|(_, _, slot)| {
                        cached_revisions_current
                            && self.uniform_clouds.get(*slot) == frame_clouds.get(*slot)
                    });
                    self.uniform_dirty = true;
                    return self.draw_targets(encoder, &commands);
                }
                let Some(cpu_reservation) = cpu_budget.reserve(total) else {
                    commands.retain(|(_, _, slot)| {
                        cached_revisions_current
                            && self.uniform_clouds.get(*slot) == frame_clouds.get(*slot)
                    });
                    self.uniform_dirty = true;
                    return self.draw_targets(encoder, &commands);
                };
                let Some(gpu_reservation) = self.gpu_budget.reserve(total) else {
                    drop(cpu_reservation);
                    commands.retain(|(_, _, slot)| {
                        cached_revisions_current
                            && self.uniform_clouds.get(*slot) == frame_clouds.get(*slot)
                    });
                    self.uniform_dirty = true;
                    return self.draw_targets(encoder, &commands);
                };
                let mut bytes = vec![0u8; total as usize];
                for (index, (cloud, spacing)) in frame_clouds.iter().enumerate() {
                    let uniform = Uniforms::new(
                        frame.camera,
                        frame.viewport,
                        views[cloud],
                        &self.metadata[cloud],
                        f32::from_bits(*spacing),
                    );
                    let start = index * self.uniform_stride as usize;
                    bytes[start..start + std::mem::size_of::<Uniforms>()]
                        .copy_from_slice(bytemuck::bytes_of(&uniform));
                }
                let staging = device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("cirrus uniform staging"),
                    size: total,
                    usage: wgpu::BufferUsages::COPY_SRC,
                    mapped_at_creation: true,
                });
                {
                    let mut mapped = staging.slice(..).get_mapped_range_mut();
                    mapped.copy_from_slice(&bytes);
                }
                staging.unmap();
                encoder.copy_buffer_to_buffer(&staging, 0, &self.uniform_buffer, 0, total);
                self.submission_resources
                    .push(SubmissionResource::UniformStaging {
                        _buffer: staging,
                        _gpu: gpu_reservation,
                        _cpu: cpu_reservation,
                    });
                self.uniform_clouds = frame_clouds;
                self.uniform_view_revision = frame.revision;
                self.uniform_metadata_revision = self.metadata_revision;
            }
            self.uniform_dirty = uniforms_incomplete;
        } else {
            self.uniform_dirty = false;
        }

        self.draw_targets(encoder, &commands);
    }

    fn draw_targets(&self, encoder: &mut wgpu::CommandEncoder, commands: &[(NodeKey, u32, usize)]) {
        let Some(targets) = &self.targets else {
            return;
        };
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("cirrus viewport pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: targets
                    .edl
                    .as_ref()
                    .map_or(&targets.render_view, |edl| &edl.view),
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color {
                        r: self.background[0],
                        g: self.background[1],
                        b: self.background[2],
                        a: self.clear_alpha,
                    }),
                    store: wgpu::StoreOp::Store,
                },
                depth_slice: None,
            })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &targets.depth_view,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Clear(1.0),
                    store: wgpu::StoreOp::Store,
                }),
                stencil_ops: None,
            }),
            timestamp_writes: None,
            occlusion_query_set: None,
        });
        pass.set_pipeline(&self.pipeline);
        // A column that no longer fits the target (mid-resize) draws nothing.
        let [full, height] = targets.size;
        for command in commands {
            let (x, width) = self
                .panes
                .get(&command.0.cloud)
                .copied()
                .unwrap_or((0, full));
            let width = width.min(full.saturating_sub(x));
            if width == 0 {
                continue;
            }
            pass.set_viewport(x as f32, 0.0, width as f32, height as f32, 0.0, 1.0);
            pass.set_scissor_rect(x, 0, width, height);
            self.encode_points(
                &mut pass,
                &self.uniform_bind_group,
                self.uniform_stride as u32,
                std::slice::from_ref(command),
            );
        }
    }

    /// Draws resident nodes; `slot` picks the uniform at `slot * stride`.
    pub(crate) fn encode_points(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        bind_group: &wgpu::BindGroup,
        stride: u32,
        commands: &[(NodeKey, u32, usize)],
    ) {
        for (key, count, slot) in commands {
            let Some(resident) = self.residents.get(key) else {
                continue;
            };
            pass.set_bind_group(0, bind_group, &[u32::try_from(*slot).unwrap() * stride]);
            pass.set_vertex_buffer(0, resident.buffer.slice(..));
            pass.draw(0..6, 0..*count);
        }
    }

    pub(crate) fn set_background(&mut self, linear_rgb: [f64; 3]) {
        self.background = linear_rgb;
    }

    pub(crate) fn set_clear_alpha(&mut self, alpha: f64) {
        self.clear_alpha = alpha;
    }

    /// Takes effect on the next `ensure_targets`, which adds or drops the EDL target.
    pub(crate) fn set_edl(&mut self, settings: EdlSettings) {
        self.edl = settings;
    }

    /// Shades the point pass into the viewport color target. Skipped when EDL
    /// is off, because the point pass then drew there directly.
    pub(crate) fn encode_edl(
        &self,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        camera: &Camera,
    ) {
        let Some((targets, edl)) = self
            .targets
            .as_ref()
            .and_then(|targets| Some((targets, targets.edl.as_ref()?)))
        else {
            return;
        };
        let (near, far) = camera.depth_range();
        let uniforms = [
            self.edl.strength,
            self.edl.radius,
            (near / far) as f32,
            f32::from(u8::from(camera.projection == Projection::Orthographic)),
        ];
        queue.write_buffer(&edl.uniforms, 0, bytemuck::cast_slice(&uniforms));
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("cirrus EDL pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &targets.render_view,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                },
                depth_slice: None,
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
        });
        pass.set_pipeline(&self.edl_pipeline);
        pass.set_bind_group(0, &edl.bind_group, &[]);
        pass.draw(0..3, 0..1);
    }

    fn ensure_uniform_capacity(&mut self, device: &wgpu::Device, required: usize) -> bool {
        if required <= self.uniform_capacity {
            return true;
        }
        let capacity = required.next_power_of_two();
        let bytes = self.uniform_stride * capacity as u64;
        let Some(reservation) = self.gpu_budget.reserve(bytes) else {
            return false;
        };
        let new_buffer = create_uniform_buffer(device, bytes);
        let old_buffer = std::mem::replace(&mut self.uniform_buffer, new_buffer);
        let old_reservation = self.uniform_reservation.replace(reservation).unwrap();
        let old_bytes = self.uniform_stride * self.uniform_capacity as u64;
        self.uniform_capacity = capacity;
        self.uniform_clouds.clear();
        self.uniform_view_revision = 0;
        self.uniform_metadata_revision = 0;
        self.uniform_bind_group = create_uniform_bind_group(
            device,
            &self.uniform_layout,
            &self.uniform_buffer,
            &self.palette_buffer,
        );
        self.retire_buffer(old_buffer, old_reservation, old_bytes);
        true
    }

    pub(crate) fn resident_count(&self, key: NodeKey) -> Option<u32> {
        self.residents.get(&key).map(|node| node.count)
    }

    pub(crate) fn resident_keys(&self) -> Vec<NodeKey> {
        let mut keys = self.residents.keys().copied().collect::<Vec<_>>();
        keys.sort_by_key(|key| (key.cloud.id, key.cloud.generation, key.node.0));
        keys
    }

    pub(crate) fn uniform_staging_requirement(
        &self,
        draws: &[DrawNode],
        spacing: &HashMap<NodeKey, f32>,
    ) -> u64 {
        let clouds = draws
            .iter()
            .filter(|draw| self.residents.contains_key(&draw.key))
            .map(|draw| (draw.key.cloud, spacing_bits(spacing, draw.key)))
            .collect::<std::collections::HashSet<_>>();
        self.uniform_stride.saturating_mul(clouds.len() as u64)
    }

    /// Freezes the draw packet a click saw. Replacing an unrendered click
    /// completes it as a miss; at most one click waits for a readback slot.
    pub(crate) fn queue_pick(&mut self, request: u64, pixel: [u32; 2], frame: FrameView<'_>) {
        // A click inside a column sees only that column's clouds, through its
        // camera.
        let column = frame
            .clouds
            .iter()
            .filter_map(|view| view.pane.as_ref())
            .find(|pane| (pane.x..pane.x + pane.width).contains(&pixel[0]));
        let (camera, size, local) = match column {
            Some(pane) => (
                &pane.camera,
                [pane.width, frame.viewport[1]],
                [pixel[0] - pane.x, pixel[1]],
            ),
            None => (frame.camera, frame.viewport, pixel),
        };
        let matrix = (crop_to_window(local, size) * camera.view_projection(size)).to_cols_array();
        let view_projection = std::array::from_fn(|column| {
            std::array::from_fn(|row| matrix[column * 4 + row] as f32)
        });
        let mut slots = Vec::new();
        let mut draws = Vec::new();
        let mut uniforms = Vec::new();
        for draw in frame.draws {
            let (Some(view), Some(metadata), Some(resident)) = (
                frame.clouds.iter().find(|view| view.key == draw.key.cloud),
                self.metadata.get(&draw.key.cloud),
                self.residents.get(&draw.key),
            ) else {
                continue;
            };
            if view.pane.as_ref().map(|pane| pane.x) != column.map(|pane| pane.x) {
                continue;
            }
            let mut uniform = Uniforms::new(
                frame.camera,
                frame.viewport,
                view,
                metadata,
                f32::from_bits(spacing_bits(frame.spacing, draw.key)),
            );
            uniform.view_projection = view_projection;
            uniform.viewport = [PICK_WINDOW as f32; 2];
            uniform.pick_slot = [slots.len() as u32, 0];
            let start = uniforms.len();
            uniforms.resize(start + self.uniform_stride as usize, 0);
            uniforms[start..start + std::mem::size_of::<Uniforms>()]
                .copy_from_slice(bytemuck::bytes_of(&uniform));
            slots.push(draw.key);
            draws.push((resident.buffer.clone(), draw.count.min(resident.count)));
        }
        if uniforms.is_empty() {
            uniforms.resize(self.uniform_stride as usize, 0);
        }
        let snapshot = PickSnapshot {
            request,
            camera: frame.camera.clone(),
            viewport: frame.viewport,
            clouds: frame.clouds.to_vec(),
            slots,
        };
        if let Some(replaced) = self.pick_queued.replace(QueuedPick {
            snapshot,
            draws,
            uniforms,
        }) {
            self.picks_done.push(replaced.snapshot);
        }
    }

    /// Renders the queued click into one-pixel ID/depth targets and maps their
    /// readback after submission. Waits while the budgets have no room.
    pub(crate) fn encode_pick(
        &mut self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        cpu_budget: &Budget,
    ) {
        if self.picks_in_flight.len() >= PICKS_IN_FLIGHT {
            return;
        }
        let Some(pick) = self.pick_queued.take() else {
            return;
        };
        let uniform_bytes = pick.uniforms.len() as u64;
        let gpu_bytes = uniform_bytes + PICK_READBACK_BYTES + PICK_TARGET_BYTES;
        if gpu_bytes > self.gpu_limit || uniform_bytes + PICK_READBACK_BYTES > self.cpu_limit {
            self.picks_done.push(pick.snapshot);
            return;
        }
        let Some(cpu) = cpu_budget.reserve(uniform_bytes + PICK_READBACK_BYTES) else {
            self.pick_queued = Some(pick);
            return;
        };
        let Some(gpu) = self.gpu_budget.reserve(gpu_bytes) else {
            drop(cpu);
            if let Some(key) = self.least_recent_resident() {
                self.retire_resident(key);
            }
            self.pick_queued = Some(pick);
            return;
        };

        let size = wgpu::Extent3d {
            width: PICK_WINDOW,
            height: PICK_WINDOW,
            depth_or_array_layers: 1,
        };
        let target = |label, format, usage| {
            device.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size,
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage,
                view_formats: &[],
            })
        };
        let readable = wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC;
        let ids = target("cirrus pick ids", wgpu::TextureFormat::Rg32Uint, readable);
        let depths = target(
            "cirrus pick depths",
            wgpu::TextureFormat::R32Float,
            readable,
        );
        let depth = target(
            "cirrus pick depth test",
            wgpu::TextureFormat::Depth32Float,
            wgpu::TextureUsages::RENDER_ATTACHMENT,
        );
        let uniform_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("cirrus pick uniforms"),
            size: uniform_bytes,
            usage: wgpu::BufferUsages::UNIFORM,
            mapped_at_creation: true,
        });
        uniform_buffer
            .slice(..)
            .get_mapped_range_mut()
            .copy_from_slice(&pick.uniforms);
        uniform_buffer.unmap();
        let bind_group = create_uniform_bind_group(
            device,
            &self.uniform_layout,
            &uniform_buffer,
            &self.palette_buffer,
        );
        let readback = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("cirrus pick readback"),
            size: PICK_READBACK_BYTES,
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        {
            let ids_view = ids.create_view(&Default::default());
            let depths_view = depths.create_view(&Default::default());
            let depth_view = depth.create_view(&Default::default());
            let attachment = |view, clear| {
                Some(wgpu::RenderPassColorAttachment {
                    view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(clear),
                        store: wgpu::StoreOp::Store,
                    },
                    depth_slice: None,
                })
            };
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("cirrus pick pass"),
                color_attachments: &[
                    attachment(
                        &ids_view,
                        wgpu::Color {
                            r: f64::from(u32::MAX),
                            g: f64::from(u32::MAX),
                            b: 0.0,
                            a: 0.0,
                        },
                    ),
                    attachment(
                        &depths_view,
                        wgpu::Color {
                            r: 1.0,
                            g: 0.0,
                            b: 0.0,
                            a: 0.0,
                        },
                    ),
                ],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &depth_view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Discard,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
            });
            pass.set_pipeline(&self.pick_pipeline);
            for (slot, (buffer, count)) in pick.draws.iter().enumerate() {
                pass.set_bind_group(
                    0,
                    &bind_group,
                    &[u32::try_from(slot as u64 * self.uniform_stride).unwrap()],
                );
                pass.set_vertex_buffer(0, buffer.slice(..));
                pass.draw(0..6, 0..*count);
            }
        }
        for (texture, offset) in [(&ids, 0), (&depths, PICK_READBACK_BYTES / 2)] {
            encoder.copy_texture_to_buffer(
                wgpu::TexelCopyTextureInfo {
                    texture,
                    mip_level: 0,
                    origin: wgpu::Origin3d::ZERO,
                    aspect: wgpu::TextureAspect::All,
                },
                wgpu::TexelCopyBufferInfo {
                    buffer: &readback,
                    layout: wgpu::TexelCopyBufferLayout {
                        offset,
                        bytes_per_row: Some(PICK_ROW_BYTES as u32),
                        rows_per_image: Some(PICK_WINDOW),
                    },
                },
                size,
            );
        }
        let id = self.pick_counter;
        self.pick_counter = self.pick_counter.wrapping_add(1);
        let sender = self.pick_sender.clone();
        encoder.map_buffer_on_submit(&readback, wgpu::MapMode::Read, .., move |result| {
            let _ = sender.try_send((id, result.is_ok()));
        });
        self.picks_in_flight.push(InFlightPick {
            id,
            snapshot: pick.snapshot,
            readback,
            _draws: pick.draws.into_iter().map(|(buffer, _)| buffer).collect(),
            _uniforms: uniform_buffer,
            _targets: [ids, depths, depth],
            _gpu: gpu,
            _cpu: cpu,
        });
    }

    /// Finished clicks with their decoded hit. Mappings, targets and budget
    /// reservations are released here, whatever the outcome.
    pub(crate) fn completed_picks(&mut self) -> Vec<(PickSnapshot, Option<PickId>)> {
        let mut done = std::mem::take(&mut self.picks_done)
            .into_iter()
            .map(|snapshot| (snapshot, None))
            .collect::<Vec<_>>();
        while let Ok((id, mapped)) = self.pick_receiver.try_recv() {
            let Some(index) = self.picks_in_flight.iter().position(|pick| pick.id == id) else {
                continue;
            };
            let pick = self.picks_in_flight.swap_remove(index);
            let hit = if mapped {
                let hit = {
                    let bytes = pick.readback.slice(..).get_mapped_range();
                    let word = |offset: usize| {
                        u32::from_le_bytes(bytes[offset..offset + 4].try_into().unwrap())
                    };
                    let (row, depths) = (PICK_ROW_BYTES as usize, PICK_READBACK_BYTES as usize / 2);
                    let window = PICK_WINDOW as usize;
                    nearest_hit((0..window * window).map(|index| {
                        let (x, y) = (index % window, index / window);
                        let id = y * row + x * 8;
                        let depth = depths + y * row + x * 4;
                        ([word(id), word(id + 4)], f32::from_bits(word(depth)))
                    }))
                };
                pick.readback.unmap();
                hit
            } else {
                None
            };
            done.push((pick.snapshot, hit));
        }
        done
    }

    pub(crate) fn pending_uploads(&self) -> u32 {
        u32::try_from(self.pending.len())
            .unwrap_or(u32::MAX)
            .saturating_add(u32::from(self.upload.is_some()))
            .saturating_add(u32::from(self.uniform_dirty))
            .saturating_add(self.completion_callbacks.load(Ordering::Acquire))
            .saturating_add(self.completion_queue.pending())
            .saturating_add(u32::from(!self.submission_resources.is_empty()))
            .saturating_add(self.picks_in_flight.len() as u32)
            .saturating_add(self.picks_done.len() as u32)
            .saturating_add(u32::from(self.pick_queued.is_some()))
    }

    pub(crate) fn gpu_bytes(&self) -> u64 {
        self.gpu_budget.used()
    }

    pub(crate) fn retired_gpu_bytes(&self) -> u64 {
        self.retired_bytes.load(Ordering::Acquire)
    }

    pub(crate) fn viewport_bytes(&self) -> u64 {
        self.viewport_bytes.load(Ordering::Acquire)
    }

    pub(crate) fn color_texture(&self) -> Option<&wgpu::Texture> {
        self.targets.as_ref().map(|targets| &targets._color)
    }

    pub(crate) fn color_view(&self) -> Option<&wgpu::TextureView> {
        self.targets.as_ref().map(|targets| &targets.sample_view)
    }

    pub(crate) fn viewport_revision(&self) -> u64 {
        self.viewport_revision
    }

    pub(crate) fn drain_completions(&self) -> usize {
        self.completion_queue.drain_bounded()
    }

    pub(crate) fn after_submit(&mut self, queue: &wgpu::Queue) {
        if self.submission_resources.is_empty() {
            return;
        }
        let resources = std::mem::take(&mut self.submission_resources);
        self.completion_callbacks.fetch_add(1, Ordering::AcqRel);
        let callbacks = Arc::clone(&self.completion_callbacks);
        let completions = Arc::clone(&self.completion_queue);
        queue.on_submitted_work_done(move || {
            completions.enqueue(resources);
            callbacks.fetch_sub(1, Ordering::AcqRel);
        });
    }
}

/// Adaptive spacing of a node as uniform-ready bits; 0.0 means fixed size.
fn spacing_bits(spacing: &HashMap<NodeKey, f32>, key: NodeKey) -> u32 {
    spacing.get(&key).copied().unwrap_or(0.0).to_bits()
}

impl Uniforms {
    pub(crate) fn new(
        camera: &Camera,
        viewport: [u32; 2],
        view: &CloudView,
        metadata: &CloudMetadata,
        spacing: f32,
    ) -> Self {
        let (camera, viewport) = view.lens(camera, viewport);
        let matrix = camera.view_projection(viewport).to_cols_array();
        let (_, view_matrix) = camera.projection_view(viewport);
        let orthographic = f32::from(u8::from(camera.projection == Projection::Orthographic));
        let view_rows = std::array::from_fn(|row| {
            let r = view_matrix.row(row);
            [
                r.x as f32,
                r.y as f32,
                r.z as f32,
                if row == 0 { orthographic } else { 0.0 },
            ]
        });
        let view_projection = std::array::from_fn(|column| {
            std::array::from_fn(|row| matrix[column * 4 + row] as f32)
        });
        let scale = view.transform.scale;
        let x = view.transform.rotation * DVec3::X * scale;
        let y = view.transform.rotation * DVec3::Y * scale;
        let z = view.transform.rotation * DVec3::Z * scale;
        let base =
            DVec3::from_array(metadata.offset) + view.transform.pivot + view.transform.translation;
        let base_relative = base - camera.origin();
        let (elevation_min, elevation_span) = elevation_range_relative(
            metadata.offset,
            metadata.bounds_min,
            metadata.bounds_max,
            view.transform.pivot,
            view.transform.rotation,
            view.transform.translation,
            scale,
        );
        let mode_of = |color| match color {
            ColorMode::Rgb => (0, [1.0, 1.0, 1.0], [0.0; 2]),
            ColorMode::Intensity => (1, [1.0, 1.0, 1.0], [0.0; 2]),
            ColorMode::Elevation => (2, [1.0, 1.0, 1.0], [0.0; 2]),
            ColorMode::Uniform(color) => (3, color, [0.0; 2]),
            ColorMode::Classification => (4, [1.0, 1.0, 1.0], [0.0; 2]),
            ColorMode::Scalar { low, high, .. } => (5, [1.0, 1.0, 1.0], [low, high]),
        };
        let ramp_of = |color| match color {
            ColorMode::Scalar { ramp, .. } => ramp,
            _ => ScalarRamp::default(),
        };
        let (mode, uniform_color, clamp) = mode_of(view.color);
        let (from, weight) = view.color_from.unwrap_or((view.color, 1.0));
        let (from_mode, from_color, from_clamp) = mode_of(from);
        let mut ramp = [[0.0; 4]; 10];
        for (slot, stop) in ramp_of(view.color)
            .stops()
            .into_iter()
            .chain(ramp_of(from).stops())
            .enumerate()
        {
            let [r, g, b] = stop.map(|v| f32::from(v) / 255.0);
            ramp[slot] = [r, g, b, 1.0];
        }
        let mut fade = [view.fade, 1.0, 1.0, 1.0];
        // Mode per box: 0 off, 1 keeps the inside, 2 keeps the outside.
        let local_to_world = view
            .transform
            .local_to_world_matrix(DVec3::from_array(metadata.offset));
        let mut clip_rows = [[0.0; 4]; 9];
        let mut clip_mode = 0;
        for (slot, (clip, to_frame)) in [
            (view.clip, glam::DMat4::IDENTITY),
            (view.scene_clip, local_to_world),
            (view.section_clip, local_to_world),
        ]
        .into_iter()
        .enumerate()
        {
            if let Some(clip) = clip.filter(|clip| clip.active) {
                fade[slot + 1] = clip.fade;
                let frame = clip.frame(to_frame);
                for (row, values) in frame.rows.iter().enumerate() {
                    clip_rows[slot * 3 + row] = values.map(|value| value as f32);
                }
                clip_mode |= (if clip.keep_inside { 1 } else { 2 }) << (2 * slot);
            }
        }
        // Bit 6: the section slab dims its outside instead of hiding it.
        if view.section_dim && clip_mode >> 4 != 0 {
            clip_mode |= 1 << 6;
        }
        // Bit 7: scalar points without a colour on the ramp are hidden.
        if let ColorMode::Scalar {
            hide_outside: true, ..
        } = view.color
        {
            clip_mode |= 1 << 7;
        }
        let point_size = if view.point_size.is_finite() {
            view.point_size.clamp(1.0, 256.0)
        } else {
            1.0
        };
        Self {
            view_projection,
            rotation_0: [x.x as f32, y.x as f32, z.x as f32, 0.0],
            rotation_1: [x.y as f32, y.y as f32, z.y as f32, 0.0],
            rotation_2: [x.z as f32, y.z as f32, z.z as f32, 0.0],
            base_relative: [
                base_relative.x as f32,
                base_relative.y as f32,
                base_relative.z as f32,
                spacing * scale as f32,
            ],
            pivot_point_size: [
                view.transform.pivot.x as f32,
                view.transform.pivot.y as f32,
                view.transform.pivot.z as f32,
                point_size,
            ],
            viewport: [viewport[0].max(1) as f32, viewport[1].max(1) as f32],
            pick_slot: [0; 2],
            uniform_color: [
                uniform_color[0].clamp(0.0, 1.0),
                uniform_color[1].clamp(0.0, 1.0),
                uniform_color[2].clamp(0.0, 1.0),
                1.0,
            ],
            intensity_range: [
                metadata.intensity_range[0],
                metadata.intensity_range[1],
                clamp[0],
                clamp[1],
            ],
            elevation: [
                (elevation_min - camera.origin().z) as f32,
                elevation_span as f32,
                0.0,
                0.0,
            ],
            clip_rows,
            flags: [
                mode,
                u32::from(metadata.has_rgb),
                u32::from(metadata.has_intensity),
                clip_mode,
            ],
            view_rows,
            light: [[0.0; 4]; 3],
            fade,
            blend_color: [
                from_color[0].clamp(0.0, 1.0),
                from_color[1].clamp(0.0, 1.0),
                from_color[2].clamp(0.0, 1.0),
                weight,
            ],
            blend_flags: [
                from_mode,
                view.key.id as u32,
                from_clamp[0].to_bits(),
                from_clamp[1].to_bits(),
            ],
            ramp,
        }
    }
}

pub(crate) fn create_uniform_buffer(device: &wgpu::Device, size: u64) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("cirrus point uniforms"),
        size,
        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

pub(crate) fn create_uniform_bind_group(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    buffer: &wgpu::Buffer,
    palette: &wgpu::Buffer,
) -> wgpu::BindGroup {
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("cirrus point uniforms"),
        layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                    buffer,
                    offset: 0,
                    size: NonZeroU64::new(std::mem::size_of::<Uniforms>() as u64),
                }),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: palette.as_entire_binding(),
            },
        ],
    })
}

/// Style of class indices the scene has not set: visible grey.
const DEFAULT_CLASS_STYLE: ClassStyle = ClassStyle {
    color: [170; 3],
    visible: true,
    highlight: false,
    fade: 1.0,
};

/// `0xVVBBGGRR`, where the top byte is 0 hidden, 1 visible, 2 visible and
/// highlighted, then the fade's bits.
fn pack_class_style(style: ClassStyle) -> [u32; 2] {
    let [r, g, b] = style.color;
    let top = if style.visible {
        1 + u32::from(style.highlight)
    } else {
        0
    };
    [
        top << 24 | u32::from(b) << 16 | u32::from(g) << 8 | u32::from(r),
        style.fade.to_bits(),
    ]
}

fn align_up(value: u64, alignment: u64) -> u64 {
    value.div_ceil(alignment) * alignment
}

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Pod, Zeroable)]
pub struct GpuPoint {
    /// Cloud-local position relative to `Metadata::offset`.
    pub position: [f32; 3],
    pub record_index: u32,
    /// Gamma-encoded normalized RGB plus raw intensity. The shader converts
    /// display colors to linear before writing the sRGB render target. The
    /// intensity slot holds the scalar overlay's value while one is installed.
    pub rgb_intensity: [f32; 4],
    /// Class index: the edit overlay's when set, else the LAS code, 0 when
    /// the cloud has none.
    pub class_index: u32,
    /// Octahedral normal, x and y as unorm16 in 1..=65535; 0 means none (R72).
    pub normal: u32,
}

/// Octahedral encoding of `n` (any length) as two unorm16 in 1..=65535, x in
/// the low half. A zero or non-finite vector packs to 0, "no normal".
pub fn pack_normal(n: [f32; 3]) -> u32 {
    let l1 = n[0].abs() + n[1].abs() + n[2].abs();
    if !l1.is_finite() || l1 == 0.0 {
        return 0;
    }
    let (mut x, mut y) = (n[0] / l1, n[1] / l1);
    if n[2] < 0.0 {
        (x, y) = ((1.0 - y.abs()) * x.signum(), (1.0 - x.abs()) * y.signum());
    }
    let unorm = |v: f32| ((v.clamp(-1.0, 1.0) * 0.5 + 0.5) * 65_534.0).round() as u32 + 1;
    unorm(x) | unorm(y) << 16
}

/// Inverse of `pack_normal`: a unit vector, or `None` for 0.
pub fn unpack_normal(packed: u32) -> Option<[f32; 3]> {
    if packed == 0 {
        return None;
    }
    let signed = |u: u32| (u.max(1) - 1) as f32 / 65_534.0 * 2.0 - 1.0;
    let (x, y) = (signed(packed & 0xffff), signed(packed >> 16));
    let z = 1.0 - x.abs() - y.abs();
    let t = (-z).max(0.0);
    let (x, y) = (x - t * x.signum(), y - t * y.signum());
    let length = (x * x + y * y + z * z).sqrt();
    Some([x / length, y / length, z / length])
}

pub fn pack_node(data: &NodeData) -> Vec<GpuPoint> {
    pack_node_range(data, 0, data.len())
}

/// Slots to upload for a node of `len` records when `wanted` are drawn: the
/// wanted count rounded up to 1/8, 1/4, 1/2 or all of the node, all from 3/4
/// up, so a share grows at most three times while the view zooms in.
fn upload_share(wanted: u32, len: usize) -> usize {
    let wanted = wanted as usize;
    if wanted * 4 >= len * 3 {
        return len;
    }
    [8, 4, 2]
        .into_iter()
        .map(|divisor| len.div_ceil(divisor))
        .find(|&share| share >= wanted)
        .unwrap_or(len)
        .max(1)
        .min(len)
}

/// Golden-ratio stride, coprime with `len`, for `spread_record`.
fn spread_stride(len: usize) -> usize {
    let mut stride = ((len as f64 * 0.618_033_988_749_895).round() as usize).max(1);
    while gcd(stride, len) != 1 {
        stride += 1;
    }
    stride
}

fn gcd(mut a: usize, mut b: usize) -> usize {
    while b != 0 {
        (a, b) = (b, a % b);
    }
    a
}

/// Record stored at buffer `slot` of a node of `len` points. Node records are
/// in spatial order, and selection may draw only a prefix of a node's slots,
/// so slots walk the records by a golden-ratio stride: any prefix is an even
/// sample of the whole node. The map is a bijection on `0..len`.
fn spread_record(slot: usize, len: usize, stride: usize) -> usize {
    ((slot as u128 * stride as u128) % len as u128) as usize
}

pub(crate) fn pack_node_range(data: &NodeData, start: usize, end: usize) -> Vec<GpuPoint> {
    let len = data.positions.len();
    let stride = spread_stride(len);
    (start..end)
        .map(|slot| {
            let index = spread_record(slot, len, stride);
            let position = &data.positions[index];
            let rgb = data
                .rgb
                .as_ref()
                .and_then(|values| values.get(index))
                .copied()
                .unwrap_or([0; 3]);
            let intensity = match &data.scalar {
                Some(values) => values.get(index).copied().unwrap_or(f32::NAN),
                None => data
                    .intensity
                    .as_ref()
                    .and_then(|values| values.get(index))
                    .map_or(0.0, |&value| f32::from(value)),
            };
            let class_index = match &data.class_override {
                Some(classes) => classes.get(index).copied().unwrap_or(0),
                None => data
                    .classification
                    .as_ref()
                    .and_then(|values| values.get(index))
                    .map_or(0, |&code| u32::from(code)),
            };
            let normal = data
                .normals
                .as_ref()
                .and_then(|values| values.get(index))
                .map_or(0, |&n| pack_normal(n));
            GpuPoint {
                position: *position,
                record_index: u32::try_from(index).expect("node record index exceeds u32"),
                rgb_intensity: [
                    f32::from(rgb[0]) / 65_535.0,
                    f32::from(rgb[1]) / 65_535.0,
                    f32::from(rgb[2]) / 65_535.0,
                    intensity,
                ],
                class_index,
                normal,
            }
        })
        .collect()
}

pub fn normalize_intensity(value: f32, range: [f32; 2]) -> f32 {
    let span = range[1] - range[0];
    if !span.is_finite() || span <= 0.0 {
        0.5
    } else {
        ((value - range[0]) / span).clamp(0.0, 1.0)
    }
}

pub(crate) fn elevation_range_relative(
    offset: [f64; 3],
    bounds_min: [f64; 3],
    bounds_max: [f64; 3],
    pivot: DVec3,
    rotation: DQuat,
    translation: DVec3,
    scale: f64,
) -> (f64, f64) {
    let offset = DVec3::from_array(offset);
    let base = offset + pivot + translation;
    let mut min = f64::INFINITY;
    let mut max = f64::NEG_INFINITY;
    for x in [bounds_min[0], bounds_max[0]] {
        for y in [bounds_min[1], bounds_max[1]] {
            for z in [bounds_min[2], bounds_max[2]] {
                let relative = scale * (rotation * (DVec3::new(x, y, z) - pivot));
                min = min.min(relative.z);
                max = max.max(relative.z);
            }
        }
    }
    (base.z + min, (max - min).max(0.0))
}

#[cfg(test)]
mod tests {
    use super::{
        admit_node, elevation_range_relative, pack_class_style, staging_records, AdmissionError,
        CloudMetadata, GpuState, NodeAdmission,
    };
    use crate::budget::Budget;
    use crate::streaming::DecodedNode;
    use crate::{
        Camera, ClassStyle, CloudKey, CloudView, ColorMode, DrawNode, EdlSettings, NodeKey,
        Projection, RenderLimits, ScalarRamp, Transform,
    };
    use cirrus_core::{NodeData, NodeId};
    use glam::{DQuat, DVec3};
    use std::collections::HashMap;
    use std::f64::consts::{FRAC_PI_2, FRAC_PI_4};
    use std::sync::Arc;

    fn angle_degrees(a: [f32; 3], b: [f32; 3]) -> f64 {
        let a = DVec3::from_array(a.map(f64::from));
        let b = DVec3::from_array(b.map(f64::from));
        a.cross(b).length().atan2(a.dot(b)).to_degrees()
    }

    #[test]
    fn normal_packing_round_trips() {
        // Golden-angle spiral: 1 000 well-spread unit vectors.
        for i in 0..1_000 {
            let z = 1.0 - (i as f32 + 0.5) / 500.0;
            let r = (1.0 - z * z).sqrt();
            let phi = i as f32 * 2.399_963;
            let n = [r * phi.cos(), r * phi.sin(), z];
            let packed = super::pack_normal(n);
            assert_ne!(packed, 0, "{n:?} packs to the no-normal sentinel");
            let back = super::unpack_normal(packed).unwrap();
            assert!(angle_degrees(back, n) < 0.01, "{n:?} -> {back:?}");
        }
        for axis in [
            [0.0, 0.0, 1.0],
            [0.0, 0.0, -1.0],
            [1.0, 0.0, 0.0],
            [-1.0, 0.0, 0.0],
            [0.0, 1.0, 0.0],
            [0.0, -1.0, 0.0],
        ] {
            let packed = super::pack_normal(axis);
            assert_ne!(packed, 0);
            let back = super::unpack_normal(packed).unwrap();
            for (a, b) in back.iter().zip(axis) {
                assert!((a - b).abs() < 1e-4, "{axis:?} -> {back:?}");
            }
        }
        assert_eq!(super::pack_normal([0.0; 3]), 0);
        assert_eq!(super::pack_normal([f32::NAN, 0.0, 1.0]), 0);
        assert_eq!(super::unpack_normal(0), None);
    }

    #[test]
    fn gpu_point_is_four_bytes_larger() {
        // 36 bytes before normals.
        assert_eq!(std::mem::size_of::<super::GpuPoint>(), 36 + 4);
    }

    #[test]
    fn old_octree_uploads_without_normals() {
        let data = NodeData {
            positions: vec![[0.0; 3], [1.0; 3]],
            ..NodeData::default()
        };
        assert!(super::pack_node(&data).iter().all(|p| p.normal == 0));
        let data = NodeData {
            normals: Some(vec![[0.0, 0.0, 1.0], [0.0; 3]]),
            ..data
        };
        let packed = super::pack_node(&data);
        let normals: Vec<u32> = packed.iter().map(|p| p.normal).collect();
        assert!(normals.contains(&super::pack_normal([0.0, 0.0, 1.0])));
        assert!(normals.contains(&0));
    }

    #[test]
    fn pack_class_style_marks_highlight() {
        let top = |visible, highlight| {
            let style = ClassStyle {
                color: [1, 2, 3],
                visible,
                highlight,
                fade: 1.0,
            };
            pack_class_style(style)[0] >> 24
        };
        assert_eq!(top(true, false), 1);
        assert_eq!(top(true, true), 2);
        assert_eq!(top(false, true), 0);
    }

    #[test]
    fn elevation_bounds_ignore_the_octree_cube_and_outliers() {
        let metadata: cirrus_core::format::metadata::Metadata =
            serde_json::from_value(serde_json::json!({
                "version": "2.0",
                "points": 100,
                "hierarchy": {"firstChunkSize": 22, "stepSize": 5, "depth": 1},
                "offset": [10.0, 20.0, 30.0],
                "scale": [0.001, 0.001, 0.001],
                "spacing": 1.0,
                "boundingBox": {"min": [10.0, 20.0, 30.0], "max": [110.0, 120.0, 130.0]},
                "encoding": "DEFAULT",
                "attributes": [{
                    "name": "position", "size": 12, "numElements": 3, "elementSize": 4,
                    "type": "int32", "min": [11.0, 22.0, 33.0], "max": [50.0, 60.0, 90.0]
                }]
            }))
            .unwrap();
        // 98 building points 5..=102 dm high and one stray at each end.
        let mut root: Vec<[f32; 3]> = (5..103).map(|i| [1.0, 2.0, i as f32 / 10.0]).collect();
        root.push([1.0, 2.0, -50.0]);
        root.push([1.0, 2.0, 55.0]);
        let z = |root: &[[f32; 3]]| {
            let bounds = CloudMetadata::from_metadata(&metadata, root);
            [bounds.bounds_min[2], bounds.bounds_max[2]].map(|v| (v * 10.0).round() / 10.0)
        };
        assert_eq!(z(&root), [0.6, 10.1]);
        // No root sample, or a flat one: the tight extent, never the cube.
        assert_eq!(z(&[]), [3.0, 60.0]);
        assert_eq!(z(&[[1.0, 2.0, 4.0]; 3]), [3.0, 60.0]);
    }

    #[test]
    fn elevation_range_keeps_local_gradient_at_large_global_offset() {
        let rotation = DQuat::from_rotation_x(std::f64::consts::FRAC_PI_2);
        let (origin, span) = elevation_range_relative(
            [1.0e12, 2.0e12, 3.0e12],
            [-2.0, -1.0, -3.0],
            [2.0, 1.0, 3.0],
            DVec3::ZERO,
            rotation,
            DVec3::ZERO,
            1.0,
        );

        assert!(origin.is_finite());
        assert!(
            (span - 2.0).abs() < 1.0e-9,
            "rotation maps local Y extent to world Z"
        );
    }

    #[test]
    fn elevation_uniform_subtracts_large_origin_before_narrowing() {
        let offset = DVec3::new(1.0e12, 2.0e12, 3.0e12);
        let metadata = CloudMetadata {
            offset: offset.to_array(),
            bounds_min: [-1.0, -1.0, 0.0],
            bounds_max: [1.0, 1.0, 2.0],
            intensity_range: [0.0, 1.0],
            has_rgb: false,
            has_intensity: false,
        };
        let camera = Camera {
            target: offset,
            yaw: -FRAC_PI_2,
            pitch: FRAC_PI_2,
            distance: 5.0,
            vertical_fov: FRAC_PI_4,
            ortho_height: 2.0,
            projection: Projection::Orthographic,
            dolly_below: 0.0,
        };
        let mut view = test_view(ColorMode::Elevation, 4.0);
        view.transform = Transform::identity(DVec3::ZERO);

        let uniforms = super::Uniforms::new(&camera, [64, 64], &view, &metadata, 0.0);

        assert!((uniforms.elevation[0] + 5.0).abs() < 0.001);
        assert_eq!(uniforms.elevation[1], 2.0);
    }

    #[test]
    fn uniforms_scale_rows_spacing_and_elevation() {
        let offset = DVec3::new(1.0e12, 2.0e12, 3.0e12);
        let metadata = CloudMetadata {
            offset: offset.to_array(),
            bounds_min: [-1.0, -1.0, 0.0],
            bounds_max: [1.0, 1.0, 2.0],
            intensity_range: [0.0, 1.0],
            has_rgb: false,
            has_intensity: false,
        };
        let mut camera = test_camera(Projection::Orthographic);
        camera.target = offset;
        let mut view = test_view(ColorMode::Elevation, 4.0);
        view.transform.scale = 2.0;

        let uniforms = super::Uniforms::new(&camera, [64, 64], &view, &metadata, 0.5);

        assert_eq!(uniforms.rotation_0, [2.0, 0.0, 0.0, 0.0]);
        assert_eq!(uniforms.base_relative[3], 1.0);
        assert_eq!(uniforms.elevation[1], 4.0);
    }

    #[test]
    fn upload_share_rounds_up_to_an_eighth_quarter_half_or_whole() {
        use super::upload_share;
        assert_eq!(upload_share(100, 1_000), 125);
        assert_eq!(upload_share(125, 1_000), 125);
        assert_eq!(upload_share(126, 1_000), 250);
        assert_eq!(upload_share(400, 1_000), 500);
        assert_eq!(upload_share(600, 1_000), 1_000);
        assert_eq!(upload_share(749, 1_000), 1_000);
        assert_eq!(upload_share(5_000, 1_000), 1_000);
        assert_eq!(upload_share(0, 1_000), 125);
        assert_eq!(upload_share(1, 3), 1);
        assert_eq!(upload_share(0, 0), 0);
    }

    #[test]
    fn spread_record_is_a_bijection_and_any_prefix_is_an_even_sample() {
        for len in [1, 2, 3, 10, 97, 1_000, 4_096, 20_000] {
            let stride = super::spread_stride(len);
            let mut seen = vec![false; len];
            for slot in 0..len {
                let record = super::spread_record(slot, len, stride);
                assert!(!seen[record], "len {len}: record {record} twice");
                seen[record] = true;
            }
            if len >= 1_000 {
                // A 10 % prefix touches every tenth of the record range.
                let mut tenths = [false; 10];
                for slot in 0..len / 10 {
                    tenths[super::spread_record(slot, len, stride) * 10 / len] = true;
                }
                assert!(tenths.iter().all(|&hit| hit), "len {len}");
            }
        }
    }

    #[test]
    fn pack_node_range_copies_class_index() {
        let data = NodeData {
            positions: vec![[0.0; 3]; 2],
            classification: Some(vec![2, 6]),
            ..NodeData::default()
        };
        let classes = |data: &NodeData| -> Vec<u32> {
            super::pack_node_range(data, 0, 2)
                .iter()
                .map(|point| point.class_index)
                .collect()
        };
        assert_eq!(classes(&data), [2, 6]);
        let unclassified = NodeData {
            classification: None,
            ..data
        };
        assert_eq!(classes(&unclassified), [0, 0]);
    }

    #[test]
    fn pack_node_range_prefers_class_override() {
        let data = NodeData {
            positions: vec![[0.0; 3]; 2],
            classification: Some(vec![2, 6]),
            class_override: Some(vec![280, 2]),
            ..NodeData::default()
        };
        let classes = super::pack_node_range(&data, 0, 2)
            .iter()
            .map(|point| point.class_index)
            .collect::<Vec<_>>();
        assert_eq!(classes, [280, 2]);
    }

    #[test]
    fn pack_node_range_copies_scalar() {
        let scalar = [0.5, f32::NAN, -2.0];
        let data = NodeData {
            positions: vec![[0.0; 3]; 3],
            intensity: Some(vec![7, 8, 9]),
            scalar: Some(scalar.to_vec()),
            ..NodeData::default()
        };
        for point in super::pack_node_range(&data, 0, 3) {
            let want = scalar[point.record_index as usize];
            assert_eq!(point.rgb_intensity[3].to_bits(), want.to_bits());
        }
        let raw = NodeData {
            scalar: None,
            ..data
        };
        for point in super::pack_node_range(&raw, 0, 3) {
            assert_eq!(point.rgb_intensity[3], 7.0 + point.record_index as f32);
        }
    }

    #[test]
    fn classification_mode_sets_flag_four() {
        let uniforms = super::Uniforms::new(
            &test_camera(Projection::Orthographic),
            [64, 64],
            &test_view(ColorMode::Classification, 4.0),
            &test_metadata([0.0, 1.0]),
            0.0,
        );
        assert_eq!(uniforms.flags[0], 4);
    }

    #[test]
    fn scalar_mode_sets_flag_five_and_clamp() {
        let uniforms = super::Uniforms::new(
            &test_camera(Projection::Orthographic),
            [64, 64],
            &test_view(
                ColorMode::Scalar {
                    low: -0.01,
                    high: 0.03,
                    ramp: ScalarRamp::Viridis,
                    hide_outside: true,
                },
                4.0,
            ),
            &test_metadata([0.0, 1.0]),
            0.0,
        );
        assert_eq!(uniforms.flags[0], 5);
        assert_eq!(uniforms.flags[3] & (1 << 7), 1 << 7);
        assert_eq!(uniforms.intensity_range[2], -0.01);
        assert_eq!(uniforms.intensity_range[3], 0.03);
        let [r, g, b] = ScalarRamp::Viridis.stops()[4].map(|v| f32::from(v) / 255.0);
        assert_eq!(uniforms.ramp[4], [r, g, b, 1.0]);
    }

    #[test]
    fn scalar_blend_carries_the_previous_clamp_and_ramp() {
        let mut view = test_view(ColorMode::Rgb, 4.0);
        view.color_from = Some((
            ColorMode::Scalar {
                low: -1.0,
                high: 2.0,
                ramp: ScalarRamp::Grey,
                hide_outside: false,
            },
            0.5,
        ));
        let uniforms = super::Uniforms::new(
            &test_camera(Projection::Orthographic),
            [64, 64],
            &view,
            &test_metadata([0.0, 1.0]),
            0.0,
        );
        assert_eq!(uniforms.blend_flags[2], (-1.0f32).to_bits());
        assert_eq!(uniforms.blend_flags[3], 2.0f32.to_bits());
        assert_eq!(uniforms.ramp[9], [1.0; 4]);
        assert_eq!(uniforms.flags[3] & (1 << 7), 0);
    }

    #[test]
    fn scalar_none_matches_the_shader() {
        let [r, g, b] = crate::SCALAR_NONE;
        let constant = format!("vec3<f32>({r}.0, {g}.0, {b}.0)");
        assert!(include_str!("points.wgsl").contains(&constant));
    }

    #[test]
    fn admission_rejects_device_max_buffer_size() {
        assert_eq!(
            admit_node(NodeAdmission {
                node_bytes: 2_048,
                gpu_limit: 8_192,
                max_buffer_size: 1_024,
                decoded_bytes: 0,
                cpu_limit: 8_192,
                uniform_resident_bytes: 256,
                replaced_uniform_bytes: 0,
                uniform_staging_bytes: 256,
            }),
            Err(AdmissionError::DeviceBufferLimit)
        );
    }

    #[test]
    fn admission_rejects_decoded_owner_that_leaves_no_staging_record() {
        assert_eq!(
            admit_node(NodeAdmission {
                node_bytes: 32,
                gpu_limit: 1_024,
                max_buffer_size: 1_024,
                decoded_bytes: 1_024,
                cpu_limit: 1_024,
                uniform_resident_bytes: 256,
                replaced_uniform_bytes: 0,
                uniform_staging_bytes: 256,
            }),
            Err(AdmissionError::CpuStagingImpossible)
        );
    }

    #[test]
    fn admission_accounts_for_uniform_growth_and_copy_overlap() {
        assert_eq!(
            admit_node(NodeAdmission {
                node_bytes: 128,
                gpu_limit: 1_191,
                max_buffer_size: 1_024,
                decoded_bytes: 128,
                cpu_limit: 1_024,
                uniform_resident_bytes: 512,
                replaced_uniform_bytes: 256,
                uniform_staging_bytes: 512,
            }),
            Err(AdmissionError::GpuBudgetImpossible)
        );
        assert_eq!(
            admit_node(NodeAdmission {
                node_bytes: 128,
                gpu_limit: 1_192,
                max_buffer_size: 1_024,
                decoded_bytes: 128,
                cpu_limit: 1_024,
                uniform_resident_bytes: 512,
                replaced_uniform_bytes: 256,
                uniform_staging_bytes: 512,
            }),
            Ok(())
        );
    }

    #[test]
    fn staging_chunk_adapts_to_cpu_and_gpu_headroom() {
        assert_eq!(staging_records(1_000_000, 120, 160), 3);
        assert_eq!(staging_records(1_000_000, 16, 160), 0);
    }

    #[test]
    fn frame_upload_budget_reserves_uniforms_inside_the_aggregate_byte_cap() {
        let mut budget = super::FrameUploadBudget::new();
        budget.uploaded_bytes = super::FRAME_UPLOAD_BYTES - 288;

        assert_eq!(budget.point_bytes_available(256), 32);
        budget.uploaded_bytes += 32;
        assert!(budget.charge_uniform(256));
        assert_eq!(budget.uploaded_bytes, super::FRAME_UPLOAD_BYTES);
        assert_eq!(budget.point_bytes_available(0), 0);
    }

    fn device() -> Result<(wgpu::AdapterInfo, wgpu::Device, wgpu::Queue), String> {
        let instance = wgpu::Instance::new(&wgpu::InstanceDescriptor::default());
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            compatible_surface: None,
            force_fallback_adapter: false,
        }))
        .map_err(|error| format!("no compatible wgpu adapter: {error}"))?;
        let info = adapter.get_info();
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: Some("cirrus private GPU test device"),
            ..Default::default()
        }))
        .map_err(|error| format!("cannot request wgpu device: {error}"))?;
        Ok((info, device, queue))
    }

    fn test_camera(projection: Projection) -> Camera {
        Camera {
            target: DVec3::ZERO,
            yaw: -FRAC_PI_2,
            pitch: FRAC_PI_2,
            distance: 5.0,
            vertical_fov: FRAC_PI_4,
            ortho_height: 2.0,
            projection,
            dolly_below: 0.0,
        }
    }

    fn test_metadata(intensity_range: [f32; 2]) -> CloudMetadata {
        CloudMetadata {
            offset: [0.0; 3],
            bounds_min: [-1.0; 3],
            bounds_max: [1.0; 3],
            intensity_range,
            has_rgb: true,
            has_intensity: true,
        }
    }

    fn test_view(color: ColorMode, point_size: f32) -> CloudView {
        CloudView {
            scene_clip: None,
            section_clip: None,
            section_dim: false,
            key: CloudKey {
                id: 1,
                generation: 1,
            },
            visible: true,
            transform: Transform::identity(DVec3::ZERO),
            clip: None,
            color,
            point_size,
            fade: 1.0,
            color_from: None,
            pane: None,
        }
    }

    fn submit_and_read_pixels(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        state: &mut GpuState,
        mut encoder: wgpu::CommandEncoder,
    ) -> Result<Vec<u8>, String> {
        let readback = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("cirrus visual test readback"),
            size: 64 * 64 * 4,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: &state.targets.as_ref().unwrap()._color,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &readback,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(64 * 4),
                    rows_per_image: Some(64),
                },
            },
            wgpu::Extent3d {
                width: 64,
                height: 64,
                depth_or_array_layers: 1,
            },
        );
        queue.submit([encoder.finish()]);
        state.after_submit(queue);
        let (sender, receiver) = std::sync::mpsc::channel();
        readback
            .slice(..)
            .map_async(wgpu::MapMode::Read, move |result| {
                let _ = sender.send(result);
            });
        device
            .poll(wgpu::PollType::wait_indefinitely())
            .map_err(|error| error.to_string())?;
        receiver
            .recv()
            .map_err(|error| error.to_string())?
            .map_err(|error| error.to_string())?;
        let bytes = readback.slice(..).get_mapped_range().to_vec();
        readback.unmap();
        Ok(bytes)
    }

    fn render_pixels(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        data: NodeData,
        metadata: CloudMetadata,
        view: CloudView,
        camera: Camera,
    ) -> Result<Vec<u8>, String> {
        let limits = RenderLimits {
            point_budget: 1_000_000,
            cpu_bytes: 64 * 1024 * 1024,
            gpu_bytes: 64 * 1024 * 1024,
        };
        let cpu = Budget::new(limits.cpu_bytes);
        let decoded_bytes = (data.len() as u64 * 24).max(32);
        let key = NodeKey {
            cloud: view.key,
            node: NodeId(0),
        };
        let decoded = Arc::new(DecodedNode {
            key,
            data,
            reservation: cpu.reserve(decoded_bytes).unwrap(),
        });
        let mut state = GpuState::new(device, wgpu::TextureFormat::Bgra8UnormSrgb, limits)?;
        // These check the point pass itself; EDL has its own tests.
        state.set_edl(EdlSettings {
            enabled: false,
            ..EdlSettings::default()
        });
        state.set_metadata(view.key, metadata);
        state.enqueue(vec![decoded]);
        state.ensure_targets(device, [64, 64]);
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("cirrus visual test encoder"),
        });
        let mut frame_budget = super::FrameUploadBudget::new();
        let upload = state.upload_frame(device, &mut encoder, &cpu, &mut frame_budget, 0);
        if !upload.errors.is_empty() || state.resident_keys() != vec![key] {
            return Err(format!(
                "fixture upload did not complete: {:?}",
                upload.errors
            ));
        }
        state.render(
            device,
            &mut encoder,
            &cpu,
            &mut frame_budget,
            super::FrameView {
                camera: &camera,
                viewport: [64, 64],
                clouds: std::slice::from_ref(&view),
                draws: &[DrawNode {
                    key,
                    count: u32::MAX,
                }],
                revision: 1,
                spacing: &HashMap::new(),
            },
        );
        submit_and_read_pixels(device, queue, &mut state, encoder)
    }

    fn pixel(bytes: &[u8], x: usize, y: usize) -> [u8; 4] {
        bytes[(y * 64 + x) * 4..(y * 64 + x + 1) * 4]
            .try_into()
            .unwrap()
    }

    #[test]
    #[ignore = "requires a real graphics adapter"]
    fn real_adapter_validates_depth_circle_gradient_and_constant_intensity() -> Result<(), String> {
        let (info, device, queue) = device()?;
        eprintln!("adapter: {info:?}");

        let depth_circle = render_pixels(
            &device,
            &queue,
            NodeData {
                positions: vec![[0.0, 0.0, 0.0], [0.0, 0.0, 1.0]],
                rgb: Some(vec![[65_535, 0, 0], [0, 65_535, 0]]),
                intensity: Some(vec![0, 0]),
                normals: None,
                classification: None,
                extras: Vec::new(),
                class_override: None,
                scalar: None,
            },
            test_metadata([0.0, 1.0]),
            test_view(ColorMode::Rgb, 24.0),
            test_camera(Projection::Perspective),
        )?;
        let center = pixel(&depth_circle, 32, 32);
        assert!(
            center[1] > 240 && center[0] < 10,
            "near green splat wins: {center:?}"
        );
        assert_eq!(
            pixel(&depth_circle, 42, 42),
            pixel(&depth_circle, 0, 0),
            "quad corner is discarded outside the circle"
        );

        let gradient = render_pixels(
            &device,
            &queue,
            NodeData {
                positions: vec![[-0.5, 0.0, 0.0], [0.0, 0.0, 0.0], [0.5, 0.0, 0.0]],
                rgb: Some(vec![[0; 3], [32_768; 3], [65_535; 3]]),
                intensity: Some(vec![0; 3]),
                normals: None,
                classification: None,
                extras: Vec::new(),
                class_override: None,
                scalar: None,
            },
            test_metadata([0.0, 1.0]),
            test_view(ColorMode::Rgb, 6.0),
            test_camera(Projection::Orthographic),
        )?;
        assert!(pixel(&gradient, 16, 32)[0] < 5);
        assert!((pixel(&gradient, 32, 32)[0] as i16 - 128).abs() <= 2);
        assert!(pixel(&gradient, 48, 32)[0] > 250);

        let intensity = render_pixels(
            &device,
            &queue,
            NodeData {
                positions: vec![[0.0; 3]],
                rgb: None,
                intensity: Some(vec![42]),
                normals: None,
                classification: None,
                extras: Vec::new(),
                class_override: None,
                scalar: None,
            },
            CloudMetadata {
                has_rgb: false,
                ..test_metadata([42.0, 42.0])
            },
            test_view(ColorMode::Intensity, 8.0),
            test_camera(Projection::Orthographic),
        )?;
        let gray = pixel(&intensity, 32, 32);
        assert!((gray[0] as i16 - 128).abs() <= 2 && gray[0] == gray[1] && gray[1] == gray[2]);

        let missing_rgb = render_pixels(
            &device,
            &queue,
            NodeData {
                positions: vec![[0.0; 3]],
                ..NodeData::default()
            },
            CloudMetadata {
                has_rgb: false,
                has_intensity: false,
                ..test_metadata([0.0, 1.0])
            },
            test_view(ColorMode::Rgb, 8.0),
            test_camera(Projection::Orthographic),
        )?;
        let fallback = pixel(&missing_rgb, 32, 32);
        assert!(fallback[0] > 250 && fallback[1] > 250 && fallback[2] > 250);
        Ok(())
    }

    #[test]
    #[ignore = "requires a real graphics adapter"]
    fn real_adapter_retains_evicted_resident_until_completion_drain() -> Result<(), String> {
        let (info, device, queue) = device()?;
        eprintln!("adapter: {info:?}");
        let limits = RenderLimits {
            point_budget: 1,
            cpu_bytes: 1 << 20,
            gpu_bytes: 1 << 20,
        };
        let cpu = Budget::new(limits.cpu_bytes);
        let view = test_view(ColorMode::Uniform([1.0, 0.0, 0.0]), 8.0);
        let key = NodeKey {
            cloud: view.key,
            node: NodeId(0),
        };
        let decoded = Arc::new(DecodedNode {
            key,
            data: NodeData {
                positions: vec![[0.0; 3]],
                ..NodeData::default()
            },
            reservation: cpu.reserve(32).unwrap(),
        });
        let mut state = GpuState::new(&device, wgpu::TextureFormat::Bgra8UnormSrgb, limits)?;
        state.set_metadata(view.key, test_metadata([0.0, 1.0]));
        state.ensure_targets(&device, [64, 64]);
        state.enqueue(vec![decoded]);

        let camera = test_camera(Projection::Orthographic);
        let draws = [DrawNode { key, count: 1 }];
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("cirrus resident setup"),
        });
        let mut frame_budget = super::FrameUploadBudget::new();
        state.upload_frame(&device, &mut encoder, &cpu, &mut frame_budget, 0);
        state.render(
            &device,
            &mut encoder,
            &cpu,
            &mut frame_budget,
            super::FrameView {
                camera: &camera,
                viewport: [64, 64],
                clouds: std::slice::from_ref(&view),
                draws: &draws,
                revision: 1,
                spacing: &HashMap::new(),
            },
        );
        queue.submit([encoder.finish()]);
        state.after_submit(&queue);
        device
            .poll(wgpu::PollType::wait_indefinitely())
            .map_err(|error| error.to_string())?;
        state.drain_completions();
        let resident_bytes = state.gpu_bytes();
        assert_eq!(
            resident_bytes,
            state.uniform_stride + std::mem::size_of::<super::GpuPoint>() as u64
        );

        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("cirrus resident last draw"),
        });
        let mut frame_budget = super::FrameUploadBudget::new();
        state.render(
            &device,
            &mut encoder,
            &cpu,
            &mut frame_budget,
            super::FrameView {
                camera: &camera,
                viewport: [64, 64],
                clouds: std::slice::from_ref(&view),
                draws: &draws,
                revision: 1,
                spacing: &HashMap::new(),
            },
        );
        state.remove_cloud(view.key);
        assert!(state.resident_keys().is_empty());
        assert_eq!(state.gpu_bytes(), resident_bytes);
        assert_eq!(
            state.retired_gpu_bytes(),
            std::mem::size_of::<super::GpuPoint>() as u64
        );

        queue.submit([encoder.finish()]);
        state.after_submit(&queue);
        device
            .poll(wgpu::PollType::wait_indefinitely())
            .map_err(|error| error.to_string())?;
        assert_eq!(state.gpu_bytes(), resident_bytes);
        assert_eq!(
            state.retired_gpu_bytes(),
            std::mem::size_of::<super::GpuPoint>() as u64
        );
        assert!(state.pending_uploads() > 0);

        assert!(state.drain_completions() > 0);
        assert_eq!(state.gpu_bytes(), state.uniform_stride);
        assert_eq!(state.retired_gpu_bytes(), 0);
        assert_eq!(state.pending_uploads(), 0);

        for width in 65..74 {
            state.ensure_targets(&device, [width, 64]);
            let encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("cirrus deterministic completion batch"),
            });
            queue.submit([encoder.finish()]);
            state.after_submit(&queue);
        }
        device
            .poll(wgpu::PollType::wait_indefinitely())
            .map_err(|error| error.to_string())?;
        assert_eq!(state.completion_queue.pending(), 9);
        assert_eq!(state.drain_completions(), super::COMPLETION_DRAIN_RESOURCES);
        assert_eq!(state.completion_queue.pending(), 1);
        assert!(state.pending_uploads() > 0);
        assert_eq!(state.drain_completions(), 1);
        assert_eq!(state.pending_uploads(), 0);
        Ok(())
    }

    #[test]
    #[ignore = "requires a real graphics adapter"]
    fn real_adapter_uploads_the_wanted_share_and_grows_it() -> Result<(), String> {
        let (_, device, queue) = device()?;
        let view = test_view(ColorMode::Uniform([1.0, 0.0, 0.0]), 8.0);
        let limits = RenderLimits {
            point_budget: 1,
            cpu_bytes: 64 << 20,
            gpu_bytes: 64 << 20,
        };
        let cpu = Budget::new(limits.cpu_bytes);
        let mut state = GpuState::new(&device, wgpu::TextureFormat::Bgra8UnormSrgb, limits)?;
        state.set_metadata(view.key, test_metadata([0.0, 1.0]));
        let key = NodeKey {
            cloud: view.key,
            node: NodeId(0),
        };
        let settle = |state: &mut GpuState| -> Result<(), String> {
            for _ in 0..16 {
                let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
                    label: Some("cirrus share upload"),
                });
                let mut frame_budget = super::FrameUploadBudget::scaled(25);
                state.upload_frame(&device, &mut encoder, &cpu, &mut frame_budget, 0);
                queue.submit([encoder.finish()]);
                state.after_submit(&queue);
                device
                    .poll(wgpu::PollType::wait_indefinitely())
                    .map_err(|error| error.to_string())?;
                while state.drain_completions() > 0 {}
                if state.pending_uploads() == 0 {
                    return Ok(());
                }
            }
            Err("uploads did not drain".into())
        };

        state.set_wanted(HashMap::from([(key, 100)]));
        state.enqueue(vec![Arc::new(DecodedNode {
            key,
            data: NodeData {
                positions: vec![[0.0; 3]; 1_000],
                ..NodeData::default()
            },
            reservation: cpu.reserve(32).unwrap(),
        })]);
        settle(&mut state)?;
        assert_eq!(state.residents[&key].count, 125, "an eighth is uploaded");
        assert!(state.residents[&key].partial.is_some());

        state.set_wanted(HashMap::from([(key, 110)]));
        assert_eq!(state.pending_uploads(), 0, "still inside the share");

        state.set_wanted(HashMap::from([(key, 600)]));
        assert_eq!(state.pending_uploads(), 1, "outgrown share is queued");
        settle(&mut state)?;
        assert_eq!(state.residents[&key].count, 1_000, "grown whole");
        assert!(state.residents[&key].partial.is_none());

        let stale = NodeKey {
            cloud: view.key,
            node: NodeId(1),
        };
        state.enqueue(vec![Arc::new(DecodedNode {
            key: stale,
            data: NodeData {
                positions: vec![[0.0; 3]; 1_000],
                ..NodeData::default()
            },
            reservation: cpu.reserve(32).unwrap(),
        })]);
        settle(&mut state)?;
        assert!(
            !state.residents.contains_key(&stale),
            "a node the selection no longer wants is not uploaded"
        );
        Ok(())
    }

    #[test]
    #[ignore = "requires a real graphics adapter"]
    fn real_adapter_upload_at_a_full_gpu_budget_drains() -> Result<(), String> {
        let (_, device, queue) = device()?;
        let view = test_view(ColorMode::Uniform([1.0, 0.0, 0.0]), 8.0);
        let points = 1_000usize;
        // The uniform buffer, ten nodes and nine records of slack: the tenth
        // node fits, with almost nothing left for its staging copies.
        let limits = RenderLimits {
            point_budget: 1,
            cpu_bytes: 64 << 20,
            gpu_bytes: 768 + 40 * (10 * points as u64 + 9),
        };
        let cpu = Budget::new(limits.cpu_bytes);
        let mut state = GpuState::new(&device, wgpu::TextureFormat::Bgra8UnormSrgb, limits)?;
        assert_eq!(state.uniform_stride, 768);
        state.set_metadata(view.key, test_metadata([0.0, 1.0]));
        for node in 0..10 {
            state.enqueue(vec![Arc::new(DecodedNode {
                key: NodeKey {
                    cloud: view.key,
                    node: NodeId(node),
                },
                data: NodeData {
                    positions: vec![[0.0; 3]; points],
                    ..NodeData::default()
                },
                reservation: cpu.reserve(32).unwrap(),
            })]);
            let mut frames = 0;
            while state.pending_uploads() > 0 {
                frames += 1;
                assert!(
                    frames <= 16,
                    "node {node} starved: {} residents, {} bytes free",
                    state.resident_keys().len(),
                    limits.gpu_bytes - state.gpu_bytes()
                );
                let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
                    label: Some("cirrus full budget upload"),
                });
                let mut frame_budget = super::FrameUploadBudget::scaled(25);
                state.upload_frame(&device, &mut encoder, &cpu, &mut frame_budget, 0);
                queue.submit([encoder.finish()]);
                state.after_submit(&queue);
                device
                    .poll(wgpu::PollType::wait_indefinitely())
                    .map_err(|error| error.to_string())?;
                while state.drain_completions() > 0 {}
            }
        }
        Ok(())
    }

    #[test]
    #[ignore = "requires a real graphics adapter"]
    fn real_adapter_withholds_multi_frame_upload_until_fully_initialized() -> Result<(), String> {
        let (info, device, queue) = device()?;
        eprintln!("adapter: {info:?}");
        let limits = RenderLimits::default();
        let cpu = Budget::new(limits.cpu_bytes);
        let key = NodeKey {
            cloud: CloudKey {
                id: 2,
                generation: 1,
            },
            node: NodeId(0),
        };
        let count = super::FRAME_UPLOAD_BYTES as usize / std::mem::size_of::<super::GpuPoint>() + 1;
        let mut positions = vec![[1_000.0; 3]; count];
        positions[0] = [0.0; 3];
        let decoded = Arc::new(DecodedNode {
            key,
            data: NodeData {
                positions,
                ..NodeData::default()
            },
            reservation: cpu.reserve(count as u64 * 24).unwrap(),
        });
        let mut state = GpuState::new(&device, wgpu::TextureFormat::Bgra8UnormSrgb, limits)?;
        // These check the point pass itself; EDL has its own tests.
        state.set_edl(EdlSettings {
            enabled: false,
            ..EdlSettings::default()
        });
        let view = CloudView {
            key: key.cloud,
            ..test_view(ColorMode::Uniform([1.0, 0.0, 0.0]), 8.0)
        };
        let camera = test_camera(Projection::Orthographic);
        let draws = [DrawNode {
            key,
            count: u32::MAX,
        }];
        state.set_metadata(key.cloud, test_metadata([0.0, 1.0]));
        state.ensure_targets(&device, [64, 64]);
        state.enqueue(vec![decoded]);

        let mut frames = 0;
        let final_pixels;
        loop {
            frames += 1;
            let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("cirrus multi-frame upload"),
            });
            let mut frame_budget = super::FrameUploadBudget::new();
            state.upload_frame(&device, &mut encoder, &cpu, &mut frame_budget, 0);
            state.render(
                &device,
                &mut encoder,
                &cpu,
                &mut frame_budget,
                super::FrameView {
                    camera: &camera,
                    viewport: [64, 64],
                    clouds: std::slice::from_ref(&view),
                    draws: &draws,
                    revision: 1,
                    spacing: &HashMap::new(),
                },
            );
            if frames == 1 {
                assert!(
                    state.resident_keys().is_empty(),
                    "partial node became drawable"
                );
                let pixels = submit_and_read_pixels(&device, &queue, &mut state, encoder)?;
                assert_eq!(
                    pixel(&pixels, 32, 32),
                    pixel(&pixels, 0, 0),
                    "partial upload must leave the viewport at its clear color"
                );
                state.drain_completions();
                continue;
            }
            if state.resident_keys() == vec![key] {
                final_pixels = submit_and_read_pixels(&device, &queue, &mut state, encoder)?;
                break;
            }
            queue.submit([encoder.finish()]);
            state.after_submit(&queue);
            device
                .poll(wgpu::PollType::wait_indefinitely())
                .map_err(|error| error.to_string())?;
            state.drain_completions();
            if frames == 256 {
                return Err("multi-frame upload did not complete in 256 frames".to_string());
            }
        }
        assert!(frames > 1);
        let center = pixel(&final_pixels, 32, 32);
        assert!(
            center[0] > 240 && center[1] < 10 && center[2] < 10,
            "fully uploaded node must render after residency publication: {center:?}"
        );
        Ok(())
    }
}
