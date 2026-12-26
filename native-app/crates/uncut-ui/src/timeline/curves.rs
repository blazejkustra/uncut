//! What moves over an item's own time: a property with keys, the volume or the speed.

use uncut_core::keys::{KeyProperty, value_at};
use uncut_model::{Item, KeyEase, RampEase};

use super::board::{Board, Clip, LaneKind};
use super::geometry::{CURVE_LANE, Rows, Scale};
use super::loudness::{decibels_at, decibels_of, level_of};
use super::plan::{key_value, keys_of};
use crate::number;
use crate::values::{read, value_of_key};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Curve {
    Key(KeyProperty),
    Volume,
    Speed,
}

/// One key of a curve, in the numbers the project keeps.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Knot {
    /// From the item's start.
    pub frame: f64,
    pub value: f64,
    pub ease: KeyEase,
}

const PICTURE: &[Curve] = &[
    Curve::Key(KeyProperty::X),
    Curve::Key(KeyProperty::Y),
    Curve::Key(KeyProperty::Scale),
    Curve::Key(KeyProperty::Opacity),
    Curve::Speed,
];
const TEXT: &[Curve] = &[
    Curve::Key(KeyProperty::X),
    Curve::Key(KeyProperty::Y),
    Curve::Key(KeyProperty::Opacity),
];
/// Space above and below a curve in its lane.
const EDGE: f32 = 8.0;
const KNOT_REACH: f32 = 7.0;

pub fn eases(curve: Curve) -> &'static [(KeyEase, &'static str)] {
    const PLAIN: [(KeyEase, &str); 4] = [
        (KeyEase::Linear, "Linear"),
        (KeyEase::In, "Ease in"),
        (KeyEase::Out, "Ease out"),
        (KeyEase::InOut, "Ease in-out"),
    ];
    const ALL: [(KeyEase, &str); 8] = [
        PLAIN[0],
        PLAIN[1],
        PLAIN[2],
        PLAIN[3],
        (KeyEase::SpringSnap, "Spring, snap"),
        (KeyEase::SpringSettle, "Spring, settle"),
        (KeyEase::SpringLand, "Spring, land"),
        (KeyEase::SpringBounce, "Spring, bounce"),
    ];
    match curve {
        Curve::Key(_) => &ALL,
        Curve::Speed => &PLAIN,
        Curve::Volume => &[],
    }
}

pub fn ease_name(curve: Curve, ease: KeyEase) -> &'static str {
    let wanted = match ease {
        KeyEase::Spring => KeyEase::SpringSettle,
        ease => ease,
    };
    let named = eases(curve).iter().find(|(it, _)| *it == wanted);
    named.map_or("Linear", |(_, name)| name)
}

pub fn ramp_ease(ease: KeyEase) -> RampEase {
    match ease {
        KeyEase::In => RampEase::In,
        KeyEase::Out => RampEase::Out,
        KeyEase::InOut => RampEase::InOut,
        _ => RampEase::Linear,
    }
}

fn key_ease(ease: RampEase) -> KeyEase {
    match ease {
        RampEase::Linear => KeyEase::Linear,
        RampEase::In => KeyEase::In,
        RampEase::Out => KeyEase::Out,
        RampEase::InOut => KeyEase::InOut,
    }
}

