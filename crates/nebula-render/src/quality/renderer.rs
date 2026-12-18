use std::num::NonZeroU64;

use glam::{DMat4, DVec3};

use crate::gpu::{
    create_uniform_bind_group, create_uniform_buffer, GpuState, Uniforms, POINT_ATTRIBUTES,
    POINT_BYTES,
};
use crate::quality::{
    halton, sample_offsets, sample_view_projection, sun_direction, Look, LookMode, ToneMap,
};
use crate::{Camera, CloudKey, CloudView, DrawNode, Projection};

/// A finished still.
#[derive(Clone, Debug, PartialEq)]
pub struct RenderedImage {
    pub size: [u32; 2],
    /// sRGB, straight alpha, unpadded rows.
    pub rgba: Vec<u8>,
}

const COLOUR: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8UnormSrgb;
/// Rgba8Snorm is not renderable without a feature; normals are stored as `n * 0.5 + 0.5`.
const NORMAL: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
const DEPTH: wgpu::TextureFormat = wgpu::TextureFormat::R32Float;
const MEAN: wgpu::TextureFormat = wgpu::TextureFormat::Rgba32Float;
/// See-through `(Σα·colour, Σα)`; blendable in core wgpu.
const SUM: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
const OUTPUT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8UnormSrgb;
/// `Quality` in quality.wgsl: eleven vec4s and two mat4s.
const PARAMS_BYTES: u64 = 384;
/// Shadow splat size in shadow-map texels.
const SHADOW_POINT: f32 = 2.5;
/// Shadow lookup offset along the normal, in shadow-map texels.
const SHADOW_OFFSET: f64 = 2.0;

/// Targets and pipelines of a still job, alive from its first sample until
/// `release_quality`.
pub(crate) struct QualityState {
    pub(crate) size: [u32; 2],
    pub(crate) mode: LookMode,
    /// Sun depth map edge; 1 while no shadows are drawn.
    pub(crate) shadow_size: u32,
    /// Solid only: the sun's depth map and the pipeline drawing it.
    shadow: Option<(wgpu::RenderPipeline, wgpu::TextureView)>,
    shadow_uniforms: wgpu::Buffer,
    /// Solid: G-buffer; see-through: additive sum.
    points: wgpu::RenderPipeline,
    /// Solid: shade; see-through: resolve.
    combine: wgpu::RenderPipeline,
    finish: wgpu::RenderPipeline,
    /// Point-pass colour targets and their clear values.
    targets: Vec<(wgpu::TextureView, wgpu::Color)>,
    /// Solid only.
    depth_test: Option<wgpu::TextureView>,
    means: [wgpu::TextureView; 2],
    /// `[i]` writes `means[i]` and reads the other.
    combine_groups: [wgpu::BindGroup; 2],
    /// `[i]` reads `means[i]`.
    finish_groups: [wgpu::BindGroup; 2],
    output: wgpu::Texture,
    output_view: wgpu::TextureView,
    /// `output` as `Rgba8Unorm`, for the viewport preview.
    pub(crate) sample_view: wgpu::TextureView,
    /// Distinct for every `QualityState` created in this process.
    pub(crate) generation: u64,
    params: wgpu::Buffer,
    uniforms: wgpu::Buffer,
    /// Index into `means` of the latest mean.
    front: usize,
}

static GENERATION: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

