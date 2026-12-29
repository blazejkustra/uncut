//! Draws solids with their light, their shadows and what surrounds them.

mod pipelines;
mod sun;

use std::collections::HashMap;

use bytemuck::{Pod, Zeroable};
use uncut_scene::kurbo::Affine;
use uncut_scene::{Color, Environment, Lamp, Matrix, Part, SpaceDrawing, Triangles, scale_of};
use wgpu::util::{BufferInitDescriptor, DeviceExt as _};
use wgpu::{BindGroup, Buffer, BufferUsages, Device, RenderPass, TextureView};

use crate::textures::Sheet;
use crate::workshop::Workshop;
use pipelines::{Facing, Pipelines, Purpose, Targets};
use sun::Sun;

const MOST_LAMPS: usize = 8;
/// Where the values of one solid start after those of the one before.
const SLOT: usize = 256;
const MOST_MESHES: usize = 512;
/// What lets more light through casts no shadow.
const CASTS_FROM: f32 = 0.5;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct VertexValues {
    position: [f32; 3],
    normal: [f32; 3],
    uv: [f32; 2],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct LampValues {
    place: [f32; 4],
    color: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct WorldValues {
    view: [[f32; 4]; 4],
    sun: [[f32; 4]; 4],
    eye: [f32; 3],
    grain: f32,
    lamps: u32,
    environment: u32,
    caster: i32,
    fineness: f32,
    lamp: [LampValues; MOST_LAMPS],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct SolidValues {
    place: [[f32; 4]; 4],
    normals: [[f32; 4]; 4],
    color: [f32; 4],
    emissive: [f32; 4],
    metalness: f32,
    roughness: f32,
    is_unlit: u32,
    has_map: u32,
    is_mirrored: u32,
    rest: [u32; 3],
}

struct Loaded {
    vertices: Buffer,
    indices: Buffer,
    count: u32,
}

/// What is drawn, through a box of a size, whose pixels `place` leads to those of the picture.
pub(crate) struct Sight<'a> {
    pub space: &'a SpaceDrawing,
    pub size: [f64; 2],
    pub place: Affine,
    /// The pictures on its surfaces, in the order of `SpaceDrawing::maps`.
    pub maps: &'a [Sheet],
}

pub(crate) struct Stage {
    pipelines: Pipelines,
    targets: Targets,
    meshes: HashMap<u64, Loaded>,
}

/// The bind groups of one drawing.
struct Groups {
    world: BindGroup,
    world_in_shadow: BindGroup,
    solids: BindGroup,
    maps: Vec<BindGroup>,
    no_map: BindGroup,
}

/// A solid in the order it is drawn in.
struct Placed<'a> {
    index: usize,
    part: &'a Part,
    is_mirrored: bool,
}

impl Placed<'_> {
    fn facing(&self) -> Facing {
        match (self.part.mesh.is_closed, self.is_mirrored) {
            (false, _) => Facing::Both,
            (true, false) => Facing::Front,
            (true, true) => Facing::Back,
        }
    }

    /// Whether what lies behind it may be seen through it.
    fn is_clear(&self) -> bool {
        self.part.color.0[3] < 1.0 || self.part.map.is_some()
    }
}

impl Stage {
    pub fn new(device: &Device) -> Self {
        Self {
            pipelines: Pipelines::new(device),
            targets: Targets::new(device),
            meshes: HashMap::new(),
        }
    }

    /// Lets go of all but its programs, which take long to compile.
    pub fn clear(&mut self, device: &Device) {
        self.targets = Targets::new(device);
        self.meshes.clear();
    }

