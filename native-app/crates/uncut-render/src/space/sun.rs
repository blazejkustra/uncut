//! What the lamp sees that casts the shadow.

use uncut_scene::{Matrix, SpaceDrawing, Vector};

use super::pipelines::SHADOW_SIDE;

/// Where the lamp stands, however far away its light comes from.
const AWAY: f64 = 10.0;
/// A flat ground this many times as large as all that stands on it only receives the shadow.
const GROUND: f64 = 1.5;

pub(super) struct Sun {
    /// The entry of `SpaceDrawing::lamps`.
    pub lamp: usize,
    /// From the world to the shadow map.
    pub view: Matrix,
    /// A pixel of the map, in the world.
    pub grain: f64,
}

impl Sun {
    /// None when no lamp casts a shadow.
    pub fn of(space: &SpaceDrawing) -> Option<Self> {
        let casts = |lamp: &uncut_scene::Lamp| lamp.casts_shadow && !lamp.is_point;
        let lamp = space.lamps.iter().position(casts)?;
        let from = space.lamps[lamp].position;
        let long = from.iter().map(|part| part * part).sum::<f64>().sqrt();
        if long < 1e-9 {
            return None;
        }
        let from = from.map(|part| part / long * AWAY);
        let looking = Matrix::looking(from, [0.0; 3]);
        let (low, high) = around_casters(space, &looking)?;
        let sides = [0, 1, 2].map(|axis| (high[axis] - low[axis]).max(1e-3));
        let span = sides[0].max(sides[1]);
        let middle = [0, 1].map(|axis| (low[axis] + high[axis]) / 2.0);
        let fitted = Matrix([
            [2.0 / span, 0.0, 0.0, 0.0],
            [0.0, 2.0 / span, 0.0, 0.0],
            [0.0, 0.0, -1.0 / sides[2], 0.0],
            [
                -2.0 * middle[0] / span,
                -2.0 * middle[1] / span,
                high[2] / sides[2],
                1.0,
            ],
        ]);
        Some(Self {
            lamp,
            view: fitted.then_inner(&looking),
            grain: span / f64::from(SHADOW_SIDE),
        })
    }
}

/// The box around the solids as the lamp sees them.
fn around_casters(space: &SpaceDrawing, looking: &Matrix) -> Option<(Vector, Vector)> {
    let reach = |part: &uncut_scene::Part| part.mesh.reach() * part.place.growth();
    let bodies = space.parts.iter().filter(|part| part.mesh.is_closed);
    let largest = bodies.map(reach).fold(0.0, f64::max);
    let is_ground = |part: &uncut_scene::Part| {
        !part.mesh.is_closed && largest > 0.0 && reach(part) > GROUND * largest
    };
    let mut around: Option<(Vector, Vector)> = None;
    for part in space.parts.iter().filter(|part| !is_ground(part)) {
        let place = looking.then_inner(&part.place);
        for corner in part.mesh.box_corners() {
            let at = place.point(corner);
            around = Some(around.map_or((at, at), |(low, high)| {
                (
                    [0, 1, 2].map(|axis| low[axis].min(at[axis])),
                    [0, 1, 2].map(|axis| high[axis].max(at[axis])),
                )
            }));
        }
    }
    let margin = |side: f64| side * 0.01 + 1e-3;
    around.map(|(low, high)| {
        let room = [0, 1, 2].map(|axis| margin(high[axis] - low[axis]));
        (
            [0, 1, 2].map(|axis| low[axis] - room[axis]),
            [0, 1, 2].map(|axis| high[axis] + room[axis]),
        )
    })
}
