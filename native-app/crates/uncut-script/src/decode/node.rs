//! One function per kind of node.

use std::sync::Arc;

use rquickjs::Value;
use uncut_scene::{
    ComponentUse, Confetti, Fill, Fit, Flex, Node, NodeContent, Outline, Particles, PictureRef,
    Place, Sector, Shader, Shape, Tilt,
};

use super::fields::{Field, Props};
use super::text::text_node;
use super::value::{
    WHITE, anchor, blend, color, dash, fill, fit, flag, glow, list, number, numbers, one_or_all,
    padding, place_across, place_along, positive, shadow, share, string, stroke, whole,
};
use super::{Decoder, Element, Found, Made};
use crate::color::parse_color;
use crate::error::{Fault, Read, fault};

const COMMON: &[Field] = &[
    Field::Id,
    Field::Name,
    Field::At,
    Field::Out,
    Field::X,
    Field::Y,
    Field::W,
    Field::H,
    Field::Anchor,
    Field::Scale,
    Field::Rotate,
    Field::RotateX,
    Field::RotateY,
    Field::Perspective,
    Field::SkewX,
    Field::Opacity,
    Field::Blend,
    Field::Blur,
    Field::BackdropBlur,
    Field::Shadow,
    Field::Glow,
];
const PERSPECTIVE: f64 = 1200.0;
const CONFETTI_COLORS: [&str; 6] = [
    "#ff5e7e", "#ffd25e", "#5ecbff", "#7cff8a", "#b77cff", "#ff9f43",
];

macro_rules! kinds {
    ($($kind:ident $name:literal [$($field:ident),*]),* $(,)?) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub(crate) enum Kind { $($kind),* }

        /// In the order of their numbers in `uncut.js`.
        const KINDS: &[Kind] = &[$(Kind::$kind),*];

        impl Kind {
            pub fn name(self) -> &'static str {
                match self { $(Self::$kind => $name),* }
            }

            pub fn own_fields(self) -> &'static [Field] {
                match self { $(Self::$kind => &[$(Field::$field),*]),* }
            }
        }
    };
}

kinds! {
    Group "group" [Clip, Mask],
    Row "row" [Gap, Padding, Align, Justify, Wrap, Fill, Stroke, Radius],
    Column "column" [Gap, Padding, Align, Justify, Wrap, Fill, Stroke, Radius],
    Rect "rect" [Fill, Stroke, Radius, Dash, Trim],
    Ellipse "ellipse" [Fill, Stroke, Dash, Trim],
    Path "path" [D, Fill, Stroke, Dash, Trim],
    Arc "arc" [R, Inner, From, To, Fill, Stroke, Radius, Dash],
    Text "text" [Text, Font, Size, Weight, Italic, Color, LineHeight, LetterSpacing, Align,
        MaxLines, Tabular, Stroke, Background, Words, Chars],
    Image "image" [Src, Fit, Radius, Focus, Tint],
    Svg "svg" [Src, Fit, Tint],
    Footage "footage" [Media, Time, Fit, Radius, Focus],
    Shader "shader" [Wgsl, Params, Time],
    Component "component" [Type, Props, Time],
    Confetti "confetti" [Time, Seed, Count, Origin, Angle, Spread, Velocity, Size, Colors],
    Particles "particles" [Points, Size, Colors],
    Scene3d "scene3d" [Camera, Environment, Lights],
    Globe "globe" [R, Rotation, Speed, Time, Tilt, Arcs, Dot, Dots, Sphere, Rim],
    Group3d "group3d" [],
    Box3d "box3d" [Size, Radius, Material],
    Plane3d "plane3d" [Size, Radius, Material],
    Sphere3d "sphere3d" [Radius, Material],
    Cylinder3d "cylinder3d" [Radius, Height, Bevel, Material],
    Ring3d "ring3d" [Radius, Tube, Material],
    Text3d "text3d" [
        Text, Size, Depth, Bevel, Font, Weight, Italic, LetterSpacing, LineHeight, Align, Tabular,
        Chars, Material
    ],
    Path3d "path3d" [D, Size, Depth, Bevel, Material],
}

impl Kind {
    pub fn numbered(number: i32) -> Option<Self> {
        KINDS.get(usize::try_from(number).ok()?).copied()
    }

