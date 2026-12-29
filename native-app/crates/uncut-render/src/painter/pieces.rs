//! Many small pieces in one draw.

use bytemuck::{Pod, Zeroable};
use uncut_scene::Piece;
use uncut_scene::kurbo::Affine;
use wgpu::util::{BufferInitDescriptor, DeviceExt as _};
use wgpu::{BufferUsages, Device, RenderPipeline, VertexAttribute, VertexFormat};

use crate::textures::{Sheet, WORKING};
use crate::workshop::Workshop;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Instance {
    axes: [f32; 4],
    middle: [f32; 2],
    colour: [f32; 4],
    is_round: f32,
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct TargetValues {
    size: [f32; 2],
    opacity: f32,
    rest: f32,
}

pub(super) struct PiecePress {
    pipeline: RenderPipeline,
}

impl PiecePress {
    pub fn new(device: &Device) -> Self {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("pieces"),
            source: wgpu::ShaderSource::Wgsl(include_str!("../shaders/pieces.wgsl").into()),
        });
        let attribute = |format, offset, shader_location| VertexAttribute {
            format,
            offset,
            shader_location,
        };
        let attributes = [
            attribute(VertexFormat::Float32x4, 0, 0),
            attribute(VertexFormat::Float32x2, 16, 1),
            attribute(VertexFormat::Float32x4, 24, 2),
            attribute(VertexFormat::Float32, 40, 3),
        ];
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("pieces"),
            layout: None,
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some("spread"),
                compilation_options: Default::default(),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: size_of::<Instance>() as u64,
                    step_mode: wgpu::VertexStepMode::Instance,
                    attributes: &attributes,
                })],
            },
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some("piece"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: WORKING,
                    blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleStrip,
                ..Default::default()
            },
            depth_stencil: None,
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });
        Self { pipeline }
    }

    /// Draws them into an empty sheet. `place` leads from the pieces' pixels to the sheet's.
    pub fn draw(
        &self,
        shop: &mut Workshop,
        pieces: &[Piece],
        place: Affine,
        opacity: f64,
        to: &Sheet,
    ) {
        let instances: Vec<Instance> = pieces.iter().map(|piece| instance(piece, place)).collect();
        let device = &shop.gpu.device;
        let buffer = device.create_buffer_init(&BufferInitDescriptor {
            label: Some("pieces"),
            contents: bytemuck::cast_slice(&instances),
            usage: BufferUsages::VERTEX,
        });
        let values = TargetValues {
            size: [to.size.0 as f32, to.size.1 as f32],
            opacity: opacity as f32,
            rest: 0.0,
        };
        let values = device.create_buffer_init(&BufferInitDescriptor {
            label: Some("pieces"),
            contents: bytemuck::bytes_of(&values),
            usage: BufferUsages::UNIFORM,
        });
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &self.pipeline.get_bind_group_layout(0),
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: values.as_entire_binding(),
            }],
        });
        let mut pass = shop.encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("pieces"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &to.view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                    store: wgpu::StoreOp::Store,
                },
            })],
            ..Default::default()
        });
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &group, &[]);
        pass.set_vertex_buffer(0, buffer.slice(..));
        pass.draw(0..4, 0..instances.len() as u32);
    }
}

fn instance(piece: &Piece, place: Affine) -> Instance {
    let [a, b, c, d, e, f] = (place * piece.place).as_coeffs().map(|value| value as f32);
    Instance {
        axes: [a, b, c, d],
        middle: [e, f],
        colour: piece.color.0,
        is_round: f32::from(u8::from(piece.is_round)),
    }
}
