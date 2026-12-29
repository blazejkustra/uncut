//! A hash of nodes, for the caches of whoever draws them. Numbers count by their bits.

use std::hash::{DefaultHasher, Hash};
use std::ops::Range;
use std::sync::Arc;

use crate::draw::PictureRef;
use crate::globe::{Globe, GlobeArc};
use crate::node::{
    Blend, Cap, Color, Confetti, Fill, Fit, Flex, Glow, Node, NodeContent, Outline, Particles,
    Place, Sector, Shader, Shadow, Shape, Stroke, Tilt,
};
use crate::space::{
    Camera, Environment, Form, Lamp, LetterMove, Letters3d, Material, Pose, Solid, Space,
};
use crate::text::{
    FontName, Marker, Panel, TextAlign, TextNode, TextPart, TextSpan, TextStyle, TextWidth,
};

pub(crate) trait Digest {
    fn digest(&self, hasher: &mut DefaultHasher);
}

macro_rules! digest_hashed {
    ($($type:ty),+) => {
        $(impl Digest for $type {
            fn digest(&self, hasher: &mut DefaultHasher) {
                self.hash(hasher);
            }
        })+
    };
}

/// Names every field, so that a new one doesn't compile until it is listed here.
macro_rules! digest_fields {
    ($type:ident { $($field:ident),+ $(,)? }) => {
        impl Digest for $type {
            fn digest(&self, hasher: &mut DefaultHasher) {
                let Self { $($field),+ } = self;
                $($field.digest(hasher);)+
            }
        }
    };
}

digest_hashed!(
    bool,
    u8,
    usize,
    u32,
    u64,
    str,
    String,
    Range<usize>,
    Blend,
    Cap,
    Environment,
    Fit,
    FontName,
    Place,
    TextAlign
);

impl Digest for f64 {
    fn digest(&self, hasher: &mut DefaultHasher) {
        self.to_bits().hash(hasher);
    }
}

impl Digest for f32 {
    fn digest(&self, hasher: &mut DefaultHasher) {
        self.to_bits().hash(hasher);
    }
}

impl<T: Digest + ?Sized> Digest for Arc<T> {
    fn digest(&self, hasher: &mut DefaultHasher) {
        (**self).digest(hasher);
    }
}

impl<T: Digest + ?Sized> Digest for Box<T> {
    fn digest(&self, hasher: &mut DefaultHasher) {
        (**self).digest(hasher);
    }
}

impl<T: Digest> Digest for Option<T> {
    fn digest(&self, hasher: &mut DefaultHasher) {
        self.is_some().hash(hasher);
        if let Some(value) = self {
            value.digest(hasher);
        }
    }
}

impl<T: Digest> Digest for [T] {
    fn digest(&self, hasher: &mut DefaultHasher) {
        self.len().hash(hasher);
        for value in self {
            value.digest(hasher);
        }
    }
}

impl<T: Digest> Digest for Vec<T> {
    fn digest(&self, hasher: &mut DefaultHasher) {
        self.as_slice().digest(hasher);
    }
}

impl<T: Digest, const N: usize> Digest for [T; N] {
    fn digest(&self, hasher: &mut DefaultHasher) {
        self.as_slice().digest(hasher);
    }
}

impl<A: Digest, B: Digest> Digest for (A, B) {
    fn digest(&self, hasher: &mut DefaultHasher) {
        self.0.digest(hasher);
        self.1.digest(hasher);
    }
}

impl Digest for Color {
    fn digest(&self, hasher: &mut DefaultHasher) {
        self.0.digest(hasher);
    }
}

digest_fields!(Stroke {
    width,
    fill,
    cap,
    dash
});
digest_fields!(Glow {
    blur,
    color,
    strength
});
digest_fields!(Tilt { x, y, perspective });
digest_fields!(Sector {
    inner,
    from,
    to,
    radius
});
digest_fields!(Flex {
    children,
    is_column,
    gap,
    padding,
    align,
    justify,
    wrap,
    cut,
    panel,
});
digest_fields!(Shader {
    wgsl,
    params,
    seconds
});
digest_fields!(Particles {
    points,
    size,
    colors
});
digest_fields!(Confetti {
    seconds,
    seed,
    count,
    origin,
    angle,
    spread,
    velocity,
    size,
    colors,
});
digest_fields!(Globe {
    radius,
    rotation,
    tilt,
    dots,
    dot,
    sphere,
    rim,
    arcs,
});
digest_fields!(GlobeArc {
    from,
    to,
    progress,
    color,
    width,
    height
});
digest_fields!(Camera {
    position,
    target,
    fov
});
digest_fields!(Lamp {
    position,
    is_point,
    intensity,
    color,
    casts_shadow
});
digest_fields!(Space {
    camera,
    environment,
    lamps,
    solids
});
digest_fields!(Material {
    color,
    metalness,
    roughness,
    emissive,
    is_unlit,
    map
});
digest_fields!(Pose {
    position,
    rotation,
    scale
});
digest_fields!(Solid {
    id,
    pose,
    opacity,
    material,
    form
});
digest_fields!(Letters3d {
    text,
    depth,
    bevel,
    moves
});
digest_fields!(LetterMove {
    pose,
    opacity,
    color
});
digest_fields!(Shadow { x, y, blur, color });
digest_fields!(Shape {
    outline,
    fill,
    stroke,
    trim
});
digest_fields!(TextStyle {
    fonts,
    size,
    weight,
    italic,
    line_height,
    letter_spacing,
    tabular,
    align,
    width,
    max_lines,
});
digest_fields!(TextSpan {
    range,
    color,
    weight,
    italic,
    fonts,
    scale,
    marker,
    strike,
});
digest_fields!(Marker {
    color,
    overhang,
    radius,
    reach
});
digest_fields!(Panel {
    fill,
    padding,
    radius,
    around_lines
});
digest_fields!(TextPart {
    range,
    opacity,
    scale,
    shift,
    rotate,
    color,
    is_on_pixels,
});
digest_fields!(TextNode {
    text,
    style,
    spans,
    fill,
    stroke,
    shadow,
    panel,
    parts,
});
digest_fields!(Node {
    id,
    x,
    y,
    w,
    h,
    anchor,
    scale,
    shift,
    rotate,
    skew_x,
    tilt,
    opacity,
    blur,
    backdrop_blur,
    shadow,
    glow,
    blend,
    grow,
    is_hidden,
    is_on_pixels,
    content,
});

