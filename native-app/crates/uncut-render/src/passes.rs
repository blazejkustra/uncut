//! The compositor's own draws: one pipeline per program, one shape of bindings for all of them.

use std::collections::HashMap;

use bytemuck::Pod;
use wgpu::{
    BindGroup, BindGroupEntry, BindGroupLayout, BindGroupLayoutEntry, BindingResource, BindingType,
    BlendComponent, BlendFactor, BlendOperation, BlendState, Buffer, BufferBinding, BufferUsages,
    CommandEncoder, Device, LoadOp, PipelineLayout, Queue, RenderPipeline, Sampler, ShaderModule,
    ShaderStages, TextureFormat, TextureUsages, TextureView, TextureViewDimension,
};

use crate::RenderError;
use crate::textures::{Sheet, WORKING};

/// Room for the values of one draw. The largest are the 32 stops of a gradient.
const SLOT: usize = 768;
const SLOTS_PER_CHUNK: usize = 128;
/// The pictures a draw reads at most.
const PICTURES: usize = 3;
const VOLUME: u32 = 4;
const SAMPLER: u32 = 5;
const GRADES: u32 = 6;
pub(crate) const LEARNED_ENTRY: &str = "uncut_colour";

/// A fragment shader and the file it is in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Program {
    /// Scales the rows of footage and turns them into RGB.
    FootageAcross,
    /// Scales its columns, maps its tones and lays it down.
    FootageOnto,
    /// The same with the effects that look at one pixel, a mask and what lies on the picture.
    FootageFinished,
    /// Lays down a picture whose effects look around, or takes the next step with it.
    Plate,
    /// The mean colour of each block of a picture.
    Blocks,
    /// The bright parts of a picture, in half its size.
    Bright,
    /// Grain, a vignette and bars without the picture under them.
    Overlaid,
    Lay,
    Solid,
    Gradient,
    Halve,
    Blur,
    Grow,
    /// Shows a picture where another one is opaque.
    Mask,
    /// Puts a shadow and light behind a picture.
    Dress,
    /// Mixes the colours of a picture with those beneath it.
    Mix,
    Tilt,
    /// Blurs faces and takes the background away.
    Seen,
    /// A shader from a graphic, by the hash of its source. `learn` has to have seen it.
    Learned(u64),
    /// The finished picture, for eyes.
    Show,
    /// The finished picture, for encoders.
    Luma,
    Chroma,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Source {
    Footage,
    Plate,
    Lay,
    Gradient,
    Blur,
    Dress,
    Tilt,
    Seen,
    Show,
    Learned(u64),
}

impl Program {
    fn entry(self) -> (Source, &'static str) {
        match self {
            Self::FootageAcross => (Source::Footage, "across"),
            Self::FootageOnto => (Source::Footage, "onto"),
            Self::FootageFinished => (Source::Footage, "onto_finished"),
            Self::Plate => (Source::Plate, "plate"),
            Self::Blocks => (Source::Plate, "blocks"),
            Self::Bright => (Source::Plate, "bright"),
            Self::Overlaid => (Source::Plate, "overlaid"),
            Self::Lay => (Source::Lay, "lay"),
            Self::Solid => (Source::Lay, "solid"),
            Self::Gradient => (Source::Gradient, "gradient"),
            Self::Halve => (Source::Blur, "halve"),
            Self::Blur => (Source::Blur, "blur"),
            Self::Grow => (Source::Blur, "grow"),
            Self::Mask => (Source::Dress, "masked"),
            Self::Dress => (Source::Dress, "dressed"),
            Self::Mix => (Source::Dress, "mixed"),
            Self::Tilt => (Source::Tilt, "tilted"),
            Self::Seen => (Source::Seen, "seen"),
            Self::Learned(digest) => (Source::Learned(digest), LEARNED_ENTRY),
            Self::Show => (Source::Show, "show"),
            Self::Luma => (Source::Show, "luma"),
            Self::Chroma => (Source::Show, "chroma"),
        }
    }
}

