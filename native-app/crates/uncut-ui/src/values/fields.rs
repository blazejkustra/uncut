//! The controls of an item's values.

use gpui::{App, ElementId, SharedString, Window};
use uncut_model::{Id, JsonField as _};

use super::effects::{LOOK, MASK, Param};
use super::{Shape, Shared, Unit, Value, animation, picture_box, read, shared};
use crate::desk::Models;
use crate::number;
use crate::parts::{Change, NumberField, Slider};
use crate::timeline::board::Board;
use crate::timeline::plan::{
    self, Fade, Planned, for_all, set_box, set_effect_number, set_fade, set_length, set_speed,
    set_text_number, set_transition, set_volume,
};
use uncut_model::ItemType;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Keep {
    /// A draft of the whole project, while something is dragged: the picture and the lanes show it.
    Draft,
    Edit,
    /// The drag was given up.
    Nothing,
}

/// Plans on the project as it is kept, with the frame at the playhead. It ends cropping in the
/// picture, which shows a clip without its crop, so that the change is seen.
pub fn apply(
    models: &Models,
    keep: Keep,
    planned: impl FnOnce(&Board, f64) -> Planned,
    window: &mut Window,
    cx: &mut App,
) {
    if keep != Keep::Nothing {
        models
            .desk
            .update(cx, |desk, cx| desk.crop_in_picture(None, cx));
    }
    apply_while_cropping(models, keep, planned, window, cx);
}

pub fn apply_while_cropping(
    models: &Models,
    keep: Keep,
    planned: impl FnOnce(&Board, f64) -> Planned,
    window: &mut Window,
    cx: &mut App,
) {
    let frame = models.transport.read(cx).frame();
    models.session.update(cx, |session, cx| {
        if keep != Keep::Nothing {
            session.keep_typed(window, cx);
        }
        let Some(board) = session.kept_board() else {
            return;
        };
        match keep {
            Keep::Draft => session.preview(planned(&board, frame).ok().as_ref(), cx),
            Keep::Edit => session.edit(planned(&board, frame), window, cx),
            Keep::Nothing => session.preview(None, cx),
        }
    });
}

/// Words that are typed: one edit once they are done or something else is changed. `shown` is how
/// they look until then.
pub fn apply_typed(
    models: &Models,
    keep: Keep,
    shown: impl FnOnce(&Board) -> Planned,
    typed: impl FnOnce(&Board) -> Planned,
    window: &mut Window,
    cx: &mut App,
) {
    if keep != Keep::Draft {
        let session = &models.session;
        session.update(cx, |session, cx| session.preview_typed(None, None, cx));
        return apply(models, keep, |board, _| typed(board), window, cx);
    }
    models.session.update(cx, |session, cx| {
        if let Some(board) = session.kept_board() {
            let shown = shown(&board).ok();
            session.preview_typed(shown.as_ref(), typed(&board).ok(), cx);
        }
    });
}

pub fn change(
    models: &Models,
    change: Change,
    planned: impl FnOnce(&Board, f64, f64) -> Planned,
    window: &mut Window,
    cx: &mut App,
) {
    let (keep, now) = match change {
        Change::Drag(now) => (Keep::Draft, now),
        Change::Set(now) => (Keep::Edit, now),
        Change::Back => (Keep::Nothing, 0.0),
    };
    apply(
        models,
        keep,
        |board, frame| planned(board, now, frame),
        window,
        cx,
    );
}

pub fn plan_value(board: &Board, id: &str, value: Value, now: f64, frame: f64) -> Planned {
    let clip = board
        .clip(id)
        .ok_or("That item isn't in the project any more.")?;
    match value {
        Value::Length => set_length(board, id, now),
        Value::Speed => set_speed(board, id, now),
        Value::Volume => set_volume(board, id, now),
        Value::FadeIn => set_fade(board, id, Fade::In, now),
        Value::FadeOut => set_fade(board, id, Fade::Out, now),
        Value::TransitionLength => {
            let transition = clip.item.transition_in.as_ref();
            let module = transition.ok_or("There is no transition any more.")?;
            set_transition(board, id, Some((&module.module, now)))
        }
        Value::AnimationLength(slot) => {
            animation(&clip.item, slot).ok_or("There is no animation any more.")?;
            plan::set_animation_length(board, id, slot, now)
        }
        Value::ZoomSize(_) | Value::Pulse | Value::Wiggle => {
            let (slot, key, unit) = value.move_option().ok_or("That move has no such option.")?;
            plan::set_move_option(board, id, slot, key, to_fixed(now * unit).to_value())
        }
        Value::Effect(param) => set_effect_number(board, id, param, now, frame),
        Value::TrackEffect(param) => {
            let lane = board.lane_of(id).ok_or("That track is gone.")?;
            Ok(plan::set_track_number(&lane.track, param, now))
        }
        _ if matches!(clip.item.item_type, ItemType::Text | ItemType::Captions) => {
            set_text_number(board, id, value, now, frame)
        }
        _ => set_box(board, id, value, now, frame),
    }
}

fn to_fixed(value: f64) -> f64 {
    (value * 1000.0).round() / 1000.0
}

