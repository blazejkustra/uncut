use wgpu::{
    BindGroup, BindGroupEntry, BindGroupLayout, BindGroupLayoutEntry, BindingResource, BindingType,
    Buffer, BufferBinding, BufferBindingType, BufferSize, Color, CommandEncoder, Device, Face,
    LoadOp, Operations, RenderPass, RenderPassColorAttachment, RenderPassDepthStencilAttachment,
    RenderPassDescriptor, RenderPipeline, Sampler, SamplerBindingType, ShaderModule, ShaderStages,
    StoreOp, TextureFormat, TextureSampleType, TextureUsages, TextureView, TextureViewDimension,
    VertexFormat,
};

use super::VertexValues;
use crate::textures::{Sheet, WORKING, extent};

pub(super) const SHADOW_SIDE: u32 = 2048;
const SAMPLES: u32 = 4;
const DEPTH: TextureFormat = TextureFormat::Depth32Float;
const MOST_TARGETS: usize = 3;

/// The faces of a body that are drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Facing {
    Both,
    Front,
    Back,
}

const FACINGS: [Facing; 3] = [Facing::Both, Facing::Front, Facing::Back];

/// The depth alone goes first, so that nothing of a body shines through its own front.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Purpose {
    Colour,
    Depth,
}

pub(super) struct Pipelines {
    world: BindGroupLayout,
    world_in_shadow: BindGroupLayout,
    solid: BindGroupLayout,
    map: BindGroupLayout,
    colour: [RenderPipeline; 3],
    depth: [RenderPipeline; 3],
    shadow: RenderPipeline,
    compare: Sampler,
    smooth: Sampler,
}

impl Pipelines {
    pub fn new(device: &Device) -> Self {
        let both = ShaderStages::VERTEX_FRAGMENT;
        let fragment = ShaderStages::FRAGMENT;
        let layout = |entries: &[BindGroupLayoutEntry]| {
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("space"),
                entries,
            })
        };
        let world = layout(&[
            entry(0, both, uniform(false)),
            entry(1, fragment, texture(TextureSampleType::Depth)),
            entry(
                2,
                fragment,
                BindingType::Sampler(SamplerBindingType::Comparison),
            ),
        ]);
        let world_in_shadow = layout(&[entry(0, both, uniform(false))]);
        let solid = layout(&[entry(0, both, uniform(true))]);
        let map = layout(&[
            entry(
                0,
                fragment,
                texture(TextureSampleType::Float { filterable: true }),
            ),
            entry(
                1,
                fragment,
                BindingType::Sampler(SamplerBindingType::Filtering),
            ),
        ]);
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("space"),
            source: wgpu::ShaderSource::Wgsl(include_str!("../shaders/space.wgsl").into()),
        });
        let main = [&world, &solid, &map];
        let made = |purpose| {
            FACINGS.map(|facing| pipeline(device, &module, &main, Some((purpose, facing))))
        };
        let linear = wgpu::SamplerDescriptor {
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        };
        Self {
            colour: made(Purpose::Colour),
            depth: made(Purpose::Depth),
            shadow: pipeline(device, &module, &[&world_in_shadow, &solid], None),
            compare: device.create_sampler(&wgpu::SamplerDescriptor {
                compare: Some(wgpu::CompareFunction::LessEqual),
                ..linear.clone()
            }),
            smooth: device.create_sampler(&linear),
            world,
            world_in_shadow,
            solid,
            map,
        }
    }

    pub fn main(&self, purpose: Purpose, facing: Facing) -> &RenderPipeline {
        let kinds = match purpose {
            Purpose::Colour => &self.colour,
            Purpose::Depth => &self.depth,
        };
        &kinds[facing as usize]
    }

    pub fn shadow(&self) -> &RenderPipeline {
        &self.shadow
    }

    pub fn world_group(&self, device: &Device, world: &Buffer, shadow: &TextureView) -> BindGroup {
        let entries = [
            world.as_entire_binding(),
            BindingResource::TextureView(shadow),
            BindingResource::Sampler(&self.compare),
        ];
        group(device, &self.world, entries)
    }

    pub fn shadow_group(&self, device: &Device, world: &Buffer) -> BindGroup {
        group(device, &self.world_in_shadow, [world.as_entire_binding()])
    }

    /// Of all solids, each in a slot of its own.
    pub fn solid_group(&self, device: &Device, solids: &Buffer, size: usize) -> BindGroup {
        let one = BindingResource::Buffer(BufferBinding {
            buffer: solids,
            offset: 0,
            size: BufferSize::new(size as u64),
        });
        group(device, &self.solid, [one])
    }

    pub fn map_group(&self, device: &Device, map: &TextureView) -> BindGroup {
        let entries = [
            BindingResource::TextureView(map),
            BindingResource::Sampler(&self.smooth),
        ];
        group(device, &self.map, entries)
    }
}