impl Source {
    fn wgsl(self) -> String {
        let own = match self {
            Self::Footage => concat!(
                include_str!("shaders/finish.wgsl"),
                include_str!("shaders/footage.wgsl")
            ),
            Self::Plate => concat!(
                include_str!("shaders/finish.wgsl"),
                include_str!("shaders/plate.wgsl")
            ),
            Self::Lay => include_str!("shaders/lay.wgsl"),
            Self::Gradient => include_str!("shaders/gradient.wgsl"),
            Self::Blur => include_str!("shaders/blur.wgsl"),
            Self::Dress => include_str!("shaders/dress.wgsl"),
            Self::Tilt => include_str!("shaders/tilt.wgsl"),
            Self::Seen => include_str!("shaders/seen.wgsl"),
            Self::Show => include_str!("shaders/show.wgsl"),
            Self::Learned(_) => "",
        };
        [
            include_str!("shaders/common.wgsl"),
            include_str!("shaders/cover.wgsl"),
            own,
        ]
        .concat()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Blend {
    Replace,
    /// Premultiplied, over what is there.
    Over,
    Add,
    /// These two mix the colours with those beneath, which have to be opaque.
    Screen,
    Multiply,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Before {
    Keep,
    Clear([f32; 4]),
}

impl Before {
    pub const EMPTY: Self = Self::Clear([0.0; 4]);
}

/// Pixels of a target: x, y, width and height.
pub(crate) type Area = [u32; 4];

pub(crate) struct Draw<'a, V> {
    pub program: Program,
    pub values: &'a V,
    pub pictures: &'a [&'a TextureView],
    pub volume: Option<&'a TextureView>,
    pub to: &'a TextureView,
    pub format: TextureFormat,
    pub area: Area,
    pub before: Before,
    pub blend: Blend,
}

/// A draw with everything the GPU needs for it.
pub(crate) struct ReadyDraw {
    group: BindGroup,
    pipeline: RenderPipeline,
    label: &'static str,
    offset: u32,
    area: Area,
}

/// Draws on one picture, in one go.
pub(crate) fn encode(
    encoder: &mut CommandEncoder,
    to: &TextureView,
    before: Before,
    draws: &[ReadyDraw],
) {
    let load = match before {
        Before::Keep => LoadOp::Load,
        Before::Clear([r, g, b, a]) => LoadOp::Clear(wgpu::Color {
            r: r.into(),
            g: g.into(),
            b: b.into(),
            a: a.into(),
        }),
    };
    let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: draws.first().map(|draw| draw.label),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view: to,
            depth_slice: None,
            resolve_target: None,
            ops: wgpu::Operations {
                load,
                store: wgpu::StoreOp::Store,
            },
        })],
        ..Default::default()
    });
    for draw in draws {
        let [x, y, width, height] = draw.area;
        pass.set_scissor_rect(x, y, width, height);
        pass.set_pipeline(&draw.pipeline);
        pass.set_bind_group(0, &draw.group, &[draw.offset]);
        pass.draw(0..3, 0..1);
    }
}

pub(crate) struct Passes {
    device: Device,
    layout: BindGroupLayout,
    pipeline_layout: PipelineLayout,
    sampler: Sampler,
    blank: TextureView,
    blank_volume: TextureView,
    modules: HashMap<Source, ShaderModule>,
    pipelines: HashMap<(Program, TextureFormat, Blend), RenderPipeline>,
    chunks: Vec<Buffer>,
    /// The values of this picture's draws, a slot for each.
    values: Vec<u8>,
}

impl Passes {
    pub fn new(device: &Device) -> Self {
        let layout = bindings(device);
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: None,
            bind_group_layouts: &[Some(&layout)],
            ..Default::default()
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        Self {
            blank: Sheet::new(device, (1, 1), WORKING, TextureUsages::TEXTURE_BINDING).view,
            blank_volume: volume(device, 1).1,
            device: device.clone(),
            layout,
            pipeline_layout,
            sampler,
            modules: HashMap::new(),
            pipelines: HashMap::new(),
            chunks: Vec::new(),
            values: Vec::new(),
        }
    }

    /// Takes a shader in, unless it is known. Its module has an `everywhere` and a `LEARNED_ENTRY`
    /// of its own, and was checked.
    pub fn learn(
        &mut self,
        digest: u64,
        wgsl: impl FnOnce() -> Result<String, RenderError>,
    ) -> Result<Program, RenderError> {
        let source = Source::Learned(digest);
        if !self.modules.contains_key(&source) {
            let module = self
                .device
                .create_shader_module(wgpu::ShaderModuleDescriptor {
                    label: Some(LEARNED_ENTRY),
                    source: wgpu::ShaderSource::Wgsl(wgsl()?.into()),
                });
            self.modules.insert(source, module);
        }
        Ok(Program::Learned(digest))
    }

    #[cfg(test)]
    pub fn has_ready(&self, program: Program) -> bool {
        self.pipelines
            .keys()
            .any(|(known, format, _)| *known == program && *format == WORKING)
    }

    pub fn begin(&mut self) {
        self.values.clear();
    }

    /// Hands the values of all draws to the GPU. Called once, before the draws are submitted.
    pub fn finish(&self, queue: &Queue) {
        let pieces = self.values.chunks(SLOT * SLOTS_PER_CHUNK);
        for (chunk, values) in self.chunks.iter().zip(pieces) {
            queue.write_buffer(chunk, 0, values);
        }
    }

    /// `grades` are colours to look the picture's own up in, beside those of `Draw::volume`. Nothing
    /// when no pixel may change.
    pub fn ready<V: Pod>(
        &mut self,
        draw: &Draw<V>,
        grades: Option<&TextureView>,
    ) -> Option<ReadyDraw> {
        let [_, _, width, height] = draw.area;
        if width == 0 || height == 0 {
            return None;
        }
        let (chunk, offset) = self.store(bytemuck::bytes_of(draw.values));
        Some(ReadyDraw {
            group: self.group(chunk, draw.pictures, [draw.volume, grades]),
            pipeline: self.pipeline(draw.program, draw.format, draw.blend),
            label: draw.program.entry().1,
            offset,
            area: draw.area,
        })
    }

