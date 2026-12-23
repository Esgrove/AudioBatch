//! Immutable render pipelines and binding layouts of the particle passes, and the helpers that create their resources.

use iced_baseview::wgpu;

use super::particle::PARTICLE_STRIDE;
use super::source::ParticleStyle;

/// Bytes of the shader's parameter block.
pub(super) const UNIFORM_BYTES: u64 = 32;
/// Linear-light format of every intermediate target.
pub(super) const ENERGY_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;

/// Pipelines and layouts that every history of one renderer shares.
pub(super) struct ParticlePasses {
    /// Draws the retained picture scaled by the fade.
    pub(super) fade: wgpu::RenderPipeline,
    /// Copies a picture into a target of another size.
    pub(super) resample: wgpu::RenderPipeline,
    /// Adds the new particles as Gaussian sprites.
    pub(super) particles: wgpu::RenderPipeline,
    /// Halves a picture for the glow chain.
    pub(super) downsample: wgpu::RenderPipeline,
    /// Adds a glow level into the next larger one.
    pub(super) upsample: wgpu::RenderPipeline,
    /// Tone maps the picture and its glow into the plot.
    pub(super) composite: wgpu::RenderPipeline,
    /// Whether the output format stores sRGB values without encoding them itself.
    pub(super) encode_output: bool,
    /// Layout of the parameter block.
    uniform_layout: wgpu::BindGroupLayout,
    /// Layout of the sampled source, glow, and solid field.
    texture_layout: wgpu::BindGroupLayout,
    /// Linear sampler that clamps at the edges.
    sampler: wgpu::Sampler,
}

/// What distinguishes one full-screen or particle pipeline from the others.
struct PassDescription<'a> {
    /// Fragment entry point, which also labels the pipeline.
    fragment: &'a str,
    /// Format of the pass's target.
    format: wgpu::TextureFormat,
    /// How the pass combines with its target.
    blend: Option<wgpu::BlendState>,
    /// Draws particle instances instead of one full-screen triangle.
    instanced: bool,
}

impl ParticlePasses {
    /// Compiles the pipelines for an output format on Iced's existing device, with a plugin's look built in.
    pub(super) fn new(device: &wgpu::Device, format: wgpu::TextureFormat, style: &ParticleStyle) -> Self {
        let uniform_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("particle parameters layout"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: wgpu::BufferSize::new(UNIFORM_BYTES),
                },
                count: None,
            }],
        });
        let texture_entry = |binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable: true },
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        };
        let texture_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("particle textures layout"),
            entries: &[
                texture_entry(0),
                texture_entry(1),
                texture_entry(3),
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("particle pipeline layout"),
            bind_group_layouts: &[&uniform_layout, &texture_layout],
            push_constant_ranges: &[],
        });
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("particle shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("particles.wgsl").into()),
        });
        let additive = wgpu::BlendComponent {
            src_factor: wgpu::BlendFactor::One,
            dst_factor: wgpu::BlendFactor::One,
            operation: wgpu::BlendOperation::Add,
        };
        let additive = wgpu::BlendState {
            color: additive,
            alpha: additive,
        };
        let constants = style.shader_constants();
        let pipeline =
            |description: PassDescription<'_>| render_pipeline(device, &layout, &module, &constants, &description);
        let energy_pass = |fragment, blend| {
            pipeline(PassDescription {
                fragment,
                format: ENERGY_FORMAT,
                blend,
                instanced: false,
            })
        };
        Self {
            fade: energy_pass("fade_fragment", None),
            resample: energy_pass("resample_fragment", None),
            particles: pipeline(PassDescription {
                fragment: "particle_fragment",
                format: ENERGY_FORMAT,
                blend: Some(additive),
                instanced: true,
            }),
            downsample: energy_pass("downsample_fragment", None),
            upsample: energy_pass("upsample_fragment", Some(additive)),
            composite: pipeline(PassDescription {
                fragment: "composite_fragment",
                format,
                blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                instanced: false,
            }),
            encode_output: !format.is_srgb(),
            sampler: device.create_sampler(&wgpu::SamplerDescriptor {
                label: Some("particle linear clamp"),
                mag_filter: wgpu::FilterMode::Linear,
                min_filter: wgpu::FilterMode::Linear,
                ..wgpu::SamplerDescriptor::default()
            }),
            uniform_layout,
            texture_layout,
        }
    }

    /// Binds a parameter block for every pass.
    pub(super) fn uniform_group(&self, device: &wgpu::Device, uniforms: &wgpu::Buffer) -> wgpu::BindGroup {
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("particle parameters"),
            layout: &self.uniform_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: uniforms.as_entire_binding(),
            }],
        })
    }

    /// Binds one texture as the only source of an intermediate pass.
    /// It fills every texture slot, because binding an unused texture
    /// that is also the pass's target would still create a wgpu feedback hazard.
    pub(super) fn source_group(&self, device: &wgpu::Device, source: &wgpu::TextureView) -> wgpu::BindGroup {
        self.composite_group(device, source, source, source)
    }

    /// Binds the accumulated picture, its glow, and its solid field, none of which may be the pass's target.
    pub(super) fn composite_group(
        &self,
        device: &wgpu::Device,
        source: &wgpu::TextureView,
        bloom: &wgpu::TextureView,
        field: &wgpu::TextureView,
    ) -> wgpu::BindGroup {
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("particle sampled energy"),
            layout: &self.texture_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(source),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(bloom),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(&self.sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::TextureView(field),
                },
            ],
        })
    }
}