    /// Only a scene3d and a group3d hold those.
    pub fn is_solid(self) -> bool {
        matches!(
            self,
            Self::Group3d
                | Self::Box3d
                | Self::Plane3d
                | Self::Sphere3d
                | Self::Cylinder3d
                | Self::Ring3d
                | Self::Text3d
                | Self::Path3d
        )
    }

    pub fn fields(self) -> [&'static [Field]; 2] {
        [self.own_fields(), COMMON]
    }
}

struct Common {
    node: Node,
    is_there: bool,
}

impl<'js> Decoder<'_, 'js> {
    pub(super) fn build(&mut self, kind: Kind, made: &Made<'js>) -> Read<Found> {
        if kind.is_solid() {
            return fault("is a solid: put it in a scene3d({ w, h, camera }, [ … ])");
        }
        let own = Props::of(&made.fields, &self.names, &kind.fields())?;
        let children = &made.children;
        if !matches!(kind, Kind::Group | Kind::Row | Kind::Column | Kind::Scene3d) {
            made.refuse_children()?;
        }
        let common = self.common(kind, &own)?;
        let size = [common.node.w, common.node.h];
        let content = match kind {
            Kind::Group => self.group(&own, children, size)?,
            Kind::Row | Kind::Column => self.flex(kind, &own, children)?,
            Kind::Rect | Kind::Ellipse | Kind::Path => self.shape(kind, &own, size)?,
            Kind::Arc => return self.arc(&own, common),
            Kind::Text => {
                let text = text_node(&own, size[0], &made.moves, &self.names)?;
                NodeContent::Text(Box::new(text))
            }
            Kind::Image => self.image(&own)?,
            Kind::Svg => return self.svg(&own, common),
            Kind::Footage => self.footage(&own)?,
            Kind::Shader => self.shader(&own)?,
            Kind::Component => return self.component(&own, common),
            Kind::Confetti => self.confetti(&own)?,
            Kind::Particles => particles(&own)?,
            Kind::Scene3d => self.space(&own, children)?,
            _ => return self.whole_globe(&own, common),
        };
        let content = match own.read(Field::Tint, |tint| fill(tint, &self.names))? {
            Some(tint) => tinted(content, tint, size)?,
            None => content,
        };
        Ok(common.with(content))
    }

    fn common(&mut self, kind: Kind, own: &Props<'js>) -> Read<Common> {
        let (id, is_there) = self.element(kind, own)?;
        let names = &self.names;
        let zero = |field| Ok::<_, Fault>(own.read(field, number)?.unwrap_or(0.0));
        let turn = [zero(Field::RotateX)?, zero(Field::RotateY)?];
        let perspective = own.read(Field::Perspective, number)?;
        let tilt = (turn != [0.0, 0.0]).then(|| Tilt {
            x: turn[0],
            y: turn[1],
            perspective: perspective.unwrap_or(PERSPECTIVE).max(1.0),
        });
        let node = Node {
            id,
            x: zero(Field::X)?,
            y: zero(Field::Y)?,
            w: own.read(Field::W, positive)?,
            h: own.read(Field::H, positive)?,
            anchor: own.read(Field::Anchor, anchor)?.unwrap_or([0.0, 0.0]),
            scale: own.read(Field::Scale, one_or_all)?.unwrap_or([1.0, 1.0]),
            rotate: zero(Field::Rotate)?,
            skew_x: zero(Field::SkewX)?,
            tilt,
            opacity: own.read(Field::Opacity, share)?.unwrap_or(1.0),
            blur: own.read(Field::Blur, positive)?.unwrap_or(0.0),
            backdrop_blur: own.read(Field::BackdropBlur, positive)?.unwrap_or(0.0),
            shadow: own.read(Field::Shadow, |own| shadow(own, names))?,
            glow: own.read(Field::Glow, |own| glow(own, names))?,
            blend: own.read(Field::Blend, blend)?.unwrap_or_default(),
            ..Node::group(Vec::new())
        };
        Ok(Common { node, is_there })
    }

    /// Its id, and whether it is on screen.
    fn element(&mut self, kind: Kind, own: &Props<'js>) -> Read<(Option<Arc<str>>, bool)> {
        let at = own.read(Field::At, number)?;
        let out = own.read(Field::Out, number)?;
        let id = own.read(Field::Id, string)?;
        let name = own.read(Field::Name, string)?;
        if let Some(id) = &id {
            self.elements.push(Element {
                id: Arc::clone(id),
                name,
                kind: kind.name(),
                at,
                out,
            });
        }
        Ok((id, self.is_there(at, out)))
    }

    pub(super) fn is_there(&self, at: Option<f64>, out: Option<f64>) -> bool {
        at.is_none_or(|at| self.seconds >= at) && out.is_none_or(|out| self.seconds < out)
    }

    fn whole_globe(&self, own: &Props<'js>, common: Common) -> Read<Found> {
        let globe = self.globe(own)?;
        let side = 2.0 * globe.radius;
        let mut found = common.with(NodeContent::Globe(Box::new(globe)));
        found.node = found.node.sized(side, side);
        if !own.has(Field::Anchor) {
            found.node.anchor = [0.5, 0.5];
        }
        Ok(found)
    }

    fn group(
        &mut self,
        own: &Props<'js>,
        children: &Value<'js>,
        size: [Option<f64>; 2],
    ) -> Read<NodeContent> {
        const CLIP: &[Field] = &[Field::Radius];
        let clip = own.read(Field::Clip, |clip| {
            if clip.is_object() {
                let own = Props::of(clip, &self.names, &[CLIP])?;
                Ok(Some(own.read(Field::Radius, positive)?.unwrap_or(0.0)))
            } else {
                Ok(flag(clip)?.then_some(0.0))
            }
        })?;
        if clip.flatten().is_some() && size.contains(&None) {
            return Err(
                Fault::new("needs w and h: the size to cut the children at").in_field("clip")
            );
        }
        let mask = own.read(Field::Mask, |mask| self.nodes(mask))?;
        Ok(NodeContent::Group {
            children: self.nodes(children)?,
            clip: clip.flatten(),
            mask: mask.map(|nodes| Box::new(Node::group(nodes))),
        })
    }

    fn flex(&mut self, kind: Kind, own: &Props<'js>, children: &Value<'js>) -> Read<NodeContent> {
        let [across, down] = own.read(Field::Padding, padding)?.unwrap_or([0.0, 0.0]);
        let panel = self.panel(own)?;
        // A child that isn't on screen keeps its place, or the others would jump when it comes.
        let children = self.found(children)?.into_iter().map(|found| Node {
            is_hidden: !found.is_there,
            ..found.node
        });
        Ok(NodeContent::Flex(Box::new(Flex {
            children: children.collect(),
            is_column: kind == Kind::Column,
            gap: own.read(Field::Gap, positive)?.unwrap_or(0.0),
            padding: [down, across, down, across],
            align: own
                .read(Field::Align, place_across)?
                .unwrap_or(Place::Start),
            justify: own
                .read(Field::Justify, place_along)?
                .unwrap_or(Place::Start),
            wrap: own.read(Field::Wrap, flag)?.unwrap_or(false),
            cut: 0.0,
            panel,
        })))
    }

    fn panel(&self, own: &Props<'js>) -> Read<Option<Shape>> {
        let shape = Shape {
            fill: own.read(Field::Fill, |own| fill(own, &self.names))?,
            stroke: own.read(Field::Stroke, |own| stroke(own, &self.names))?,
            ..Shape::new(rounded(own)?)
        };
        let is_seen = shape.fill.is_some() || shape.stroke.is_some();
        Ok(is_seen.then_some(shape))
    }

    fn shape(&self, kind: Kind, own: &Props<'js>, size: [Option<f64>; 2]) -> Read<NodeContent> {
        let outline = match kind {
            Kind::Path => Outline::Path(own.need(Field::D, "\"M0 0L100 0\"", string)?),
            Kind::Ellipse => Outline::Ellipse,
            _ => rounded(own)?,
        };
        if kind != Kind::Path && size.contains(&None) {
            return fault("needs w and h");
        }
        let trim = own.read(Field::Trim, numbers)?;
        Ok(NodeContent::Shape(Shape {
            trim: trim
                .unwrap_or([0.0, 1.0])
                .map(|end: f64| end.clamp(0.0, 1.0)),
            ..self.drawn(own, outline)?
        }))
    }

    /// White when it has neither a fill nor a stroke.
    fn drawn(&self, own: &Props<'js>, outline: Outline) -> Read<Shape> {
        let mut shape = Shape {
            fill: own.read(Field::Fill, |own| fill(own, &self.names))?,
            stroke: own.read(Field::Stroke, |own| stroke(own, &self.names))?,
            ..Shape::new(outline)
        };
        if let (Some(line), Some(dash)) = (&mut shape.stroke, own.read(Field::Dash, dash)?) {
            line.dash = dash;
        }
        if shape.fill.is_none() && shape.stroke.is_none() {
            shape.fill = Some(Fill::Solid(WHITE));
        }
        Ok(shape)
    }

    fn arc(&self, own: &Props<'js>, common: Common) -> Read<Found> {
        let radius = own.need(Field::R, "120", positive)?;
        let inner = own.read(Field::Inner, positive)?;
        let sector = Sector {
            inner: inner.filter(|inner| *inner > 0.0),
            from: own.read(Field::From, number)?.unwrap_or(0.0),
            to: own.read(Field::To, number)?.unwrap_or(360.0),
            radius: own.read(Field::Radius, positive)?.unwrap_or(0.0),
        };
        let shape = self.drawn(own, Outline::Sector(sector))?;
        let mut found = common.with(NodeContent::Shape(shape));
        found.node = found.node.sized(2.0 * radius, 2.0 * radius);
        if !own.has(Field::Anchor) {
            found.node.anchor = [0.5, 0.5];
        }
        Ok(found)
    }

    fn image(&self, own: &Props<'js>) -> Read<NodeContent> {
        let source = own.need(Field::Src, "\"photo.png\"", |source| {
            self.picture(&string(source)?)
        })?;
        picture(source, own)
    }

    fn footage(&self, own: &Props<'js>) -> Read<NodeContent> {
        let id = own.need(Field::Media, "\"m-1\"", string)?;
        if !self.around.media.contains(&*id) {
            let known: Vec<&str> = self.around.media.iter().map(String::as_str).collect();
            let message = match known[..] {
                [] => format!("{id:?} isn't in the project, which has no media yet"),
                _ => format!("{id:?} isn't in the project. It has {}", known.join(", ")),
            };
            return Err(Fault::new(message).in_field("media"));
        }
        let seconds = own.read(Field::Time, positive)?.unwrap_or(self.seconds);
        let source = PictureRef::Media {
            id: id.to_string(),
            seconds,
        };
        picture(source, own)
    }

    fn svg(&mut self, own: &Props<'js>, common: Common) -> Read<Found> {
        let source = own.need(Field::Src, "\"logo.svg\" or \"<svg …>\"", string)?;
        let in_source = |message: String| Fault::new(message).in_field("src");
        let markup = if source.trim_start().starts_with('<') {
            source
        } else {
            let folder = &self.around.folder;
            folder.drawing(&source).map_err(in_source)?
        };
        let natural = self.resolver.drawing_size(&markup).map_err(in_source)?;
        let fit = own.read(Field::Fit, fit)?.unwrap_or(Fit::Contain);
        let tint = own.read(Field::Tint, |tint| fill(tint, &self.names))?;
        let drawing = Node::new(NodeContent::Svg { markup });
        let size = sized_as([common.node.w, common.node.h], natural);
        let inner = placed(drawing, natural, size, fit);
        let content = NodeContent::Group {
            children: vec![inner],
            clip: (fit == Fit::Cover).then_some(0.0),
            mask: None,
        };
        let content = match tint {
            Some(tint) => tinted(content, tint, size.map(Some))?,
            None => content,
        };
        let mut found = common.with(content);
        found.node = found.node.sized(size[0], size[1]);
        Ok(found)
    }

    fn shader(&self, own: &Props<'js>) -> Read<NodeContent> {
        let params = own.read(Field::Params, |params| list(params, number))?;
        let example = "\"fn effect(uv: vec2f, t: f32, size: vec2f) -> vec4f { … }\"";
        Ok(NodeContent::Shader(Box::new(Shader {
            wgsl: own.need(Field::Wgsl, example, string)?,
            params: params
                .unwrap_or_default()
                .into_iter()
                .map(|value| value as f32)
                .collect(),
            seconds: own.read(Field::Time, number)?.unwrap_or(self.seconds),
        })))
    }

    fn component(&self, own: &Props<'js>, common: Common) -> Read<Found> {
        let kind = own.need(Field::Type, "\"lower-third\"", string)?;
        let props = own.read(Field::Props, |props| {
            let json = self.ctx.json_stringify(props.clone())?;
            json.map_or_else(|| Ok(String::new()), |json| Ok(json.to_string()?))
        })?;
        let wanted = ComponentUse {
            kind: &kind,
            props: props.as_deref().unwrap_or("{}"),
            seconds: own.read(Field::Time, number)?.unwrap_or(self.seconds),
            duration: self.duration,
            size: [common.node.w, common.node.h],
        };
        let Some(source) = &self.around.components else {
            return fault("components can't be drawn here");
        };
        let made = source.component(&wanted).map_err(Fault::new)?;
        let mut found = common.with(NodeContent::Group {
            children: vec![made.node],
            clip: None,
            mask: None,
        });
        found.node = found.node.sized(made.size[0], made.size[1]);
        Ok(found)
    }

    fn confetti(&self, own: &Props<'js>) -> Read<NodeContent> {
        let or = |field, otherwise| Ok::<_, Fault>(own.read(field, number)?.unwrap_or(otherwise));
        let colors = own.read(Field::Colors, |colors| list(colors, color))?;
        let festive = || {
            CONFETTI_COLORS
                .iter()
                .filter_map(|text| parse_color(text).ok())
        };
        Ok(NodeContent::Confetti(Box::new(Confetti {
            seconds: or(Field::Time, self.seconds)?,
            seed: or(Field::Seed, 1.0)?.abs() as u32,
            count: own.read(Field::Count, whole)?.unwrap_or(160),
            origin: own.read(Field::Origin, numbers)?.unwrap_or([0.5, 0.7]),
            angle: or(Field::Angle, 90.0)?,
            spread: or(Field::Spread, 70.0)?,
            velocity: or(Field::Velocity, 1.8)?,
            size: or(Field::Size, 1.0)?.max(0.0),
            colors: colors
                .filter(|colors| !colors.is_empty())
                .unwrap_or_else(|| festive().collect()),
        })))
    }
}