    fn store(&mut self, values: &[u8]) -> (usize, u32) {
        debug_assert!(values.len() <= SLOT, "{} bytes of values", values.len());
        let slot = self.values.len() / SLOT;
        self.values.extend_from_slice(values);
        self.values.resize((slot + 1) * SLOT, 0);
        let (chunk, slot) = (slot / SLOTS_PER_CHUNK, slot % SLOTS_PER_CHUNK);
        if chunk == self.chunks.len() {
            self.chunks
                .push(self.device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("values"),
                    size: (SLOT * SLOTS_PER_CHUNK) as u64,
                    usage: BufferUsages::UNIFORM | BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                }));
        }
        (chunk, (slot * SLOT) as u32)
    }

    fn group(
        &self,
        chunk: usize,
        pictures: &[&TextureView],
        volumes: [Option<&TextureView>; 2],
    ) -> BindGroup {
        let picture = |index: usize| {
            let view = pictures.get(index).copied().unwrap_or(&self.blank);
            BindGroupEntry {
                binding: index as u32 + 1,
                resource: BindingResource::TextureView(view),
            }
        };
        let values = BufferBinding {
            buffer: &self.chunks[chunk],
            offset: 0,
            size: wgpu::BufferSize::new(SLOT as u64),
        };
        let [volume, grades] = volumes.map(|volume| volume.unwrap_or(&self.blank_volume));
        self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &self.layout,
            entries: &[
                BindGroupEntry {
                    binding: 0,
                    resource: BindingResource::Buffer(values),
                },
                picture(0),
                picture(1),
                picture(2),
                BindGroupEntry {
                    binding: VOLUME,
                    resource: BindingResource::TextureView(volume),
                },
                BindGroupEntry {
                    binding: SAMPLER,
                    resource: BindingResource::Sampler(&self.sampler),
                },
                BindGroupEntry {
                    binding: GRADES,
                    resource: BindingResource::TextureView(grades),
                },
            ],
        })
    }

    fn pipeline(
        &mut self,
        program: Program,
        format: TextureFormat,
        blend: Blend,
    ) -> RenderPipeline {
        let key = (program, format, blend);
        if let Some(known) = self.pipelines.get(&key) {
            return known.clone();
        }
        let (source, entry) = program.entry();
        let device = &self.device;
        let module = self.modules.entry(source).or_insert_with(|| {
            device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some(entry),
                source: wgpu::ShaderSource::Wgsl(source.wgsl().into()),
            })
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some(entry),
            layout: Some(&self.pipeline_layout),
            vertex: wgpu::VertexState {
                module,
                entry_point: Some("everywhere"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            fragment: Some(wgpu::FragmentState {
                module,
                entry_point: Some(entry),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: blend.state(),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });
        self.pipelines.insert(key, pipeline.clone());
        pipeline
    }
}

impl Blend {
    fn state(self) -> Option<BlendState> {
        let sum = BlendComponent {
            src_factor: BlendFactor::One,
            dst_factor: BlendFactor::One,
            operation: BlendOperation::Add,
        };
        let mixing = |src_factor, dst_factor| {
            Some(BlendState {
                color: BlendComponent {
                    src_factor,
                    dst_factor,
                    operation: BlendOperation::Add,
                },
                alpha: BlendComponent::OVER,
            })
        };
        match self {
            Self::Replace => None,
            Self::Screen => mixing(BlendFactor::One, BlendFactor::OneMinusSrc),
            Self::Multiply => mixing(BlendFactor::Dst, BlendFactor::OneMinusSrcAlpha),
            Self::Over => Some(BlendState::PREMULTIPLIED_ALPHA_BLENDING),
            Self::Add => Some(BlendState {
                color: sum,
                alpha: sum,
            }),
        }
    }
}

fn bindings(device: &Device) -> BindGroupLayout {
    let entry = |binding, ty| BindGroupLayoutEntry {
        binding,
        visibility: ShaderStages::FRAGMENT,
        ty,
        count: None,
    };
    let texture = |view_dimension| BindingType::Texture {
        sample_type: wgpu::TextureSampleType::Float { filterable: true },
        view_dimension,
        multisampled: false,
    };
    let values = BindingType::Buffer {
        ty: wgpu::BufferBindingType::Uniform,
        has_dynamic_offset: true,
        min_binding_size: None,
    };
    let mut entries = vec![entry(0, values)];
    entries.extend((1..=PICTURES as u32).map(|at| entry(at, texture(TextureViewDimension::D2))));
    entries.push(entry(VOLUME, texture(TextureViewDimension::D3)));
    let sampler = BindingType::Sampler(wgpu::SamplerBindingType::Filtering);
    entries.push(entry(SAMPLER, sampler));
    entries.push(entry(GRADES, texture(TextureViewDimension::D3)));
    device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: None,
        entries: &entries,
    })
}

/// An empty cube of colours, `side` in each direction.
pub(crate) fn volume(device: &Device, side: u32) -> (wgpu::Texture, TextureView) {
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("colour table"),
        size: wgpu::Extent3d {
            width: side,
            height: side,
            depth_or_array_layers: side,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D3,
        format: WORKING,
        usage: TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST,
        view_formats: &[],
    });
    let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
    (texture, view)
}
