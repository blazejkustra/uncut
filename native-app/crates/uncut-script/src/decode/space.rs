//! Solids and what lights and sees them.

use rquickjs::Value;
use uncut_scene::{
    Camera, Color, Environment, Form, Globe, GlobeArc, Lamp, LetterMove, Letters3d, Material,
    NodeContent, Pose, Solid, Space,
};

use super::fields::{Field, Names, Props};
use super::node::Kind;
use super::text::{Moves, letter_moves, text_node};
use super::value::{
    color, flag, list, number, numbers, one_of, one_or_all, positive, share, string, whole,
};
use super::{Decoder, Made};
use crate::color::parse_color;
use crate::error::{Fault, Read, fault};

/// What every solid takes, beside `material`.
pub(super) const POSED: &[Field] = &[
    Field::Id,
    Field::Name,
    Field::At,
    Field::Out,
    Field::Position,
    Field::Rotation,
    Field::Scale,
    Field::Opacity,
];
const LETTER_SIZE: f64 = 0.5;
const LETTER_DEPTH: f64 = 0.2;
const PATH_DEPTH: f64 = 0.2;
const MOST_DOTS: usize = 40_000;

impl<'js> Decoder<'_, 'js> {
    pub(super) fn space(&mut self, own: &Props<'js>, children: &Value<'js>) -> Read<NodeContent> {
        let lamps = own.read(Field::Lights, |lights| {
            list(lights, |light| self.lamp(light))
        })?;
        Ok(NodeContent::Space(Box::new(Space {
            camera: own
                .read(Field::Camera, |value| self.camera(value))?
                .unwrap_or_default(),
            environment: own
                .read(Field::Environment, environment)?
                .unwrap_or_default(),
            lamps: lamps.unwrap_or_default(),
            solids: self.solids(children)?,
        })))
    }

    fn camera(&self, value: &Value<'js>) -> Read<Camera> {
        const FIELDS: &[Field] = &[Field::Position, Field::Target, Field::Fov];
        let own = Props::of(value, &self.names, &[FIELDS])?;
        let usual = Camera::default();
        Ok(Camera {
            position: own
                .read(Field::Position, numbers)?
                .unwrap_or(usual.position),
            target: own.read(Field::Target, numbers)?.unwrap_or(usual.target),
            fov: own.read(Field::Fov, number)?.unwrap_or(usual.fov),
        })
    }

    fn lamp(&self, value: &Value<'js>) -> Read<Lamp> {
        const FIELDS: &[Field] = &[
            Field::Type,
            Field::Position,
            Field::Intensity,
            Field::Color,
            Field::Shadow,
        ];
        const TYPES: &[(&str, bool)] = &[("directional", false), ("point", true)];
        let own = Props::of(value, &self.names, &[FIELDS])?;
        let is_point = own.read(Field::Type, |value| one_of(value, TYPES))?;
        Ok(Lamp {
            position: own.need(Field::Position, "[4, 6, 5]", numbers)?,
            is_point: is_point.unwrap_or(false),
            intensity: own.read(Field::Intensity, positive)?.unwrap_or(1.0),
            color: own.read(Field::Color, color)?.unwrap_or(Color([1.0; 4])),
            casts_shadow: own.read(Field::Shadow, flag)?.unwrap_or(false),
        })
    }

    fn solids(&mut self, value: &Value<'js>) -> Read<Vec<Solid>> {
        let mut solids = Vec::new();
        self.each_made(value, &mut |decoder, kind, value| {
            solids.extend(decoder.named(kind, value, Self::solid)?);
            Ok(())
        })?;
        Ok(solids)
    }

    fn solid(&mut self, kind: Kind, made: &Made<'js>) -> Read<Option<Solid>> {
        if !kind.is_solid() {
            return fault(
                "is flat, and a scene3d holds solids. Draw it on one: \
                 plane3d({ size: [2, 1], material: { map: group({ w: 800, h: 400 }, [ … ]) } })",
            );
        }
        let own = &Props::of(&made.fields, &self.names, &[kind.own_fields(), POSED])?;
        if kind != Kind::Group3d {
            made.refuse_children()?;
        }
        let at = own.read(Field::At, number)?;
        let out = own.read(Field::Out, number)?;
        let form = self.form(kind, own, made)?;
        let material = own.read(Field::Material, |value| self.material(value))?;
        Ok(self.is_there(at, out).then_some(Solid {
            id: own.read(Field::Id, string)?,
            pose: pose(own)?,
            opacity: own.read(Field::Opacity, share)?.unwrap_or(1.0),
            material: material.unwrap_or_default(),
            form,
        }))
    }

    fn form(&mut self, kind: Kind, own: &Props<'js>, made: &Made<'js>) -> Read<Form> {
        let or = |field, otherwise| Ok::<_, Fault>(own.read(field, positive)?.unwrap_or(otherwise));
        Ok(match kind {
            Kind::Group3d => Form::Group(self.solids(&made.children)?),
            Kind::Box3d => Form::Box {
                size: own.need(Field::Size, "[1, 1, 1]", lengths)?,
                radius: or(Field::Radius, 0.0)?,
            },
            Kind::Plane3d => Form::Plane {
                size: own.need(Field::Size, "[2, 1]", lengths)?,
                radius: or(Field::Radius, 0.0)?,
            },
            Kind::Sphere3d => Form::Sphere {
                radius: or(Field::Radius, 0.5)?,
            },
            Kind::Cylinder3d => Form::Cylinder {
                radii: own.read(Field::Radius, radii)?.unwrap_or([0.5; 2]),
                height: or(Field::Height, 1.0)?,
                bevel: or(Field::Bevel, 0.0)?,
            },
            Kind::Ring3d => Form::Ring {
                radius: or(Field::Radius, 0.5)?,
                tube: or(Field::Tube, 0.1)?,
            },
            Kind::Path3d => Form::Path {
                data: own.need(Field::D, "\"M0 0L100 0L50 80Z\"", string)?,
                size: own.need(Field::Size, "[1, 1]", lengths)?,
                depth: or(Field::Depth, PATH_DEPTH)?,
                bevel: or(Field::Bevel, 0.0)?,
            },
            _ => self.letters(own, &made.moves)?,
        })
    }

    fn letters(&self, own: &Props<'js>, moves: &Moves<'js>) -> Read<Form> {
        let mut text = text_node(own, None, &Moves::STILL, &self.names)?;
        if !own.has(Field::Size) {
            text.style.size = LETTER_SIZE;
        }
        let names = &self.names;
        let read = |value: &Value<'js>| letter_move(value, names);
        let made = moves.chars.as_ref();
        let made = made.map(|made| letter_moves(&text.text, made, read));
        let (parts, moves) = made.transpose()?.unwrap_or_default().into_iter().unzip();
        text.parts = parts;
        Ok(Form::Letters(Box::new(Letters3d {
            text,
            depth: own.read(Field::Depth, positive)?.unwrap_or(LETTER_DEPTH),
            bevel: own.read(Field::Bevel, positive)?.unwrap_or(0.0),
            moves,
        })))
    }

    fn material(&mut self, value: &Value<'js>) -> Read<Material> {
        const FIELDS: &[Field] = &[
            Field::Color,
            Field::Metalness,
            Field::Roughness,
            Field::Emissive,
            Field::Opacity,
            Field::Unlit,
            Field::Map,
        ];
        let own = Props::of(value, &self.names, &[FIELDS])?;
        let usual = Material::default();
        let opacity = own.read(Field::Opacity, share)?.unwrap_or(1.0);
        let color = own.read(Field::Color, color)?.unwrap_or(usual.color);
        Ok(Material {
            color: color.with_opacity(opacity),
            metalness: own.read(Field::Metalness, share)?.unwrap_or(0.0),
            roughness: own
                .read(Field::Roughness, share)?
                .unwrap_or(usual.roughness),
            emissive: own.read(Field::Emissive, super::value::color)?,
            is_unlit: own.read(Field::Unlit, flag)?.unwrap_or(false),
            map: own.read(Field::Map, |map| self.map(map))?,
        })
    }

    fn map(&mut self, value: &Value<'js>) -> Read<Box<uncut_scene::Node>> {
        let mut nodes = self.nodes(value)?;
        match nodes.len() {
            1 => Ok(Box::new(nodes.remove(0))),
            _ => fault("takes one node with w and h, such as group({ w: 540, h: 1170 }, [ … ])"),
        }
    }

    pub(super) fn globe(&self, own: &Props<'js>) -> Read<Globe> {
        let or = |field, otherwise| Ok::<_, Fault>(own.read(field, number)?.unwrap_or(otherwise));
        let shade = |field, otherwise: &str| {
            let given = own.read(field, color)?;
            given.map_or_else(|| parse_color(otherwise).map_err(Fault::new), Ok)
        };
        let seconds = or(Field::Time, self.seconds)?;
        let arcs = own.read(Field::Arcs, |arcs| list(arcs, |arc| self.arc_between(arc)))?;
        Ok(Globe {
            radius: own.read(Field::R, positive)?.unwrap_or(300.0),
            rotation: or(Field::Rotation, 0.0)? + or(Field::Speed, 0.0)? * seconds,
            tilt: or(Field::Tilt, 18.0)?,
            dots: own.read(Field::Dots, whole)?.unwrap_or(6000).min(MOST_DOTS),
            dot: shade(Field::Dot, "#ffffff")?,
            sphere: shade(Field::Sphere, "#ffffff0f")?,
            rim: shade(Field::Rim, "#ffffff59")?,
            arcs: arcs.unwrap_or_default(),
        })
    }

    fn arc_between(&self, value: &Value<'js>) -> Read<GlobeArc> {
        const FIELDS: &[Field] = &[
            Field::From,
            Field::To,
            Field::Progress,
            Field::Color,
            Field::Width,
            Field::Height,
        ];
        let own = Props::of(value, &self.names, &[FIELDS])?;
        Ok(GlobeArc {
            from: own.need(Field::From, "[52.23, 21.01]", numbers)?,
            to: own.need(Field::To, "[37.77, -122.42]", numbers)?,
            progress: own.read(Field::Progress, share)?.unwrap_or(1.0),
            color: own.read(Field::Color, color)?.unwrap_or(Color([1.0; 4])),
            width: own.read(Field::Width, positive)?.unwrap_or(3.0),
            height: own.read(Field::Height, positive)?.unwrap_or(0.25),
        })
    }
}