impl Common {
    fn with(self, content: NodeContent) -> Found {
        Found {
            node: Node {
                content,
                ..self.node
            },
            is_there: self.is_there,
        }
    }
}

fn rounded(own: &Props) -> Read<Outline> {
    let radii = own.read(Field::Radius, one_or_all)?.unwrap_or([0.0; 4]);
    Ok(Outline::Rect {
        radii: radii.map(|radius: f64| radius.max(0.0)),
    })
}

fn picture(picture: PictureRef, own: &Props) -> Read<NodeContent> {
    Ok(NodeContent::Image {
        picture,
        fit: own.read(Field::Fit, fit)?.unwrap_or_default(),
        radius: own.read(Field::Radius, positive)?.unwrap_or(0.0),
        focus: own.read(Field::Focus, numbers)?.unwrap_or([0.5, 0.5]),
    })
}

fn particles(own: &Props) -> Read<NodeContent> {
    let points = own.need(Field::Points, "textPoints(\"Hello\")", |points| {
        list(points, numbers::<2>)
    })?;
    let colors = own.read(Field::Colors, |colors| list(colors, color))?;
    Ok(NodeContent::Particles(Particles {
        points: points.into(),
        size: own.read(Field::Size, positive)?.unwrap_or(4.0),
        colors: colors
            .filter(|colors| !colors.is_empty())
            .unwrap_or_else(|| vec![WHITE]),
    }))
}