impl QualityState {
    pub(crate) fn new(
        device: &wgpu::Device,
        gpu: &GpuState,
        size: [u32; 2],
        mode: LookMode,
        shadow_size: u32,
    ) -> Self {
        let solid = mode == LookMode::Solid;
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("nebula quality"),
            source: wgpu::ShaderSource::Wgsl(
                concat!(
                    include_str!("../points.wgsl"),
                    include_str!("../quality.wgsl")
                )
                .into(),
            ),
        });
        let target = |format| {
            Some(wgpu::ColorTargetState {
                format,
                blend: None,
                write_mask: wgpu::ColorWrites::ALL,
            })
        };
        // Weighted by the opacity, set as the blend constant.
        let additive = wgpu::BlendComponent {
            src_factor: wgpu::BlendFactor::Constant,
            dst_factor: wgpu::BlendFactor::One,
            operation: wgpu::BlendOperation::Add,
        };
        let point_targets = if solid {
            vec![target(COLOUR), target(NORMAL), target(DEPTH)]
        } else {
            vec![Some(wgpu::ColorTargetState {
                format: SUM,
                blend: Some(wgpu::BlendState {
                    color: additive,
                    alpha: additive,
                }),
                write_mask: wgpu::ColorWrites::ALL,
            })]
        };
        let points = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("nebula quality points"),
            layout: Some(
                &device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                    label: None,
                    bind_group_layouts: &[&gpu.uniform_layout],
                    push_constant_ranges: &[],
                }),
            ),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vertex_main"),
                compilation_options: Default::default(),
                buffers: &[wgpu::VertexBufferLayout {
                    array_stride: POINT_BYTES,
                    step_mode: wgpu::VertexStepMode::Instance,
                    attributes: &POINT_ATTRIBUTES,
                }],
            },
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                cull_mode: None,
                ..Default::default()
            },
            depth_stencil: solid.then(|| wgpu::DepthStencilState {
                format: wgpu::TextureFormat::Depth32Float,
                depth_write_enabled: true,
                depth_compare: wgpu::CompareFunction::Less,
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some(if solid {
                    "fragment_gbuffer"
                } else {
                    "fragment_see_through"
                }),
                compilation_options: Default::default(),
                targets: &point_targets,
            }),
            multiview: None,
            cache: None,
        });
        let shadow = solid.then(|| {
            let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("nebula quality shadow"),
                layout: Some(
                    &device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                        label: None,
                        bind_group_layouts: &[&gpu.uniform_layout],
                        push_constant_ranges: &[],
                    }),
                ),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some("vertex_main"),
                    compilation_options: Default::default(),
                    buffers: &[wgpu::VertexBufferLayout {
                        array_stride: POINT_BYTES,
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
                    entry_point: Some("fragment_shadow"),
                    compilation_options: Default::default(),
                    targets: &[],
                }),
                multiview: None,
                cache: None,
            });
            let map = device.create_texture(&wgpu::TextureDescriptor {
                label: Some("nebula quality shadow map"),
                size: wgpu::Extent3d {
                    width: shadow_size,
                    height: shadow_size,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Depth32Float,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                    | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            });
            (pipeline, map.create_view(&Default::default()))
        });
        let params_entry = wgpu::BindGroupLayoutEntry {
            binding: 2,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: false,
                min_binding_size: NonZeroU64::new(PARAMS_BYTES),
            },
            count: None,
        };
        // Never sampled: float targets are read with textureLoad only.
        let texture_entry = |binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable: false },
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        };
        // Solid reads the G-buffer, see-through the sum; both the previous mean (6).
        let reads: &[u32] = if solid { &[3, 4, 5] } else { &[8] };
        let mut combine_entries = vec![params_entry, texture_entry(6)];
        combine_entries.extend(reads.iter().map(|binding| texture_entry(*binding)));
        if solid {
            combine_entries.push(wgpu::BindGroupLayoutEntry {
                binding: 9,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Depth,
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            });
        }
        let combine_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("nebula quality combine layout"),
            entries: &combine_entries,
        });
        let finish_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("nebula quality finish layout"),
            entries: &[params_entry, texture_entry(7)],
        });
        let full_screen = |label, layout: &wgpu::BindGroupLayout, fragment, format| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(
                    &device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                        label: None,
                        bind_group_layouts: &[layout],
                        push_constant_ranges: &[],
                    }),
                ),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some("vertex_full"),
                    compilation_options: Default::default(),
                    buffers: &[],
                },
                primitive: wgpu::PrimitiveState::default(),
                depth_stencil: None,
                multisample: wgpu::MultisampleState::default(),
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some(fragment),
                    compilation_options: Default::default(),
                    targets: &[target(format)],
                }),
                multiview: None,
                cache: None,
            })
        };
        let combine = full_screen(
            "nebula quality combine",
            &combine_layout,
            if solid {
                "fragment_shade"
            } else {
                "fragment_resolve"
            },
            MEAN,
        );
        let finish = full_screen(
            "nebula quality finish",
            &finish_layout,
            "fragment_finish",
            OUTPUT,
        );

        let texture = |label, format, usage| {
            device.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size: wgpu::Extent3d {
                    width: size[0],
                    height: size[1],
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT | usage,
                view_formats: &[],
            })
        };
        let view = |texture: wgpu::Texture| texture.create_view(&Default::default());
        let read = wgpu::TextureUsages::TEXTURE_BINDING;
        let clear = wgpu::Color::TRANSPARENT;
        let (targets, depth_test) = if solid {
            let far_depth = wgpu::Color { r: 1.0, ..clear };
            (
                vec![
                    (view(texture("nebula quality colour", COLOUR, read)), clear),
                    (
                        view(texture(
                            "nebula quality normal",
                            NORMAL,
                            read | wgpu::TextureUsages::COPY_SRC,
                        )),
                        clear,
                    ),
                    (
                        view(texture("nebula quality depth", DEPTH, read)),
                        far_depth,
                    ),
                ],
                Some(view(texture(
                    "nebula quality depth test",
                    wgpu::TextureFormat::Depth32Float,
                    wgpu::TextureUsages::empty(),
                ))),
            )
        } else {
            (
                vec![(view(texture("nebula quality sum", SUM, read)), clear)],
                None,
            )
        };
        let means = [0, 1].map(|_| view(texture("nebula quality mean", MEAN, read)));
        let output = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("nebula quality output"),
            size: wgpu::Extent3d {
                width: size[0],
                height: size[1],
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: OUTPUT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_SRC,
            // Sampled as raw bytes like the live colour target.
            view_formats: &[wgpu::TextureFormat::Rgba8Unorm],
        });
        let output_view = output.create_view(&Default::default());
        let sample_view = output.create_view(&wgpu::TextureViewDescriptor {
            format: Some(wgpu::TextureFormat::Rgba8Unorm),
            ..Default::default()
        });
        let params = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("nebula quality parameters"),
            size: PARAMS_BYTES,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let bind = |layout, entries: &[(u32, &wgpu::TextureView)]| {
            let mut all = vec![wgpu::BindGroupEntry {
                binding: 2,
                resource: params.as_entire_binding(),
            }];
            all.extend(entries.iter().map(|(binding, view)| wgpu::BindGroupEntry {
                binding: *binding,
                resource: wgpu::BindingResource::TextureView(view),
            }));
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: None,
                layout,
                entries: &all,
            })
        };
        let combine_groups = [0, 1].map(|i| {
            let mut entries = vec![(6, &means[1 - i])];
            entries.extend(reads.iter().zip(&targets).map(|(b, (view, _))| (*b, view)));
            entries.extend(shadow.as_ref().map(|(_, view)| (9, view)));
            bind(&combine_layout, &entries)
        });
        let finish_groups = [0, 1].map(|i| bind(&finish_layout, &[(7, &means[i])]));
        Self {
            size,
            mode,
            shadow_size,
            shadow,
            shadow_uniforms: create_uniform_buffer(device, gpu.uniform_stride),
            points,
            combine,
            finish,
            targets,
            depth_test,
            means,
            combine_groups,
            finish_groups,
            output,
            output_view,
            sample_view,
            generation: GENERATION.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
            params,
            uniforms: create_uniform_buffer(device, gpu.uniform_stride),
            front: 0,
        }
    }

    /// Queues this sample's uniforms with `queue.write_buffer`, so each
    /// sample needs its own submission.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn sample(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        gpu: &GpuState,
        (camera, clouds, draws): (&Camera, &[CloudView], &[DrawNode]),
        look: &Look,
        shadow_bounds: Option<([f64; 3], [f64; 3])>,
        index: u32,
        accumulated: u32,
    ) {
        let focus = look.focus_distance.map_or(camera.distance, f64::from);
        let sample_matrix = sample_view_projection(
            camera,
            self.size,
            &sample_offsets(index),
            f64::from(look.aperture),
            focus,
        );
        let matrix = sample_matrix.as_mat4().to_cols_array_2d();
        let (projection, view_matrix) = camera.projection_view(self.size);
        let sun = DVec3::from_array(sun_direction(
            look.sun_azimuth,
            look.sun_elevation,
            look.shadow_softness,
            index,
        ));
        let light = view_matrix.transform_vector3(sun).as_vec3();
        let sun_colour = look.sun_colour.map(|c| c * look.sun_intensity);
        let sky_colour = look.sky_colour.map(|c| c * look.sky_intensity);
        let sun_matrix = shadow_bounds
            .filter(|_| self.shadow.is_some())
            .map(|bounds| sun_view_projection(camera, sun, bounds, look.shadow_area));
        let stride = gpu.uniform_stride as usize;
        let mut slots: Vec<CloudKey> = Vec::new();
        let mut bytes = Vec::new();
        let mut shadow_bytes = Vec::new();
        let mut commands = Vec::new();
        for draw in draws {
            let (Some(view), Some(metadata), Some(resident)) = (
                clouds.iter().find(|view| view.key == draw.key.cloud),
                gpu.metadata.get(&draw.key.cloud),
                gpu.resident_count(draw.key),
            ) else {
                continue;
            };
            let slot = slots
                .iter()
                .position(|key| *key == view.key)
                .unwrap_or_else(|| {
                    let mut uniform = Uniforms::new(camera, self.size, view, metadata, 0.0);
                    uniform.view_projection = matrix;
                    uniform.pivot_point_size[3] = look.point_size;
                    uniform.light = [
                        [light.x, light.y, light.z, look.lighting],
                        [sun_colour[0], sun_colour[1], sun_colour[2], 0.0],
                        [sky_colour[0], sky_colour[1], sky_colour[2], 0.0],
                    ];
                    let mut shadow = uniform;
                    if let Some(sun_matrix) = sun_matrix {
                        shadow.view_projection = sun_matrix.as_mat4().to_cols_array_2d();
                        shadow.viewport = [self.shadow_size as f32; 2];
                        shadow.pivot_point_size[3] = SHADOW_POINT;
                    }
                    bytes.resize(bytes.len() + stride, 0);
                    shadow_bytes.resize(bytes.len(), 0);
                    let start = bytes.len() - stride;
                    let end = start + std::mem::size_of::<Uniforms>();
                    bytes[start..end].copy_from_slice(bytemuck::bytes_of(&uniform));
                    shadow_bytes[start..end].copy_from_slice(bytemuck::bytes_of(&shadow));
                    slots.push(view.key);
                    slots.len() - 1
                });
            commands.push((draw.key, draw.count.min(resident), slot));
        }
        if bytes.len() as u64 > self.uniforms.size() {
            self.uniforms = create_uniform_buffer(device, bytes.len() as u64);
            self.shadow_uniforms = create_uniform_buffer(device, bytes.len() as u64);
        }
        queue.write_buffer(&self.uniforms, 0, &bytes);

        let (near, far) = camera.depth_range();
        let mut params = vec![
            look.background[0],
            look.background[1],
            look.background[2],
            1.0 / (accumulated as f32 + 1.0),
            look.fog_colour[0],
            look.fog_colour[1],
            look.fog_colour[2],
            look.fog,
            look.edl_strength,
            look.edl_radius,
            near as f32,
            far as f32,
            look.exposure.exp2(),
            look.contrast,
            look.saturation,
            f32::from(u8::from(look.tone_map == ToneMap::Filmic)),
            f32::from(u8::from(camera.projection == Projection::Orthographic)),
            0.0,
            look.density,
            0.0,
            look.edge_colour[0],
            look.edge_colour[1],
            look.edge_colour[2],
            look.edge_strength,
            look.edge_thickness,
            // Sensitivity 0..1 maps to a log2 depth step of 0.1..0.005.
            0.1 - 0.095 * look.edge_sensitivity,
            0.0,
            0.0,
            light.x,
            light.y,
            light.z,
            look.lighting,
            sun_colour[0],
            sun_colour[1],
            sun_colour[2],
            look.shadow_strength,
            sky_colour[0],
            sky_colour[1],
            sky_colour[2],
            0.0,
            f32::from(u8::from(sun_matrix.is_some())),
            self.shadow_size as f32,
            (SHADOW_OFFSET * f64::from(look.shadow_area) / f64::from(self.shadow_size)) as f32,
            0.0,
            look.occlusion_strength,
            look.occlusion_radius,
            // Pixels per metre at unit view depth (orthographic: at any depth).
            (projection.y_axis.y * f64::from(self.size[1]) * 0.5) as f32,
            (halton(index + 1, 17) * std::f64::consts::TAU) as f32,
        ];
        let sun_or_zero = sun_matrix.unwrap_or(DMat4::ZERO);
        params.extend(
            (sun_or_zero * sample_matrix.inverse())
                .as_mat4()
                .to_cols_array(),
        );
        params.extend(
            (sun_or_zero * view_matrix.inverse())
                .as_mat4()
                .to_cols_array(),
        );
        params.extend(
            (view_matrix * sample_matrix.inverse())
                .as_mat4()
                .to_cols_array(),
        );
        queue.write_buffer(&self.params, 0, bytemuck::cast_slice(&params));

        let attachment = |view, clear: wgpu::Color| {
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
        if let (Some((pipeline, map)), Some(_)) = (&self.shadow, sun_matrix) {
            queue.write_buffer(&self.shadow_uniforms, 0, &shadow_bytes);
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("nebula quality shadow pass"),
                color_attachments: &[],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: map,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
            });
            if !commands.is_empty() {
                let bind_group = create_uniform_bind_group(
                    device,
                    &gpu.uniform_layout,
                    &self.shadow_uniforms,
                    &gpu.palette_buffer,
                );
                pass.set_pipeline(pipeline);
                gpu.encode_points(&mut pass, &bind_group, stride as u32, &commands);
            }
        }
        {
            let color_attachments = self
                .targets
                .iter()
                .map(|(view, clear)| attachment(view, *clear))
                .collect::<Vec<_>>();
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("nebula quality point pass"),
                color_attachments: &color_attachments,
                depth_stencil_attachment: self.depth_test.as_ref().map(|view| {
                    wgpu::RenderPassDepthStencilAttachment {
                        view,
                        depth_ops: Some(wgpu::Operations {
                            load: wgpu::LoadOp::Clear(1.0),
                            store: wgpu::StoreOp::Discard,
                        }),
                        stencil_ops: None,
                    }
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
            });
            if !commands.is_empty() {
                let bind_group = create_uniform_bind_group(
                    device,
                    &gpu.uniform_layout,
                    &self.uniforms,
                    &gpu.palette_buffer,
                );
                pass.set_pipeline(&self.points);
                let opacity = f64::from(look.opacity);
                pass.set_blend_constant(wgpu::Color {
                    r: opacity,
                    g: opacity,
                    b: opacity,
                    a: opacity,
                });
                gpu.encode_points(&mut pass, &bind_group, stride as u32, &commands);
            }
        }
        let target = if accumulated == 0 { 0 } else { 1 - self.front };
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("nebula quality combine pass"),
            color_attachments: &[attachment(&self.means[target], wgpu::Color::TRANSPARENT)],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
        });
        pass.set_pipeline(&self.combine);
        pass.set_bind_group(0, &self.combine_groups[target], &[]);
        pass.draw(0..3, 0..1);
        self.front = target;
    }

    /// Encodes the latest mean to sRGB into `output` (alpha = coverage when
    /// `transparent`, else 1).
    pub(crate) fn encode_finish(
        &self,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        transparent: bool,
    ) {
        // `flags.y` of `Quality`.
        queue.write_buffer(
            &self.params,
            68,
            bytemuck::bytes_of(&f32::from(u8::from(transparent))),
        );
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("nebula quality finish pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &self.output_view,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                    store: wgpu::StoreOp::Store,
                },
                depth_slice: None,
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
        });
        pass.set_pipeline(&self.finish);
        pass.set_bind_group(0, &self.finish_groups[self.front], &[]);
        pass.draw(0..3, 0..1);
    }

    /// Encodes the latest mean to sRGB, reads it back and unpads the rows.
    pub(crate) fn finish(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        transparent: bool,
    ) -> Result<RenderedImage, String> {
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("nebula quality finish"),
        });
        self.encode_finish(queue, &mut encoder, transparent);
        read_back(device, queue, encoder, &self.output)
    }

    /// The last sample's G-buffer normals (`n * 0.5 + 0.5`), solid mode only.
    pub(crate) fn gbuffer_normals(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
    ) -> Result<RenderedImage, String> {
        if self.mode != LookMode::Solid {
            return Err("no G-buffer in see-through mode".into());
        }
        let encoder = device.create_command_encoder(&Default::default());
        read_back(device, queue, encoder, self.targets[1].0.texture())
    }
}