fn environment(value: &Value) -> Read<Environment> {
    const KNOWN: &[(&str, Environment)] = &[
        ("studio", Environment::Studio),
        ("soft", Environment::Soft),
        ("none", Environment::None),
    ];
    one_of(value, KNOWN)
}

fn pose(own: &Props) -> Read<Pose> {
    Ok(Pose {
        position: own.read(Field::Position, numbers)?.unwrap_or([0.0; 3]),
        rotation: own.read(Field::Rotation, numbers)?.unwrap_or([0.0; 3]),
        scale: own.read(Field::Scale, one_or_all)?.unwrap_or([1.0; 3]),
    })
}

fn letter_move<'js>(value: &Value<'js>, names: &Names<'js>) -> Read<LetterMove> {
    const FIELDS: &[Field] = &[
        Field::Position,
        Field::Rotation,
        Field::Scale,
        Field::Opacity,
        Field::Color,
    ];
    let own = Props::of(value, names, &[FIELDS])?;
    Ok(LetterMove {
        pose: pose(&own)?,
        opacity: own.read(Field::Opacity, share)?.unwrap_or(1.0),
        color: own.read(Field::Color, color)?,
    })
}

/// Sides of something that has a size.
fn lengths<const N: usize>(value: &Value) -> Read<[f64; N]> {
    let sides: [f64; N] = numbers(value)?;
    if sides.iter().all(|side| *side > 0.0) {
        Ok(sides)
    } else {
        fault("every side has to be above 0")
    }
}

fn radii(value: &Value) -> Read<[f64; 2]> {
    let radii: [f64; 2] = one_or_all(value)?;
    if radii.iter().all(|radius| *radius >= 0.0) && radii != [0.0; 2] {
        Ok(radii)
    } else {
        fault("must be a number above 0, or [top, bottom], one of which may be 0")
    }
}