    pub fn draw(&mut self, shop: &mut Workshop, sight: &Sight, to: &Sheet) {
        let device = &shop.gpu.device;
        let parts = &sight.space.parts;
        self.load(device, parts);
        let view = onto_picture(sight.place, sight.size, to.size)
            .then_inner(&sight.space.camera.view(sight.size[0] / sight.size[1]));
        let is_turned_over = sight.place.determinant() < 0.0;
        let mut placed: Vec<Placed> = (parts.iter().enumerate())
            .map(|(index, part)| Placed {
                index,
                part,
                is_mirrored: is_turned_over != (part.place.volume() < 0.0),
            })
            .collect();
        placed.sort_by_cached_key(|one| (one.is_clear(), nearness(one, sight.space)));
        let sun = Sun::of(sight.space);
        if sun.is_some() {
            self.targets.ready_shadows(device);
        }
        let groups = self.groups(device, sight, &world_values(sight, &view, &sun), &placed);
        let encoder = &mut shop.encoder;
        if sun.is_some() {
            let mut pass = self.targets.shadow_pass(encoder);
            pass.set_bind_group(0, &groups.world_in_shadow, &[]);
            pass.set_pipeline(self.pipelines.shadow());
            let casts = |one: &&Placed| one.part.color.0[3] >= CASTS_FROM;
            for one in placed.iter().filter(casts) {
                self.draw_mesh(&mut pass, &groups, one);
            }
        }
        let mut pass = self.targets.main_pass(device, encoder, to);
        pass.set_bind_group(0, &groups.world, &[]);
        for one in &placed {
            let map = one.part.map.and_then(|map| groups.maps.get(map));
            pass.set_bind_group(2, map.unwrap_or(&groups.no_map), &[]);
            let facing = one.facing();
            let is_faded = one.part.color.0[3] < 1.0 && one.part.map.is_none();
            if is_faded {
                pass.set_pipeline(self.pipelines.main(Purpose::Depth, facing));
                self.draw_mesh(&mut pass, &groups, one);
            }
            let facing = if one.is_clear() { facing } else { Facing::Both };
            pass.set_pipeline(self.pipelines.main(Purpose::Colour, facing));
            self.draw_mesh(&mut pass, &groups, one);
        }
    }

    fn draw_mesh(&self, pass: &mut RenderPass, groups: &Groups, one: &Placed) {
        let Some(mesh) = self.meshes.get(&one.part.mesh.key) else {
            return;
        };
        pass.set_bind_group(1, &groups.solids, &[(one.index * SLOT) as u32]);
        pass.set_vertex_buffer(0, mesh.vertices.slice(..));
        pass.set_index_buffer(mesh.indices.slice(..), wgpu::IndexFormat::Uint32);
        pass.draw_indexed(0..mesh.count, 0, 0..1);
    }

    fn load(&mut self, device: &Device, parts: &[Part]) {
        if self.meshes.len() > MOST_MESHES {
            self.meshes.clear();
        }
        for part in parts.iter().filter(|part| !part.mesh.indices.is_empty()) {
            let mesh = &part.mesh;
            self.meshes
                .entry(mesh.key)
                .or_insert_with(|| loaded(device, mesh));
        }
    }

    fn groups(
        &self,
        device: &Device,
        sight: &Sight,
        world: &WorldValues,
        placed: &[Placed],
    ) -> Groups {
        let mut solids = vec![0_u8; SLOT * placed.len().max(1)];
        for one in placed {
            let values = solid_values(one);
            let bytes = bytemuck::bytes_of(&values);
            solids[one.index * SLOT..][..bytes.len()].copy_from_slice(bytes);
        }
        let uniform = |contents: &[u8]| {
            device.create_buffer_init(&BufferInitDescriptor {
                label: Some("space"),
                contents,
                usage: BufferUsages::UNIFORM,
            })
        };
        let world = uniform(bytemuck::bytes_of(world));
        let map = |view: &TextureView| self.pipelines.map_group(device, view);
        Groups {
            world: self
                .pipelines
                .world_group(device, &world, &self.targets.shadow_map),
            world_in_shadow: self.pipelines.shadow_group(device, &world),
            solids: self
                .pipelines
                .solid_group(device, &uniform(&solids), size_of::<SolidValues>()),
            maps: sight.maps.iter().map(|sheet| map(&sheet.view)).collect(),
            no_map: map(&self.targets.blank),
        }
    }
}