impl Digest for TextWidth {
    fn digest(&self, hasher: &mut DefaultHasher) {
        match self {
            Self::Fixed(width) => (0_u8, *width).digest(hasher),
            Self::UpTo(width) => (1_u8, *width).digest(hasher),
            Self::Unbroken => 2_u8.digest(hasher),
        }
    }
}

impl Digest for Outline {
    fn digest(&self, hasher: &mut DefaultHasher) {
        match self {
            Self::Rect { radii } => (0_u8, *radii).digest(hasher),
            Self::Ellipse => 1_u8.digest(hasher),
            Self::Path(data) => {
                2_u8.digest(hasher);
                data.digest(hasher);
            }
            Self::Sector(sector) => {
                3_u8.digest(hasher);
                sector.digest(hasher);
            }
        }
    }
}

impl Digest for Fill {
    fn digest(&self, hasher: &mut DefaultHasher) {
        match self {
            Self::Solid(color) => (0_u8, *color).digest(hasher),
            Self::Linear { angle, stops } => {
                (1_u8, *angle).digest(hasher);
                stops.digest(hasher);
            }
            Self::Radial {
                center,
                radius,
                stops,
            } => {
                (2_u8, (*center, *radius)).digest(hasher);
                stops.digest(hasher);
            }
            Self::Conic {
                center,
                angle,
                stops,
            } => {
                (3_u8, (*center, *angle)).digest(hasher);
                stops.digest(hasher);
            }
        }
    }
}

impl Digest for PictureRef {
    fn digest(&self, hasher: &mut DefaultHasher) {
        match self {
            Self::Media { id, seconds } => {
                (0_u8, *seconds).digest(hasher);
                id.digest(hasher);
            }
            Self::File(name) => {
                1_u8.digest(hasher);
                name.digest(hasher);
            }
        }
    }
}

impl Digest for Form {
    fn digest(&self, hasher: &mut DefaultHasher) {
        match self {
            Self::Group(solids) => {
                0_u8.digest(hasher);
                solids.digest(hasher);
            }
            Self::Box { size, radius } => (1_u8, (*size, *radius)).digest(hasher),
            Self::Plane { size, radius } => (2_u8, (*size, *radius)).digest(hasher),
            Self::Sphere { radius } => (3_u8, *radius).digest(hasher),
            Self::Cylinder {
                radii,
                height,
                bevel,
            } => (4_u8, (*radii, (*height, *bevel))).digest(hasher),
            Self::Ring { radius, tube } => (5_u8, (*radius, *tube)).digest(hasher),
            Self::Letters(letters) => {
                6_u8.digest(hasher);
                letters.digest(hasher);
            }
            Self::Path {
                data,
                size,
                depth,
                bevel,
            } => {
                (7_u8, (*size, (*depth, *bevel))).digest(hasher);
                data.digest(hasher);
            }
        }
    }
}

impl Digest for NodeContent {
    fn digest(&self, hasher: &mut DefaultHasher) {
        match self {
            Self::Group {
                children,
                clip,
                mask,
            } => {
                (0_u8, *clip).digest(hasher);
                children.digest(hasher);
                mask.digest(hasher);
            }
            Self::Flex(flex) => {
                5_u8.digest(hasher);
                flex.digest(hasher);
            }
            Self::Shader(shader) => {
                6_u8.digest(hasher);
                shader.digest(hasher);
            }
            Self::Particles(particles) => {
                7_u8.digest(hasher);
                particles.digest(hasher);
            }
            Self::Confetti(confetti) => {
                8_u8.digest(hasher);
                confetti.digest(hasher);
            }
            Self::Space(space) => {
                9_u8.digest(hasher);
                space.digest(hasher);
            }
            Self::Globe(globe) => {
                10_u8.digest(hasher);
                globe.digest(hasher);
            }
            Self::Shape(shape) => {
                1_u8.digest(hasher);
                shape.digest(hasher);
            }
            Self::Text(text) => {
                2_u8.digest(hasher);
                text.digest(hasher);
            }
            Self::Image {
                picture,
                fit,
                radius,
                focus,
            } => {
                (3_u8, (*fit, (*radius, *focus))).digest(hasher);
                picture.digest(hasher);
            }
            Self::Svg { markup } => {
                4_u8.digest(hasher);
                markup.digest(hasher);
            }
        }
    }
}
