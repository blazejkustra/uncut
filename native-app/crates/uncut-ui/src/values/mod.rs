//! The numbers of an item: what they are called, how they are written, what they are now and what
//! an edit of one does. The edit bar and the Inspector show the same ones.

mod colours;
pub mod effects;
mod fields;
mod read;
pub mod shaders;

use uncut_core::keys::KeyProperty;
use uncut_model::{ItemType, TrackKind};

use self::effects::Param;
use crate::number;
use crate::timeline::board::{Board, Clip, LaneKind};

pub use colours::{named, offered};
pub use fields::{
    Keep, apply, apply_typed, apply_while_cropping, change, value_field, value_slider,
};
pub use read::{
    Shared, TextNow, animation, local_frame, mask_property, picture_box, read, resting_box, shared,
    text_look, transition_cut, value_of_key,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Slot {
    In,
    Out,
    Loop,
}

impl Slot {
    pub fn key(self) -> &'static str {
        match self {
            Self::In => "in",
            Self::Out => "out",
            Self::Loop => "loop",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Value {
    Length,
    Speed,
    Volume,
    FadeIn,
    FadeOut,
    X,
    Y,
    Width,
    Height,
    Scale,
    Rotation,
    Opacity,
    Radius,
    TextSize,
    LetterSpacing,
    LineHeight,
    StrokeWidth,
    ShadowX,
    ShadowY,
    ShadowBlur,
    ShadowOpacity,
    BoxPadding,
    BoxRadius,
    BoxOpacity,
    TransitionLength,
    AnimationLength(Slot),
    /// The size a zoom starts from, or ends at.
    ZoomSize(Slot),
    /// How much a pulse grows.
    Pulse,
    /// How far a wiggle tilts.
    Wiggle,
    /// A number of an effect on the item.
    Effect(&'static Param),
    /// A number of an effect on the item's track.
    TrackEffect(&'static Param),
}

/// How a value is written and how far it goes, in the numbers the interface shows.
#[derive(Clone, Copy, Debug)]
pub struct Shape {
    pub range: (f64, f64),
    /// The ends of its slider, for values with two ends worth seeing.
    pub slider: Option<(f64, f64)>,
    pub step: f64,
    pub default: Option<f64>,
    pub unit: Unit,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Unit {
    /// Kept in frames, written in seconds.
    Time,
    Speed,
    Decibels,
    Named(&'static str),
}

const FAR: f64 = 100_000.0;

impl Shape {
    fn plain(range: (f64, f64), step: f64, default: f64, unit: &'static str) -> Self {
        Self {
            range,
            slider: None,
            step,
            default: Some(default),
            unit: Unit::Named(unit),
        }
    }

    fn slid(range: (f64, f64), step: f64, default: f64, unit: &'static str) -> Self {
        Self {
            slider: Some(range),
            ..Self::plain(range, step, default, unit)
        }
    }

    fn time(least: f64) -> Self {
        Self {
            range: (least, f64::MAX),
            slider: None,
            step: 1.0,
            default: None,
            unit: Unit::Time,
        }
    }
}

impl Value {
    pub fn name(self) -> &'static str {
        match self {
            Self::Length => "Length",
            Self::Speed => "Speed",
            Self::Volume => "Volume",
            Self::FadeIn => "Fade in",
            Self::FadeOut => "Fade out",
            Self::X => "X",
            Self::Y => "Y",
            Self::Width => "W",
            Self::Height => "H",
            Self::Scale => "Scale",
            Self::Rotation => "Rotation",
            Self::Opacity => "Opacity",
            Self::Radius => "Corner radius",
            Self::TextSize => "Size",
            Self::LetterSpacing => "Letter spacing",
            Self::LineHeight => "Line height",
            Self::StrokeWidth => "Outline width",
            Self::ShadowX => "Shadow X",
            Self::ShadowY => "Shadow Y",
            Self::ShadowBlur => "Shadow blur",
            Self::ShadowOpacity => "Shadow opacity",
            Self::BoxPadding => "Padding",
            Self::BoxRadius => "Box radius",
            Self::BoxOpacity => "Box opacity",
            Self::TransitionLength => "Length",
            Self::AnimationLength(Slot::In) => "In length",
            Self::AnimationLength(Slot::Out) => "Out length",
            Self::AnimationLength(Slot::Loop) => "Loop length",
            Self::ZoomSize(Slot::Out) => "To size",
            Self::ZoomSize(_) => "From size",
            Self::Pulse => "Grow by",
            Self::Wiggle => "Tilt by",
            Self::Effect(param) | Self::TrackEffect(param) => param.name,
        }
    }

    pub fn shape(self) -> Shape {
        match self {
            Self::Length | Self::TransitionLength | Self::AnimationLength(_) => Shape::time(1.0),
            Self::FadeIn | Self::FadeOut => Shape {
                default: Some(0.0),
                ..Shape::time(0.0)
            },
            Self::Speed => Shape {
                unit: Unit::Speed,
                ..Shape::plain((0.1, 10.0), 0.05, 1.0, "×")
            },
            Self::Volume => Shape {
                unit: Unit::Decibels,
                ..Shape::slid((-60.0, 12.0), 0.5, 0.0, "dB")
            },
            Self::X | Self::Y => Shape {
                default: None,
                ..Shape::plain((-FAR, FAR), 1.0, 0.0, "px")
            },
            Self::Width | Self::Height => Shape {
                default: None,
                ..Shape::plain((1.0, FAR), 1.0, 1.0, "px")
            },
            Self::Scale => Shape {
                slider: Some((5.0, 400.0)),
                ..Shape::plain((5.0, 2000.0), 1.0, 100.0, "%")
            },
            Self::Rotation => Shape::slid((-180.0, 180.0), 1.0, 0.0, "°"),
            Self::Opacity | Self::ShadowOpacity | Self::BoxOpacity => {
                Shape::slid((0.0, 100.0), 1.0, 100.0, "%")
            }
            Self::Radius => Shape::plain((0.0, 5000.0), 1.0, 0.0, "px"),
            Self::TextSize => Shape {
                default: None,
                slider: Some((8.0, 400.0)),
                ..Shape::plain((1.0, 2000.0), 1.0, 1.0, "px")
            },
            Self::LetterSpacing => Shape::plain((-0.5, 2.0), 0.01, 0.0, "em"),
            Self::LineHeight => Shape::plain((0.5, 4.0), 0.05, 1.1, ""),
            Self::StrokeWidth => Shape::plain((0.0, 200.0), 1.0, 0.0, "px"),
            Self::ShadowX | Self::ShadowY => Shape::plain((-500.0, 500.0), 1.0, 0.0, "px"),
            Self::ShadowBlur => Shape::plain((0.0, 500.0), 1.0, 0.0, "px"),
            Self::BoxPadding | Self::BoxRadius => Shape::plain((0.0, 1000.0), 1.0, 0.0, "px"),
            Self::ZoomSize(_) => Shape::slid((5.0, 400.0), 5.0, 70.0, "%"),
            Self::Pulse => Shape::slid((1.0, 50.0), 1.0, 8.0, "%"),
            Self::Wiggle => Shape::slid((0.5, 30.0), 0.5, 4.0, "°"),
            Self::Effect(param) | Self::TrackEffect(param) => Shape {
                slider: (param.range.1 - param.range.0 <= FAR / 5.0 && param.range.0 > -1000.0)
                    .then_some(param.range),
                ..Shape::plain(param.range, param.step, param.default, param.unit)
            },
        }
    }

    /// As it is written beside its name.
    pub fn write(self, now: f64, fps: f64) -> String {
        if let Self::Effect(param) | Self::TrackEffect(param) = self
            && param.off == Some(now)
        {
            return "Off".to_string();
        }
        let shape = self.shape();
        match shape.unit {
            Unit::Time => number::seconds(now / fps),
            Unit::Speed => number::speed(now),
            Unit::Decibels => number::decibels(now),
            Unit::Named(unit) => number::with_unit(now, shape.step, unit),
        }
    }

    /// The option of a move that it is, how the move calls it and how many of its units one is.
    pub fn move_option(self) -> Option<(Slot, &'static str, f64)> {
        match self {
            Self::ZoomSize(slot) => Some((slot, "scale", 0.01)),
            Self::Pulse => Some((Slot::Loop, "amount", 0.01)),
            Self::Wiggle => Some((Slot::Loop, "amount", 1.0)),
            _ => None,
        }
    }

    /// What its diamond keys.
    pub fn key_property(self) -> Option<KeyProperty> {
        match self {
            Self::X => Some(KeyProperty::X),
            Self::Y => Some(KeyProperty::Y),
            Self::Scale => Some(KeyProperty::Scale),
            Self::Opacity => Some(KeyProperty::Opacity),
            _ => None,
        }
    }

    /// Points it takes in the edit bar, with the space after it.
    fn room(self) -> f32 {
        match self {
            Self::Speed => 82.0,
            Self::Volume => 116.0,
            _ => 104.0,
        }
    }

    /// Low windows lose the last of these first.
    fn rank(self) -> u8 {
        match self {
            Self::Length => 0,
            Self::Volume | Self::TextSize => 1,
            Self::Scale | Self::FadeIn => 2,
            Self::Opacity | Self::FadeOut => 3,
            _ => 4,
        }
    }
}

/// The picture of a linked pair, or the first of the selection.
pub fn leader<'a>(board: &'a Board, selected: &[String]) -> Option<&'a Clip> {
    let clips = || {
        selected
            .iter()
            .filter_map(|id| Some((board.lane_of(id)?, board.clip(id)?)))
    };
    let picture = clips().find(|(lane, _)| lane.kind != LaneKind::Sound);
    picture.or_else(|| clips().next()).map(|(_, clip)| clip)
}

pub fn is_sound(board: &Board, clip: &Clip) -> bool {
    let lane = board.lane_of(clip.id());
    lane.is_some_and(|lane| lane.track.kind == TrackKind::Audio)
}

/// The values of the edit bar for an item.
pub fn values_of(board: &Board, clip: &Clip) -> Vec<Value> {
    use Value::*;
    match clip.item.item_type {
        _ if is_sound(board, clip) => vec![Length, Volume, FadeIn, FadeOut],
        ItemType::Captions | ItemType::Sequence => vec![Length],
        ItemType::Text => vec![Length, TextSize, Opacity],
        ItemType::Graphic | ItemType::Component => vec![Length, Opacity],
        _ if !clip.is_timed() => vec![Length, Scale, Opacity],
        _ => vec![Length, Speed, Scale, Opacity, Volume],
    }
}

pub fn fitting(values: Vec<Value>, room: f32) -> Vec<Value> {
    let mut kept = values;
    while kept.len() > 1 && kept.iter().map(|value| value.room()).sum::<f32>() > room {
        let last = kept.iter().map(|value| value.rank()).max();
        kept.retain(|value| Some(value.rank()) != last);
    }
    kept
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::timeline::board::tests::sample;

    #[test]
    fn a_narrow_bar_keeps_length_and_volume() {
        use Value::*;
        let all = vec![Length, Speed, Scale, Opacity, Volume];
        assert_eq!(fitting(all.clone(), 800.0), all);
        assert_eq!(fitting(all, 300.0), [Length, Volume]);
        assert_eq!(fitting(vec![Length], 10.0), [Length]);
    }

    #[test]
    fn a_linked_pair_is_led_by_its_picture() {
        let board = sample();
        let pair = board.clips().find(|(lane, clip)| {
            lane.kind == LaneKind::Sound && !board.mates(clip.id()).is_empty()
        });
        let sound = pair.unwrap().1.item.id.clone();
        let ids = [sound.clone(), board.mates(&sound)[0].to_string()];
        assert_ne!(leader(&board, &ids).unwrap().id(), sound);
        assert_eq!(leader(&board, &ids[..1]).unwrap().id(), sound);
    }

    #[test]
    fn values_are_written_with_as_many_digits_as_their_step_has() {
        assert_eq!(Value::Rotation.write(-12.0, 30.0), "\u{2212}12°");
        assert_eq!(Value::LetterSpacing.write(-0.02, 30.0), "\u{2212}0.02 em");
        assert_eq!(Value::LineHeight.write(1.05, 30.0), "1.05");
        assert_eq!(Value::FadeIn.write(45.0, 30.0), "1.50 s");
        let low_cut = &effects::EQUALISER.params[0];
        assert_eq!(Value::TrackEffect(low_cut).write(20.0, 30.0), "Off");
        assert_eq!(Value::TrackEffect(low_cut).write(80.0, 30.0), "80 Hz");
    }
}