/// Leads from a picture from -1 to 1 in a box to one from -1 to 1 in a sheet.
fn onto_picture(place: Affine, box_size: [f64; 2], sheet: (u32, u32)) -> Matrix {
    let [width, height] = [f64::from(sheet.0), f64::from(sheet.1)];
    let from_unit = Affine::scale_non_uniform(box_size[0] / 2.0, -box_size[1] / 2.0)
        * Affine::translate((1.0, -1.0));
    let to_unit =
        Affine::translate((-1.0, 1.0)) * Affine::scale_non_uniform(2.0 / width, -2.0 / height);
    let [a, b, c, d, e, f] = (to_unit * place * from_unit).as_coeffs();
    Matrix([
        [a, b, 0.0, 0.0],
        [c, d, 0.0, 0.0],
        [0.0, 0.0, 1.0, 0.0],
        [e, f, 0.0, 1.0],
    ])
}

/// Smaller for what is farther away.
fn nearness(one: &Placed, space: &SpaceDrawing) -> i64 {
    const STEPS: f64 = 1e6;
    let at = one.part.place.point(one.part.mesh.middle());
    let eye = space.camera.position;
    let away: f64 = (0..3).map(|axis| (at[axis] - eye[axis]).powi(2)).sum();
    -(away.sqrt() * STEPS) as i64
}

fn loaded(device: &Device, mesh: &Triangles) -> Loaded {
    let corners = mesh.corners.iter().map(|corner| VertexValues {
        position: corner.position,
        normal: corner.normal,
        uv: corner.uv,
    });
    let corners: Vec<VertexValues> = corners.collect();
    let buffer = |contents: &[u8], usage| {
        device.create_buffer_init(&BufferInitDescriptor {
            label: Some("solid"),
            contents,
            usage,
        })
    };
    Loaded {
        vertices: buffer(bytemuck::cast_slice(&corners), BufferUsages::VERTEX),
        indices: buffer(bytemuck::cast_slice(&mesh.indices), BufferUsages::INDEX),
        count: mesh.indices.len() as u32,
    }
}

fn small(matrix: &Matrix) -> [[f32; 4]; 4] {
    matrix.0.map(|column| column.map(|value| value as f32))
}

fn world_values(sight: &Sight, view: &Matrix, sun: &Option<Sun>) -> WorldValues {
    let space = sight.space;
    let mut lamp = [LampValues::zeroed(); MOST_LAMPS];
    for (values, own) in lamp.iter_mut().zip(&space.lamps) {
        *values = lamp_values(own);
    }
    WorldValues {
        view: small(view),
        sun: small(&sun.as_ref().map_or(Matrix::IDENTITY, |sun| sun.view)),
        eye: space.camera.position.map(|value| value as f32),
        grain: sun.as_ref().map_or(0.0, |sun| sun.grain as f32),
        lamps: space.lamps.len().min(MOST_LAMPS) as u32,
        environment: match space.environment {
            Environment::None => 0,
            Environment::Studio => 1,
            Environment::Soft => 2,
        },
        caster: sun.as_ref().map_or(-1, |sun| sun.lamp as i32),
        fineness: scale_of(sight.place) as f32,
        lamp,
    }
}

fn lamp_values(lamp: &Lamp) -> LampValues {
    let [x, y, z] = lamp.position.map(|value| value as f32);
    let [r, g, b, _] = lamp
        .color
        .0
        .map(|value| decoded(value) * lamp.intensity as f32);
    LampValues {
        place: [x, y, z, f32::from(u8::from(lamp.is_point))],
        color: [r, g, b, 0.0],
    }
}

fn decoded(value: f32) -> f32 {
    if value <= 0.04045 {
        value / 12.92
    } else {
        libm::powf((value + 0.055) / 1.055, 2.4)
    }
}

fn solid_values(one: &Placed) -> SolidValues {
    let part = one.part;
    SolidValues {
        place: small(&part.place),
        normals: small(&part.place.of_normals()),
        color: part.color.0,
        emissive: part.emissive.unwrap_or(Color::TRANSPARENT).0,
        metalness: part.metalness as f32,
        roughness: part.roughness as f32,
        is_unlit: u32::from(part.is_unlit),
        has_map: u32::from(part.map.is_some()),
        is_mirrored: u32::from(one.is_mirrored),
        rest: [0; 3],
    }
}
