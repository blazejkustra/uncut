//! Drawings that together use every way a graphic is painted, for a warm-up.

use std::sync::Arc;

use uncut_scene::kurbo::{Affine, Rect, Vec2};
use uncut_scene::{
    Backdrop, Bitmap, Blend, Camera, Cap, Color, Command, Corner, DrawList, Environment, Fill,
    Geometry, Homography, ItemFrame, Layer, Light, Matrix, Paint, Part, PictureSource, Piece,
    Shade, SpaceDrawing, StrokeLine, Triangles,
};

const WHITE: Color = Color([1.0; 4]);
const SOFT: f64 = 2.0;
/// Leaning away at the top, as seen from 100 pixels.
const LEANING: Homography = Homography([[1.0, 0.0, 0.0], [0.0, 1.0, 0.002], [0.0, 0.0, 1.0]]);

/// Every one of them covers a square of this side.
pub(crate) fn drawings(side: f64) -> impl Iterator<Item = DrawList> {
    let area = Rect::new(0.0, 0.0, side, side);
    let frame = ItemFrame {
        size: [side; 2],
        place: Affine::IDENTITY,
    };
    [shapes(area), pictures(area), layers(area), solids(side)]
        .into_iter()
        .zip(0..)
        .map(move |(commands, digest)| DrawList {
            digest,
            pictures: Vec::new(),
            commands,
            frame,
        })
}

fn shapes(area: Rect) -> Vec<Command> {
    let gradient = Fill::Linear {
        angle: 0.0,
        stops: vec![(0.0, WHITE), (1.0, Color::TRANSPARENT)],
    };
    let line = StrokeLine {
        width: SOFT,
        cap: Cap::Round,
        dash: vec![SOFT, SOFT],
    };
    vec![
        filled(area, Fill::Solid(WHITE)),
        filled(area, gradient),
        Command::Stroke {
            geometry: round(area),
            place: Affine::IDENTITY,
            paint: paint(area, Fill::Solid(WHITE)),
            line,
        },
        Command::Soft {
            rect: area,
            radius: SOFT,
            sigma: SOFT,
            color: WHITE,
            place: Affine::IDENTITY,
        },
        Command::Clip {
            geometry: round(area),
            place: Affine::IDENTITY,
        },
        filled(area, Fill::Solid(WHITE)),
        Command::Unclip,
    ]
}

fn pictures(area: Rect) -> Vec<Command> {
    let bitmap = Bitmap {
        size: (4, 4),
        place: area,
        rgba: vec![255; 4 * 4 * 4],
    };
    let piece = |is_round| Piece {
        place: Affine::translate(area.center().to_vec2()) * Affine::scale(SOFT),
        color: WHITE,
        is_round,
    };
    vec![
        Command::Picture {
            source: PictureSource::Bitmap(Arc::new(bitmap)),
            rect: area,
            radius: SOFT,
            place: Affine::IDENTITY,
            opacity: 0.5,
        },
        Command::Pieces {
            pieces: [piece(true), piece(false)].into(),
            place: Affine::IDENTITY,
            opacity: 0.5,
        },
    ]
}

fn layers(area: Rect) -> Vec<Command> {
    let plain = || Layer::of(vec![filled(area, Fill::Solid(WHITE))]);
    let masked = Layer {
        mask: Some(vec![filled(area, Fill::Solid(WHITE))]),
        blur: SOFT,
        ..plain()
    };
    let raised = Layer {
        shadow: Some(Shade {
            shift: Vec2::new(SOFT, SOFT),
            sigma: SOFT,
            color: WHITE,
        }),
        glow: Some(Light {
            sigma: SOFT,
            color: Some(WHITE),
            strength: 0.5,
        }),
        tilt: Some(LEANING),
        backdrop: Some(Backdrop {
            sigma: SOFT,
            geometry: round(area),
            place: Affine::IDENTITY,
        }),
        ..plain()
    };
    let mixed = |blend| Layer { blend, ..plain() };
    [masked, raised, mixed(Blend::Screen), mixed(Blend::Add)]
        .map(|layer| Command::Layer(Box::new(layer)))
        .into()
}

fn solids(side: f64) -> Vec<Command> {
    let corner = |x: f32, y: f32| Corner {
        position: [x, y, 0.0],
        normal: [0.0, 0.0, 1.0],
        uv: [0.0; 2],
    };
    let mesh = Triangles {
        corners: vec![corner(-1.0, -1.0), corner(1.0, -1.0), corner(0.0, 1.0)],
        indices: vec![0, 1, 2],
        low: [-1.0, -1.0, 0.0],
        high: [1.0, 1.0, 0.0],
        ..Triangles::default()
    };
    let part = Part {
        mesh: Arc::new(mesh),
        place: Matrix::IDENTITY,
        color: WHITE,
        emissive: None,
        metalness: 0.5,
        roughness: 0.5,
        is_unlit: false,
        map: None,
    };
    let space = SpaceDrawing {
        camera: Camera::default(),
        environment: Environment::Studio,
        lamps: Vec::new(),
        parts: vec![part],
        maps: Vec::new(),
    };
    vec![Command::Space {
        space: Arc::new(space),
        size: [side; 2],
        place: Affine::IDENTITY,
        opacity: 1.0,
    }]
}

fn filled(area: Rect, fill: Fill) -> Command {
    Command::Fill {
        geometry: round(area),
        place: Affine::IDENTITY,
        paint: paint(area, fill),
    }
}

fn round(area: Rect) -> Geometry {
    Geometry::Rounded(area, [area.width() / 4.0; 4])
}

fn paint(area: Rect, fill: Fill) -> Paint {
    Paint { fill, area }
}