/// Starts a pass on one target, which is cleared first or keeps its pixels.
/// Only the benchmark renderer asks for timestamps at the boundaries of a pass.
pub(super) fn begin_pass<'a>(
    encoder: &'a mut wgpu::CommandEncoder,
    target: &'a wgpu::TextureView,
    label: &'a str,
    clear: bool,
    timestamp_writes: Option<wgpu::RenderPassTimestampWrites<'a>>,
) -> wgpu::RenderPass<'a> {
    encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some(label),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view: target,
            depth_slice: None,
            resolve_target: None,
            ops: wgpu::Operations {
                load: if clear {
                    wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT)
                } else {
                    wgpu::LoadOp::Load
                },
                store: wgpu::StoreOp::Store,
            },
        })],
        timestamp_writes,
        ..wgpu::RenderPassDescriptor::default()
    })
}

/// Makes one linear-light target. wgpu keeps its texture alive through the view and clears it before its first use.
pub(super) fn energy_target(device: &wgpu::Device, size: [u32; 2]) -> wgpu::TextureView {
    let [width, height] = size;
    device
        .create_texture(&wgpu::TextureDescriptor {
            label: Some("particle persistent energy"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: ENERGY_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        })
        .create_view(&wgpu::TextureViewDescriptor::default())
}

/// Creates the pipeline of one pass.
fn render_pipeline(
    device: &wgpu::Device,
    layout: &wgpu::PipelineLayout,
    module: &wgpu::ShaderModule,
    constants: &[(&str, f64)],
    description: &PassDescription<'_>,
) -> wgpu::RenderPipeline {
    let attributes = wgpu::vertex_attr_array![
        0 => Float32x2,
        1 => Float32,
        2 => Float32x3,
        3 => Float32,
        4 => Float32,
        5 => Float32
    ];
    let instances = [wgpu::VertexBufferLayout {
        array_stride: PARTICLE_STRIDE,
        step_mode: wgpu::VertexStepMode::Instance,
        attributes: &attributes,
    }];
    let compilation_options = wgpu::PipelineCompilationOptions {
        constants,
        ..wgpu::PipelineCompilationOptions::default()
    };
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some(description.fragment),
        layout: Some(layout),
        vertex: wgpu::VertexState {
            module,
            entry_point: Some(if description.instanced {
                "particle_vertex"
            } else {
                "screen_vertex"
            }),
            compilation_options: compilation_options.clone(),
            buffers: if description.instanced { &instances } else { &[] },
        },
        primitive: wgpu::PrimitiveState::default(),
        depth_stencil: None,
        multisample: wgpu::MultisampleState::default(),
        fragment: Some(wgpu::FragmentState {
            module,
            entry_point: Some(description.fragment),
            compilation_options,
            targets: &[Some(wgpu::ColorTargetState {
                format: description.format,
                blend: description.blend,
                write_mask: wgpu::ColorWrites::ALL,
            })],
        }),
        multiview: None,
        cache: None,
    })
}