/// Orthographic view-projection of the sun at toward-sun `sun`, camera-relative
/// like the sample matrix: a square of edge `area` centred on the camera
/// target, depth spanning the world box `bounds`.
fn sun_view_projection(
    camera: &Camera,
    sun: DVec3,
    (low, high): ([f64; 3], [f64; 3]),
    area: f32,
) -> DMat4 {
    let origin = camera.origin();
    let target = camera.target - origin;
    let along = (0..8).map(|corner| {
        let world = DVec3::from_array(std::array::from_fn(|axis| {
            if corner >> axis & 1 == 0 {
                low[axis]
            } else {
                high[axis]
            }
        }));
        (world - origin - target).dot(sun)
    });
    let (nearest, farthest) = along.fold((f64::NEG_INFINITY, f64::INFINITY), |(a, b), d| {
        (a.max(d), b.min(d))
    });
    let pad = (nearest - farthest) * 0.01 + 1e-6;
    let up = if sun.z.abs() > 0.99 {
        DVec3::Y
    } else {
        DVec3::Z
    };
    // look_to: the eye may sit at or below the target when the box lies under it.
    let view = DMat4::look_to_rh(target + sun * (nearest + pad), -sun, up);
    let half = f64::from(area) * 0.5;
    DMat4::orthographic_rh(
        -half,
        half,
        -half,
        half,
        0.0,
        nearest - farthest + 2.0 * pad,
    ) * view
}

/// Copies an RGBA8 `texture` out after `encoder`, waits for the map and
/// unpads the rows.
fn read_back(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    mut encoder: wgpu::CommandEncoder,
    texture: &wgpu::Texture,
) -> Result<RenderedImage, String> {
    let size = texture.size();
    let (width, height) = (size.width, size.height);
    let row = width * 4;
    let padded =
        row.div_ceil(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT) * wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
    let readback = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("nebula quality readback"),
        size: u64::from(padded) * u64::from(height),
        usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    encoder.copy_texture_to_buffer(
        texture.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &readback,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(padded),
                rows_per_image: Some(height),
            },
        },
        size,
    );
    queue.submit([encoder.finish()]);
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
    let mapped = readback.slice(..).get_mapped_range();
    let rgba = mapped
        .chunks(padded as usize)
        .flat_map(|line| &line[..row as usize])
        .copied()
        .collect();
    Ok(RenderedImage {
        size: [width, height],
        rgba,
    })
}