fn group<const N: usize>(
    device: &Device,
    layout: &BindGroupLayout,
    resources: [BindingResource; N],
) -> BindGroup {
    let mut binding = 0..;
    let entries = resources.map(|resource| BindGroupEntry {
        binding: binding.next().unwrap_or_default(),
        resource,
    });
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("space"),
        layout,
        entries: &entries,
    })
}

fn entry(binding: u32, visibility: ShaderStages, ty: BindingType) -> BindGroupLayoutEntry {
    BindGroupLayoutEntry {
        binding,
        visibility,
        ty,
        count: None,
    }
}

fn uniform(has_dynamic_offset: bool) -> BindingType {
    BindingType::Buffer {
        ty: BufferBindingType::Uniform,
        has_dynamic_offset,
        min_binding_size: None,
    }
}

fn texture(sample_type: TextureSampleType) -> BindingType {
    BindingType::Texture {
        sample_type,
        view_dimension: TextureViewDimension::D2,
        multisampled: false,
    }
}

/// Without a purpose, the one of the shadow map.
fn pipeline(
    device: &Device,
    module: &ShaderModule,
    layouts: &[&BindGroupLayout],
    main: Option<(Purpose, Facing)>,
) -> RenderPipeline {
    let layouts: Vec<_> = layouts.iter().map(|layout| Some(*layout)).collect();
    let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("space"),
        bind_group_layouts: &layouts,
        ..Default::default()
    });
    let attributes = wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3, 2 => Float32x2];
    debug_assert_eq!(attributes[2].format, VertexFormat::Float32x2);
    let targets = [Some(wgpu::ColorTargetState {
        format: WORKING,
        blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
        write_mask: match main {
            Some((Purpose::Depth, _)) => wgpu::ColorWrites::empty(),
            _ => wgpu::ColorWrites::ALL,
        },
    })];
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("space"),
        layout: Some(&layout),
        vertex: wgpu::VertexState {
            module,
            entry_point: Some(main.map_or("place_in_shadow", |_| "place")),
            compilation_options: Default::default(),
            buffers: &[Some(wgpu::VertexBufferLayout {
                array_stride: size_of::<VertexValues>() as u64,
                step_mode: wgpu::VertexStepMode::Vertex,
                attributes: &attributes,
            })],
        },
        fragment: main.map(|_| wgpu::FragmentState {
            module,
            entry_point: Some("shine"),
            compilation_options: Default::default(),
            targets: &targets,
        }),
        primitive: wgpu::PrimitiveState {
            cull_mode: match main {
                Some((_, Facing::Front)) => Some(Face::Back),
                Some((_, Facing::Back)) => Some(Face::Front),
                _ => None,
            },
            ..Default::default()
        },
        depth_stencil: Some(wgpu::DepthStencilState {
            format: DEPTH,
            depth_write_enabled: Some(true),
            depth_compare: Some(wgpu::CompareFunction::LessEqual),
            stencil: Default::default(),
            bias: Default::default(),
        }),
        multisample: wgpu::MultisampleState {
            count: if main.is_some() { SAMPLES } else { 1 },
            ..Default::default()
        },
        multiview_mask: None,
        cache: None,
    })
}