/// The fill in the shape of what the content shows.
fn tinted(content: NodeContent, tint: Fill, size: [Option<f64>; 2]) -> Read<NodeContent> {
    let [Some(width), Some(height)] = size else {
        return Err(Fault::new("needs w and h").in_field("tint"));
    };
    let whole = |node: Node| node.at(0.0, 0.0, width, height);
    Ok(NodeContent::Group {
        children: vec![whole(Node::rect(tint))],
        clip: None,
        mask: Some(Box::new(whole(Node::new(content)))),
    })
}

/// Sides that are missing follow from the other one.
fn sized_as(wanted: [Option<f64>; 2], [width, height]: [f64; 2]) -> [f64; 2] {
    match wanted {
        [Some(w), Some(h)] => [w, h],
        [Some(w), None] => [w, w * height / width],
        [None, Some(h)] => [h * width / height, h],
        [None, None] => [width, height],
    }
}

fn placed(node: Node, natural: [f64; 2], size: [f64; 2], fit: Fit) -> Node {
    let scales = [size[0] / natural[0], size[1] / natural[1]];
    let scale = match fit {
        Fit::Contain => scales[0].min(scales[1]),
        Fit::Cover => scales[0].max(scales[1]),
        Fit::Fill => return node.at(0.0, 0.0, size[0], size[1]),
    };
    let own = natural.map(|side| side * scale);
    let [x, y] = [0, 1].map(|axis| (size[axis] - own[axis]) / 2.0);
    node.at(x, y, own[0], own[1])
}