impl Curve {
    pub fn name(self) -> &'static str {
        match self {
            Self::Key(KeyProperty::X) => "X",
            Self::Key(KeyProperty::Y) => "Y",
            Self::Key(KeyProperty::Scale) => "Scale",
            Self::Key(KeyProperty::Opacity) => "Opacity",
            Self::Key(KeyProperty::MaskX) => "Crop X",
            Self::Key(KeyProperty::MaskY) => "Crop Y",
            Self::Key(KeyProperty::MaskW) => "Crop width",
            Self::Key(KeyProperty::MaskH) => "Crop height",
            Self::Volume => "Volume",
            Self::Speed => "Speed",
        }
    }

    /// What the items of a lane can always have.
    pub fn offered(kind: LaneKind) -> &'static [Self] {
        match kind {
            LaneKind::Sound => &[Self::Volume],
            LaneKind::Text => TEXT,
            LaneKind::Picture | LaneKind::Main => PICTURE,
        }
    }

    /// Those an item has keys for.
    pub fn of(item: &Item) -> Vec<Self> {
        let keyed = KeyProperty::ALL.map(Self::Key);
        let all = keyed.into_iter().chain([Self::Volume, Self::Speed]);
        all.filter(|curve| curve.knots(item).next().is_some())
            .collect()
    }

    pub fn knots(self, item: &Item) -> Box<dyn Iterator<Item = Knot> + '_> {
        match self {
            Self::Key(property) => Box::new(keys_of(item).iter().filter_map(move |key| {
                Some(Knot {
                    frame: key.frame,
                    value: key_value(key, property)?,
                    ease: key.ease.unwrap_or(KeyEase::Linear),
                })
            })),
            Self::Volume => {
                let gain = item.gain_db.unwrap_or(0.0);
                Box::new(item.gain_keys.iter().flatten().map(move |key| Knot {
                    frame: key.frame,
                    value: gain + key.db,
                    ease: KeyEase::Linear,
                }))
            }
            Self::Speed => Box::new(item.speed_keys.iter().flatten().map(|key| Knot {
                frame: key.frame,
                value: key.speed,
                ease: key_ease(key.ease.unwrap_or(RampEase::Linear)),
            })),
        }
    }

    pub fn knot_at(self, item: &Item, frame: f64) -> Option<Knot> {
        self.knots(item).find(|knot| knot.frame == frame)
    }

    /// The value at a frame of the item, keys or not.
    pub fn now(self, board: &Board, clip: &Clip, local: f64) -> f64 {
        let item = &*clip.item;
        match self {
            Self::Volume => decibels_at(item, local),
            Self::Speed => item.speed_at(local),
            Self::Key(property) => {
                let keyed = value_at(item.keys.as_deref(), property, local, board.fps);
                keyed.unwrap_or_else(|| {
                    let shown = read(board, clip, value_of_key(property), clip.start);
                    shown / self.shown_as()
                })
            }
        }
    }

    /// The interface shows shares in percent.
    fn shown_as(self) -> f64 {
        match self {
            Self::Key(KeyProperty::Scale | KeyProperty::Opacity) => 100.0,
            _ => 1.0,
        }
    }

    /// The nearest value the project may keep.
    pub fn allowed(self, value: f64) -> f64 {
        let hundredths = (value * 100.0).round() / 100.0;
        match self {
            Self::Key(KeyProperty::Scale) => hundredths.clamp(0.05, 20.0),
            Self::Key(KeyProperty::Opacity) => hundredths.clamp(0.0, 1.0),
            Self::Key(KeyProperty::MaskW | KeyProperty::MaskH) => value.round().max(1.0),
            Self::Key(_) => value.round(),
            Self::Volume => ((value * 2.0).round() / 2.0).clamp(-60.0, 12.0),
            Self::Speed => ((value * 20.0).round() / 20.0).clamp(0.1, 10.0),
        }
    }

    pub fn words(self, value: f64) -> String {
        match self {
            Self::Key(KeyProperty::Scale | KeyProperty::Opacity) => number::percent(value),
            Self::Key(_) => number::with_unit(value, 1.0, "px"),
            Self::Volume => number::decibels(value),
            Self::Speed => number::speed(value),
        }
    }
}

/// How the values of a curve lie from the bottom of its lane, 0, to the top, 1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Axis {
    Even {
        low: f64,
        high: f64,
    },
    /// Twice as fast is as far from the middle as half as fast.
    Doubling {
        low: f64,
        high: f64,
    },
    Decibels,
}

impl Axis {
    pub fn new(curve: Curve, board: &Board, clip: &Clip) -> Self {
        let values = curve.knots(&clip.item).map(|knot| knot.value);
        let mut values: Vec<f64> = values.collect();
        if values.is_empty() {
            values.push(curve.now(board, clip, 0.0));
        }
        let least = values.iter().copied().fold(f64::INFINITY, f64::min);
        let most = values.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        let around = |span: f64| {
            let missing = (span - (most - least)).max(0.0) / 2.0;
            Self::Even {
                low: least - missing,
                high: most + missing,
            }
        };
        match curve {
            Curve::Volume => Self::Decibels,
            Curve::Speed => Self::Doubling {
                low: least.min(0.5).log2(),
                high: most.max(2.0).log2(),
            },
            Curve::Key(KeyProperty::Opacity) => Self::Even {
                low: 0.0,
                high: 1.0,
            },
            Curve::Key(KeyProperty::Scale) => around(0.5),
            Curve::Key(_) => around(200.0),
        }
    }

