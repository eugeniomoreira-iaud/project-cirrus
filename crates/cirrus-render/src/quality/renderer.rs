use std::num::NonZeroU64;

use crate::gpu::{
    create_uniform_bind_group, create_uniform_buffer, GpuState, Uniforms, POINT_ATTRIBUTES,
    POINT_BYTES,
};
use crate::quality::{sample_offsets, sample_view_projection, Look, ToneMap};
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
const OUTPUT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8UnormSrgb;
/// `Quality` in quality.wgsl: five vec4s.
const PARAMS_BYTES: u64 = 80;

/// Targets and pipelines of a still job, alive from its first sample until
/// `release_quality`.
pub(crate) struct QualityState {
    pub(crate) size: [u32; 2],
    gbuffer: wgpu::RenderPipeline,
    shade: wgpu::RenderPipeline,
    finish: wgpu::RenderPipeline,
    colour: wgpu::TextureView,
    normal: wgpu::TextureView,
    depth: wgpu::TextureView,
    depth_test: wgpu::TextureView,
    means: [wgpu::TextureView; 2],
    /// `[i]` writes `means[i]` and reads the other.
    shade_groups: [wgpu::BindGroup; 2],
    /// `[i]` reads `means[i]`.
    finish_groups: [wgpu::BindGroup; 2],
    output: wgpu::Texture,
    params: wgpu::Buffer,
    uniforms: wgpu::Buffer,
    /// Index into `means` of the latest mean.
    front: usize,
}

impl QualityState {
    pub(crate) fn new(device: &wgpu::Device, gpu: &GpuState, size: [u32; 2]) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("cirrus quality"),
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
        let gbuffer = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("cirrus quality G-buffer"),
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
                entry_point: Some("fragment_gbuffer"),
                compilation_options: Default::default(),
                targets: &[target(COLOUR), target(NORMAL), target(DEPTH)],
            }),
            multiview: None,
            cache: None,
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
        let shade_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("cirrus quality shade layout"),
            entries: &[
                params_entry,
                texture_entry(3),
                texture_entry(4),
                texture_entry(5),
                texture_entry(6),
            ],
        });
        let finish_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("cirrus quality finish layout"),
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
        let shade = full_screen(
            "cirrus quality shade",
            &shade_layout,
            "fragment_shade",
            MEAN,
        );
        let finish = full_screen(
            "cirrus quality finish",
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
        let colour = view(texture("cirrus quality colour", COLOUR, read));
        let normal = view(texture("cirrus quality normal", NORMAL, read));
        let depth = view(texture("cirrus quality depth", DEPTH, read));
        let depth_test = view(texture(
            "cirrus quality depth test",
            wgpu::TextureFormat::Depth32Float,
            wgpu::TextureUsages::empty(),
        ));
        let means = [0, 1].map(|_| view(texture("cirrus quality mean", MEAN, read)));
        let output = texture(
            "cirrus quality output",
            OUTPUT,
            wgpu::TextureUsages::COPY_SRC,
        );
        let params = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("cirrus quality parameters"),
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
        let shade_groups = [0, 1].map(|i| {
            bind(
                &shade_layout,
                &[(3, &colour), (4, &normal), (5, &depth), (6, &means[1 - i])],
            )
        });
        let finish_groups = [0, 1].map(|i| bind(&finish_layout, &[(7, &means[i])]));
        Self {
            size,
            gbuffer,
            shade,
            finish,
            colour,
            normal,
            depth,
            depth_test,
            means,
            shade_groups,
            finish_groups,
            output,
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
        index: u32,
        accumulated: u32,
    ) {
        let focus = look.focus_distance.map_or(camera.distance, f64::from);
        let matrix = sample_view_projection(
            camera,
            self.size,
            &sample_offsets(index),
            f64::from(look.aperture),
            focus,
        )
        .as_mat4()
        .to_cols_array_2d();
        let stride = gpu.uniform_stride as usize;
        let mut slots: Vec<CloudKey> = Vec::new();
        let mut bytes = Vec::new();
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
                    bytes.resize(bytes.len() + stride, 0);
                    let start = bytes.len() - stride;
                    bytes[start..start + std::mem::size_of::<Uniforms>()]
                        .copy_from_slice(bytemuck::bytes_of(&uniform));
                    slots.push(view.key);
                    slots.len() - 1
                });
            commands.push((draw.key, draw.count.min(resident), slot));
        }
        if bytes.len() as u64 > self.uniforms.size() {
            self.uniforms = create_uniform_buffer(device, bytes.len() as u64);
        }
        queue.write_buffer(&self.uniforms, 0, &bytes);

        let (near, far) = camera.depth_range();
        let params: [f32; 20] = [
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
            0.0,
            0.0,
        ];
        queue.write_buffer(&self.params, 0, bytemuck::cast_slice(&params));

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
        {
            let far_depth = wgpu::Color {
                r: 1.0,
                ..wgpu::Color::TRANSPARENT
            };
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("cirrus quality G-buffer pass"),
                color_attachments: &[
                    attachment(&self.colour, wgpu::Color::TRANSPARENT),
                    attachment(&self.normal, wgpu::Color::TRANSPARENT),
                    attachment(&self.depth, far_depth),
                ],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &self.depth_test,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Discard,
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
                    &self.uniforms,
                    &gpu.palette_buffer,
                );
                pass.set_pipeline(&self.gbuffer);
                gpu.encode_points(&mut pass, &bind_group, stride as u32, &commands);
            }
        }
        let target = if accumulated == 0 { 0 } else { 1 - self.front };
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("cirrus quality shade pass"),
            color_attachments: &[attachment(&self.means[target], wgpu::Color::TRANSPARENT)],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
        });
        pass.set_pipeline(&self.shade);
        pass.set_bind_group(0, &self.shade_groups[target], &[]);
        pass.draw(0..3, 0..1);
        self.front = target;
    }

    /// Encodes the latest mean to sRGB, reads it back and unpads the rows.
    pub(crate) fn finish(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        transparent: bool,
    ) -> Result<RenderedImage, String> {
        // `flags.y` of `Quality`.
        queue.write_buffer(
            &self.params,
            68,
            bytemuck::bytes_of(&f32::from(u8::from(transparent))),
        );
        let [width, height] = self.size;
        let row = width * 4;
        let padded =
            row.div_ceil(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT) * wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
        let readback = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("cirrus quality readback"),
            size: u64::from(padded) * u64::from(height),
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("cirrus quality finish"),
        });
        {
            let view = self.output.create_view(&Default::default());
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("cirrus quality finish pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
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
        encoder.copy_texture_to_buffer(
            self.output.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &readback,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(padded),
                    rows_per_image: Some(height),
                },
            },
            self.output.size(),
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
            size: self.size,
            rgba,
        })
    }
}
