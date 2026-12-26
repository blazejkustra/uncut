//! The values of an item that can be dragged and typed, in the edit bar and in the Inspector.

use std::sync::Arc;

use gpui::{App, Window};
use uncut_model::{ItemType, TrackKind};

use super::board::{Board, Clip, LaneKind};
use super::geometry::Edge;
use super::plan::{Fade, Planned, set_fade, set_transform, set_volume, sound_of, trim};
use super::snap::Snap;
use crate::commands::LATER;
use crate::desk::Models;
use crate::number;
use crate::parts::{Change, NumberField, Slider};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Value {
    Length,
    Speed,
    Scale,
    Opacity,
    Volume,
    FadeIn,
    FadeOut,
    X,
    Y,
}

impl Value {
    pub fn name(self) -> &'static str {
        match self {
            Self::Length => "Length",
            Self::Speed => "Speed",
            Self::Scale => "Scale",
            Self::Opacity => "Opacity",
            Self::Volume => "Volume",
            Self::FadeIn => "Fade in",
            Self::FadeOut => "Fade out",
            Self::X => "X",
            Self::Y => "Y",
        }
    }

    /// Points it takes, with the space after it.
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
            Self::Volume => 1,
            Self::Scale | Self::FadeIn => 2,
            Self::Opacity | Self::FadeOut => 3,
            Self::Speed | Self::X | Self::Y => 4,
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

pub fn values_of(board: &Board, clip: &Clip) -> Vec<Value> {
    use Value::*;
    let is_sound = board
        .lane_of(clip.id())
        .is_some_and(|lane| lane.track.kind == TrackKind::Audio);
    match clip.item.item_type {
        _ if is_sound => vec![Length, Volume, FadeIn, FadeOut],
        ItemType::Captions => vec![Length],
        ItemType::Text | ItemType::Graphic | ItemType::Component => vec![Length, Scale, Opacity],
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

fn read(board: &Board, clip: &Clip, value: Value) -> f64 {
    let transform = clip.item.transform.as_ref();
    let share = |value: Option<f64>| (value.unwrap_or(1.0) * 1000.0).round() / 10.0;
    match value {
        Value::Length => clip.duration,
        Value::Speed => clip.speed(),
        Value::Scale => share(transform.and_then(|it| it.scale)),
        Value::Opacity => share(transform.and_then(|it| it.opacity)),
        Value::X => transform.and_then(|it| it.x).unwrap_or(0.0),
        Value::Y => transform.and_then(|it| it.y).unwrap_or(0.0),
        Value::Volume => sound_of(board, clip.id())
            .and_then(|sound| sound.gain_db)
            .unwrap_or(0.0),
        Value::FadeIn => clip.item.fade_in.unwrap_or(0.0),
        Value::FadeOut => clip.item.fade_out.unwrap_or(0.0),
    }
}

fn planned(board: &Board, id: &str, value: Value, now: f64) -> Planned {
    match value {
        Value::Length => {
            let length = board.clip(id).map_or(now, |clip| clip.duration);
            trim(board, id, Edge::End, now - length, &Snap::off(), false)
        }
        Value::Scale => set_transform(board, id, "Scale", |it| it.scale = Some(now / 100.0)),
        Value::Opacity => set_transform(board, id, "Opacity", |it| it.opacity = Some(now / 100.0)),
        Value::X => set_transform(board, id, "Position", |it| it.x = Some(now)),
        Value::Y => set_transform(board, id, "Position", |it| it.y = Some(now)),
        Value::Volume => set_volume(board, id, now),
        Value::FadeIn => set_fade(board, id, Fade::In, now),
        Value::FadeOut => set_fade(board, id, Fade::Out, now),
        Value::Speed => Err(LATER.into()),
    }
}

pub fn value_field(
    models: &Models,
    board: &Arc<Board>,
    clip: &Clip,
    value: Value,
    cx: &App,
) -> NumberField {
    let now = now_of(models, board, clip, value, cx);
    let fps = board.fps;
    let shown = match value {
        Value::Length | Value::FadeIn | Value::FadeOut => number::seconds(now / fps),
        Value::Speed => number::speed(now),
        Value::Scale | Value::Opacity => number::percent(now / 100.0),
        Value::X | Value::Y => format!("{now}"),
        Value::Volume => number::decibels(now),
    };
    let (models, id) = (models.clone(), clip.id().to_string());
    let field = NumberField::new(value.name(), value.name(), now, shown, {
        move |change, window, cx| change_value(&models, &id, value, change, window, cx)
    });
    match value {
        Value::Length | Value::FadeIn | Value::FadeOut => {
            let least = if value == Value::Length { 1.0 } else { 0.0 };
            field
                .range(least, f64::MAX)
                .read(move |text| number::typed_time(text, fps))
        }
        Value::Speed => field.disabled(Some(LATER.into())),
        Value::Scale => field.range(1.0, 1000.0).default_value(100.0),
        Value::Opacity => field.range(0.0, 100.0).default_value(100.0),
        Value::X | Value::Y => field.default_value(0.0),
        Value::Volume => field.step(0.5).range(-60.0, 12.0).default_value(0.0),
    }
}

/// The slider beside a value's field, for the values that have two ends worth seeing.
pub fn value_slider(
    models: &Models,
    board: &Board,
    clip: &Clip,
    value: Value,
    width: f32,
    cx: &App,
) -> Option<Slider> {
    let (least, most, step) = match value {
        Value::Scale => (0.0, 200.0, 1.0),
        Value::Opacity => (0.0, 100.0, 1.0),
        Value::Volume => (-60.0, 12.0, 0.5),
        _ => return None,
    };
    let part = (now_of(models, board, clip, value, cx) - least) / (most - least);
    let (slid, id) = (models.clone(), clip.id().to_string());
    let (rested, of) = (models.clone(), id.clone());
    let slider = Slider::new((value.name(), 0usize), value.name(), part, width, {
        move |part, window, cx| {
            let to = least + ((most - least) * part / step).round() * step;
            let to = if value == Value::Scale {
                to.max(1.0)
            } else {
                to
            };
            change_value(&slid, &id, value, Change::Drag(to), window, cx);
        }
    });
    Some(slider.on_rest(move |window, cx| {
        if let Some((dragged, to)) = rested.stage.read(cx).dragged.filter(|it| it.0 == value) {
            change_value(&rested, &of, dragged, Change::Set(to), window, cx);
        }
    }))
}

fn now_of(models: &Models, board: &Board, clip: &Clip, value: Value, cx: &App) -> f64 {
    match models.stage.read(cx).dragged {
        Some((dragged, now)) if dragged == value => now,
        _ => read(board, clip, value),
    }
}

/// A dragged length shows on the lanes too, before it is an edit.
fn change_value(
    models: &Models,
    id: &str,
    value: Value,
    change: Change,
    window: &mut Window,
    cx: &mut App,
) {
    models.stage.update(cx, |stage, cx| {
        stage.dragged = match change {
            Change::Drag(now) => Some((value, now)),
            Change::Set(_) | Change::Back => None,
        };
        cx.notify();
    });
    models.session.update(cx, |session, cx| {
        let Some(board) = session.kept_board() else {
            return;
        };
        match change {
            Change::Drag(now) if value == Value::Length => {
                let plan = planned(&board, id, value, now);
                session.preview(plan.as_ref().ok(), cx);
            }
            Change::Drag(_) => {}
            Change::Set(now) => session.edit(planned(&board, id, value, now), window, cx),
            Change::Back => session.preview(None, cx),
        }
    });
}

#[cfg(test)]
mod tests {
    use super::super::board::tests::sample;
    use super::*;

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
}