    pub fn part(self, value: f64) -> f64 {
        match self {
            Self::Even { low, high } => (value - low) / (high - low),
            Self::Doubling { low, high } => (value.max(1e-3).log2() - low) / (high - low),
            Self::Decibels => 1.0 - level_of(value),
        }
    }

    pub fn value(self, part: f64) -> f64 {
        match self {
            Self::Even { low, high } => low + (high - low) * part,
            Self::Doubling { low, high } => (low + (high - low) * part).exp2(),
            Self::Decibels => decibels_of(1.0 - part),
        }
    }

    /// Down from the top of the lane, always inside it.
    pub fn y(self, value: f64) -> f32 {
        let part = self.part(value).clamp(0.0, 1.0) as f32;
        CURVE_LANE - EDGE - (CURVE_LANE - 2.0 * EDGE) * part
    }

    /// The value after the pointer went this far down from another one.
    pub fn moved(self, value: f64, down: f32) -> f64 {
        let part = self.part(value) - f64::from(down / (CURVE_LANE - 2.0 * EDGE));
        self.value(part)
    }
}

/// A key under the pointer.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Found {
    pub clip: usize,
    pub knot: Knot,
}

/// The key near a point of a curve's lane.
pub fn found_at(
    board: &Board,
    rows: &Rows,
    scale: &Scale,
    (lane, row): (usize, usize),
    (x, y): (f32, f32),
) -> Option<Found> {
    let curve = *rows.curves(lane).get(row)?;
    let top = rows.curve_row(lane, row).0;
    let near = board.lanes[lane].between(
        scale.frame(x - KNOT_REACH),
        scale.frame(x + KNOT_REACH) + 1.0,
    );
    let first = board.lanes[lane]
        .clips
        .iter()
        .position(|clip| near.first().is_some_and(|it| it.id() == clip.id()))?;
    let all = near.iter().enumerate().flat_map(|(at, clip)| {
        let axis = Axis::new(curve, board, clip);
        let knots = curve.knots(&clip.item).filter(|it| is_inside(clip, it));
        let placed = knots.map(move |knot| {
            let across = (scale.x(clip.start + knot.frame) - x).abs();
            let down = (top + axis.y(knot.value) - y).abs();
            let clip = first + at;
            (Found { clip, knot }, across, down)
        });
        placed.collect::<Vec<_>>()
    });
    let reached = all.filter(|(_, across, down)| *across <= KNOT_REACH && *down <= KNOT_REACH);
    let nearest = reached.min_by(|a, b| (a.1 + a.2).total_cmp(&(b.1 + b.2)));
    nearest.map(|(found, ..)| found)
}

/// A cut piece keeps keys outside its own frames.
pub fn is_inside(clip: &Clip, knot: &Knot) -> bool {
    (0.0..=clip.duration).contains(&knot.frame)
}

#[cfg(test)]
mod tests {
    use super::super::board::tests::sample;
    use super::*;

    #[test]
    fn a_value_comes_back_from_its_place() {
        let doubling = Axis::Doubling {
            low: -1.0,
            high: 2.0,
        };
        let even = Axis::Even {
            low: -100.0,
            high: 300.0,
        };
        for (axis, value) in [
            (doubling, 0.7),
            (even, 40.0),
            (Axis::Decibels, 6.0),
            (Axis::Decibels, -20.0),
        ] {
            assert!((axis.value(axis.part(value)) - value).abs() < 1e-9);
        }
    }

    #[test]
    fn up_is_more() {
        let axis = Axis::Even {
            low: 0.0,
            high: 1.0,
        };
        assert!(axis.moved(0.5, -10.0) > 0.5);
        assert!(axis.y(1.0) < axis.y(0.0));
    }

    #[test]
    fn an_axis_has_room_around_one_value() {
        let board = sample();
        let clip = &board.lanes[board.main().unwrap()].clips[0];
        let axis = Axis::new(Curve::Key(KeyProperty::X), &board, clip);
        assert_eq!(axis.part(curve_x(&board, clip)), 0.5);
    }

    fn curve_x(board: &Board, clip: &Clip) -> f64 {
        Curve::Key(KeyProperty::X).now(board, clip, 0.0)
    }
}