/// What the solids are drawn into on their way to a picture.
pub(super) struct Targets {
    pub shadow_map: TextureView,
    has_shadows: bool,
    /// For surfaces without a map.
    pub blank: TextureView,
    /// The colours and depths of every sample, for the sizes used last.
    sampled: Vec<((u32, u32), [TextureView; 2])>,
}

impl Targets {
    pub fn new(device: &Device) -> Self {
        let bound = TextureUsages::TEXTURE_BINDING;
        let drawn = TextureUsages::RENDER_ATTACHMENT | bound;
        Self {
            shadow_map: view(device, (1, 1), DEPTH, 1, drawn),
            has_shadows: false,
            blank: view(device, (1, 1), WORKING, 1, bound),
            sampled: Vec::new(),
        }
    }

    /// Most spaces have no shadows, and the map for them takes 16 MB.
    pub fn ready_shadows(&mut self, device: &Device) {
        if !self.has_shadows {
            let drawn = TextureUsages::RENDER_ATTACHMENT | TextureUsages::TEXTURE_BINDING;
            self.shadow_map = view(device, (SHADOW_SIDE, SHADOW_SIDE), DEPTH, 1, drawn);
            self.has_shadows = true;
        }
    }

    pub fn shadow_pass<'a>(&self, encoder: &'a mut CommandEncoder) -> RenderPass<'a> {
        encoder.begin_render_pass(&RenderPassDescriptor {
            label: Some("shadow"),
            depth_stencil_attachment: Some(depth(&self.shadow_map, StoreOp::Store)),
            ..Default::default()
        })
    }

    pub fn main_pass<'a>(
        &mut self,
        device: &Device,
        encoder: &'a mut CommandEncoder,
        to: &Sheet,
    ) -> RenderPass<'a> {
        let [colours, depths] = self.of_size(device, to.size);
        encoder.begin_render_pass(&RenderPassDescriptor {
            label: Some("space"),
            color_attachments: &[Some(RenderPassColorAttachment {
                view: colours,
                depth_slice: None,
                resolve_target: Some(&to.view),
                ops: Operations {
                    load: LoadOp::Clear(Color::TRANSPARENT),
                    store: StoreOp::Discard,
                },
            })],
            depth_stencil_attachment: Some(depth(depths, StoreOp::Discard)),
            ..Default::default()
        })
    }

    fn of_size(&mut self, device: &Device, size: (u32, u32)) -> &[TextureView; 2] {
        match self.sampled.iter().position(|(own, _)| *own == size) {
            Some(known) => {
                let known = self.sampled.remove(known);
                self.sampled.push(known);
            }
            None => {
                if self.sampled.len() >= MOST_TARGETS {
                    self.sampled.remove(0);
                }
                let usage = TextureUsages::RENDER_ATTACHMENT | TextureUsages::TRANSIENT_ATTACHMENT;
                let made =
                    [WORKING, DEPTH].map(|format| view(device, size, format, SAMPLES, usage));
                self.sampled.push((size, made));
            }
        }
        &self.sampled[self.sampled.len() - 1].1
    }
}

fn depth(view: &TextureView, store: StoreOp) -> RenderPassDepthStencilAttachment<'_> {
    RenderPassDepthStencilAttachment {
        view,
        depth_ops: Some(Operations {
            load: LoadOp::Clear(1.0),
            store,
        }),
        stencil_ops: None,
    }
}

fn view(
    device: &Device,
    size: (u32, u32),
    format: TextureFormat,
    sample_count: u32,
    usage: TextureUsages,
) -> TextureView {
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("space"),
        size: extent(size),
        mip_level_count: 1,
        sample_count,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage,
        view_formats: &[],
    });
    texture.create_view(&wgpu::TextureViewDescriptor::default())
}