fn now_of(board: &Board, ids: &[Id], value: Value, frame: f64) -> Shared<f64> {
    let clips = ids.iter().filter_map(|id| board.clip(id));
    let values = shared(clips.map(|clip| read(board, clip, value, frame)));
    values.unwrap_or(Shared {
        first: 0.0,
        is_same: true,
    })
}

impl Value {
    /// Two effects may have a parameter of one name.
    pub fn id(self) -> SharedString {
        match self {
            Self::Effect(param) | Self::TrackEffect(param) => {
                format!("{}.{}", param.module, param.key).into()
            }
            _ => self.name().into(),
        }
    }

    /// Its name on its own, away from the section it is in.
    fn full_name(self) -> SharedString {
        match self {
            Self::Width => "Width".into(),
            Self::Height => "Height".into(),
            Self::TransitionLength => "Transition length".into(),
            Self::Effect(param) | Self::TrackEffect(param) if param.module != LOOK => {
                let effect = super::effects::effect(param.module).map(|it| it.name);
                match effect.filter(|name| *name != param.name) {
                    Some(effect) => format!("{effect}, {}", param.name.to_lowercase()).into(),
                    None => param.name.into(),
                }
            }
            _ => self.name().into(),
        }
    }
}

const LENGTHS: &str = "Type a length such as 2 s, 58 f or 1:02:10, which ends in frames.";

/// One value of one or several items. An edit goes to all of them.
pub fn value_field(
    models: &Models,
    board: &Board,
    ids: &[Id],
    value: Value,
    cx: &App,
) -> NumberField {
    let frame = models.transport.read(cx).frame();
    let now = now_of(board, ids, value, frame);
    let fps = board.fps;
    let shape = value.shape();
    let is_ramped = ramps(board, ids, value);
    let shown = match now.is_same {
        true if is_ramped => "Ramp".to_string(),
        true => value.write(now.first, fps),
        false => "Mixed".to_string(),
    };
    let (models, ids) = (models.clone(), ids.to_vec());
    let field = NumberField::new(value.id(), value.full_name(), now.first, shown, {
        move |to, window, cx| change_all(&models, &ids, value, to, window, cx)
    })
    .label(value.name())
    .mixed(!now.is_same || is_ramped)
    .step(shape.step)
    .range(shape.range.0, shape.range.1);
    let field = match shape.default {
        Some(default) => field.default_value(default),
        None => field,
    };
    match shape.unit {
        Unit::Time => field.read(LENGTHS, move |text| number::typed_length(text, fps)),
        _ => field,
    }
}

/// A speed that changes along the clip has no one number.
fn ramps(board: &Board, ids: &[Id], value: Value) -> bool {
    let mut clips = ids.iter().filter_map(|id| board.clip(id));
    value == Value::Speed && clips.any(|clip| plan::is_ramped(&clip.item))
}

fn change_all(
    models: &Models,
    ids: &[Id],
    value: Value,
    to: Change,
    window: &mut Window,
    cx: &mut App,
) {
    let planned = |board: &Board, now: f64, frame: f64| {
        for_all(board, ids, |board, id| {
            plan_value(board, id, value, now, frame)
        })
    };
    change(models, to, planned, window, cx);
}

/// A crop goes as far as the clip does. A side of 0 stands for the whole side, so it starts at 1.
fn crop_shape(board: &Board, ids: &[Id], param: &'static Param, frame: f64) -> Shape {
    let shape = Value::Effect(param).shape();
    let Some(clip) = ids.iter().find_map(|id| board.clip(id)) else {
        return shape;
    };
    let area = picture_box(board, clip, frame).own();
    let side = |whole: f64| {
        let whole = whole.round().max(2.0);
        ((1.0, whole), Some(whole))
    };
    let most = param
        .range
        .1
        .min((area.w.min(area.h) / 2.0).round().max(1.0));
    let (ends, default) = match param.key {
        "w" => side(area.w),
        "h" => side(area.h),
        "radius" | "feather" => ((0.0, most), shape.default),
        _ => return shape,
    };
    Shape {
        slider: Some(ends),
        default,
        ..shape
    }
}

/// The slider beside a value's field, for the values that have two ends worth seeing.
pub fn value_slider(
    models: &Models,
    board: &Board,
    ids: &[Id],
    value: Value,
    cx: &App,
) -> Option<Slider> {
    let frame = models.transport.read(cx).frame();
    let shape = match value {
        Value::Effect(param) if param.module == MASK => crop_shape(board, ids, param, frame),
        _ => value.shape(),
    };
    let ends = shape.slider?;
    let now = now_of(board, ids, value, frame).first;
    let (models, ids) = (models.clone(), ids.to_vec());
    let id = ElementId::from(SharedString::from(format!("{} slider", value.id())));
    let slider = Slider::new(id, value.full_name(), ends, now, {
        move |to, window, cx| change_all(&models, &ids, value, to, window, cx)
    })
    .step(shape.step)
    .shown(value.write(now, board.fps));
    Some(match shape.default {
        Some(default) => slider.default_value(default),
        None => slider,
    })
}
