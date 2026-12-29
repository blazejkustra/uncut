//! Lines of a text that a move makes larger or smaller, set on whole pixels the way browsers do.

use uncut_scene::kurbo::Affine;
use uncut_scene::{Command, Layer, Letters};

use crate::ground::round;

/// Browsers draw larger letters as shapes, which lie anywhere.
const LARGEST: f64 = 256.0;

/// The commands of a text for this base, each line of letters up or down by less than a pixel.
pub(crate) fn on_whole_pixels(commands: &[Command], base: Affine) -> Vec<Command> {
    commands
        .iter()
        .map(|command| match command {
            Command::Letters {
                letters,
                place,
                paint,
                stroke,
            } => {
                let up = lift_of(letters, base * *place);
                Command::Letters {
                    letters: Letters {
                        is_on_quarters: up.is_some(),
                        ..letters.clone()
                    },
                    place: base.inverse()
                        * Affine::translate((0.0, up.unwrap_or(0.0)))
                        * base
                        * *place,
                    paint: paint.clone(),
                    stroke: *stroke,
                }
            }
            Command::Layer(layer) => Command::Layer(Box::new(Layer {
                commands: on_whole_pixels(&layer.commands, base),
                ..Layer::clone(layer)
            })),
            other => other.clone(),
        })
        .collect()
}

/// How far the letters move, `None` when they are turned or drawn as shapes.
fn lift_of(letters: &Letters, place: Affine) -> Option<f64> {
    let run = &letters.laid.runs[letters.run];
    let baseline = f64::from(run.glyphs[letters.glyphs.clone()].first()?.y);
    let [across, down_across, across_down, down, _, top] = place.as_coeffs();
    let is_level = down_across == 0.0 && across_down == 0.0 && across > 0.0 && down > 0.0;
    if !is_level || f64::from(run.size) * down > LARGEST {
        return None;
    }
    let stands_at = down * baseline + top;
    Some(round(stands_at) - stands_at)
}
