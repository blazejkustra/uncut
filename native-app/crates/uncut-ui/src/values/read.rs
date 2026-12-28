//! What a value of an item is now.

use std::sync::Arc;

use serde_json::Value as Json;
use uncut_core::clip_box::{ClipBox, Size};
use uncut_core::component::component_box;
use uncut_core::keys::{KeyProperty, value_at};
use uncut_core::text::{TextDecor, TextLook, TextPlacement, look_of};
use uncut_model::{Item, ItemType, ModuleUse, TimedModule, Track, Transform};

use super::effects::{CROP, MASK, Param};
use super::{Slot, Value};
use crate::timeline::board::{Board, Clip};
use crate::timeline::plan::{has_place, move_option, sound_of};

/// The frame of the item under the playhead, or the nearest it has.
pub fn local_frame(clip: &Clip, frame: f64) -> f64 {
    (frame - clip.start).round().clamp(0.0, clip.duration - 1.0)
}

/// Where a clip or a component is in the picture at a frame of the project.
pub fn picture_box(board: &Board, clip: &Clip, frame: f64) -> ClipBox {
    let canvas = &board.project.canvas;
    let local = local_frame(clip, frame);
    if let Some(component) = component_box(&clip.item, canvas, local) {
        return component;
    }
    let rest = Transform::new();
    let transform = clip.item.transform.as_ref().unwrap_or(&rest);
    let picture = clip.media.as_ref().and_then(|media| Size::of_media(media));
    let keys = clip.item.keys.as_deref().filter(|_| has_place(&clip.item));
    ClipBox::at(transform, keys, canvas, picture, local)
}

/// The same without its keys.
pub fn resting_box(board: &Board, clip: &Clip) -> ClipBox {
    let mut item = (*clip.item).clone();
    item.keys = None;
    let clip = Clip {
        item: Arc::new(item),
        ..clip.clone()
    };
    picture_box(board, &clip, clip.start)
}

/// A text as it is drawn: its own numbers, else those of its look.
pub struct TextNow {
    pub look: &'static TextLook,
    pub place: TextPlacement,
    pub decor: TextDecor,
}

pub fn text_look(board: &Board, item: &Item) -> TextNow {
    let (canvas, theme) = (&board.project.canvas, board.project.theme.as_ref());
    let style = item.style.as_ref();
    let look = look_of(style);
    let place = TextPlacement::new(item.transform.as_ref(), style, canvas, theme);
    TextNow {
        look,
        place,
        decor: TextDecor::new(style, look, place.size),
    }
}

/// The item whose transition opens on a clip: itself, if something lies right before it.
pub fn transition_cut<'a>(board: &'a Board, clip: &Clip) -> Option<&'a Clip> {
    let at = board.find(clip.id())?;
    let lane = &board.lanes[at.lane];
    let before = lane.clips.get(at.clip.checked_sub(1)?)?;
    (lane.is_main() && before.end() == clip.start).then_some(before)
}

pub fn animation(item: &Item, slot: Slot) -> Option<&TimedModule> {
    item.animation.as_ref()?.get(slot.key())
}

fn style_number(item: &Item, key: &str) -> Option<f64> {
    item.style.as_ref()?.get(key)?.as_f64()
}

fn param_now(effects: Option<&[ModuleUse]>, param: &Param) -> f64 {
    let used = effects.unwrap_or_default().iter();
    let mut used = used.filter(|it| it.module == param.module);
    let own = used
        .next()
        .and_then(|it| it.params.as_ref()?.get(param.key))
        .and_then(Json::as_f64);
    own.map_or(param.default, |it| tidy(it * param.times))
}

fn tidy(value: f64) -> f64 {
    (value * 1000.0).round() / 1000.0
}

/// The mask reaches over the whole box until it has a size of its own.
fn mask_now(board: &Board, clip: &Clip, param: &Param, frame: f64) -> f64 {
    let property = mask_property(param.key);
    let keys = clip.item.keys.as_deref();
    let local = local_frame(clip, frame);
    let keyed = property.and_then(|it| value_at(keys, it, local, board.fps));
    let own = keyed.unwrap_or_else(|| param_now(clip.item.effects.as_deref(), param));
    let area = picture_box(board, clip, frame).own();
    match param.key {
        "w" if own <= 0.0 => area.w.round(),
        "h" if own <= 0.0 => area.h.round(),
        _ => own.round(),
    }
}

/// The value whose keys these are.
pub fn value_of_key(property: KeyProperty) -> Value {
    let crop = |key: &str| {
        let param = CROP.params.iter().find(|param| param.key == key);
        param.map_or(Value::X, Value::Effect)
    };
    match property {
        KeyProperty::X => Value::X,
        KeyProperty::Y => Value::Y,
        KeyProperty::Scale => Value::Scale,
        KeyProperty::Opacity => Value::Opacity,
        KeyProperty::MaskX => crop("x"),
        KeyProperty::MaskY => crop("y"),
        KeyProperty::MaskW => crop("w"),
        KeyProperty::MaskH => crop("h"),
    }
}

pub fn mask_property(key: &str) -> Option<KeyProperty> {
    match key {
        "x" => Some(KeyProperty::MaskX),
        "y" => Some(KeyProperty::MaskY),
        "w" => Some(KeyProperty::MaskW),
        "h" => Some(KeyProperty::MaskH),
        _ => None,
    }
}

fn track_effects(track: &Track) -> Option<&[ModuleUse]> {
    track.mixer.as_ref()?.effects.as_deref()
}

fn percent(share: f64) -> f64 {
    tidy(share * 100.0)
}

/// In the numbers the interface shows, at a frame of the project.
pub fn read(board: &Board, clip: &Clip, value: Value, frame: f64) -> f64 {
    let item = &*clip.item;
    let frames = |module: Option<&TimedModule>| module.map_or(0.0, |it| it.duration);
    match value {
        Value::Length => clip.duration,
        Value::Speed => clip.speed(),
        Value::Volume => {
            let sound = sound_of(board, clip.id());
            sound.and_then(|sound| sound.gain_db).unwrap_or(0.0)
        }
        Value::FadeIn => item.fade_in.unwrap_or(0.0),
        Value::FadeOut => item.fade_out.unwrap_or(0.0),
        Value::TransitionLength => frames(item.transition_in.as_ref()),
        Value::AnimationLength(slot) => frames(animation(item, slot)),
        Value::ZoomSize(_) | Value::Pulse | Value::Wiggle => {
            let (slot, key, unit) = value.move_option().unwrap_or((Slot::Loop, "", 1.0));
            let own = move_option(item, slot, key).and_then(Json::as_f64);
            own.map_or(value.shape().default.unwrap_or(0.0), |it| tidy(it / unit))
        }
        Value::Effect(param) if param.module == MASK => mask_now(board, clip, param, frame),
        Value::Effect(param) => param_now(item.effects.as_deref(), param),
        Value::TrackEffect(param) => {
            let lane = board.lane_of(clip.id());
            let effects = lane.and_then(|lane| track_effects(&lane.track));
            param_now(effects, param)
        }
        _ if item.item_type == ItemType::Text || item.item_type == ItemType::Captions => {
            read_text(board, clip, value, frame)
        }
        _ => read_box(board, clip, value, frame),
    }
}

fn read_box(board: &Board, clip: &Clip, value: Value, frame: f64) -> f64 {
    let now = picture_box(board, clip, frame);
    let own = now.own();
    match value {
        Value::X => own.x.round(),
        Value::Y => own.y.round(),
        Value::Width => own.w.round(),
        Value::Height => own.h.round(),
        Value::Scale => percent(now.scale).round(),
        Value::Opacity => percent(now.opacity).round(),
        Value::Radius => (now.radius / now.grown).round(),
        Value::Rotation => {
            let transform = clip.item.transform.as_ref();
            transform.and_then(|it| it.rotate).unwrap_or(0.0)
        }
        _ => 0.0,
    }
}

fn read_text(board: &Board, clip: &Clip, value: Value, frame: f64) -> f64 {
    let item = &*clip.item;
    let transform = item.transform.as_ref();
    let TextNow { look, place, decor } = text_look(board, item);
    let local = local_frame(clip, frame);
    let keyed = |property| value_at(item.keys.as_deref(), property, local, board.fps);
    let shadow = decor.shadow.as_ref();
    let around = decor.background.as_ref();
    match value {
        Value::X => keyed(KeyProperty::X).unwrap_or(place.x).round(),
        Value::Y => keyed(KeyProperty::Y).unwrap_or(place.y).round(),
        Value::Width => place.w.unwrap_or(0.0).round(),
        Value::Rotation => transform.and_then(|it| it.rotate).unwrap_or(0.0),
        Value::Opacity => {
            let own = transform.and_then(|it| it.opacity);
            percent(keyed(KeyProperty::Opacity).or(own).unwrap_or(1.0)).round()
        }
        Value::TextSize => place.size.round(),
        Value::LetterSpacing => tidy(style_number(item, "tracking").unwrap_or(look.tracking)),
        Value::LineHeight => tidy(style_number(item, "lineHeight").unwrap_or(look.line_height)),
        Value::StrokeWidth => decor.stroke.as_ref().map_or(0.0, |it| tidy(it.width)),
        Value::ShadowX => shadow.and_then(|it| it.x).unwrap_or(0.0).round(),
        Value::ShadowY => shadow.and_then(|it| it.y).unwrap_or(0.0).round(),
        Value::ShadowBlur => shadow.and_then(|it| it.blur).unwrap_or(0.0).round(),
        Value::ShadowOpacity => percent(shadow.and_then(|it| it.opacity).unwrap_or(1.0)),
        Value::BoxPadding => around.and_then(|it| it.padding).unwrap_or(0.0).round(),
        Value::BoxRadius => around.and_then(|it| it.radius).unwrap_or(0.0).round(),
        Value::BoxOpacity => percent(around.and_then(|it| it.opacity).unwrap_or(1.0)),
        _ => 0.0,
    }
}

/// One thing of several items: the first one's, and whether the others have the same.
#[derive(Clone, Debug, PartialEq)]
pub struct Shared<T> {
    pub first: T,
    pub is_same: bool,
}

pub fn shared<T: PartialEq>(mut of: impl Iterator<Item = T>) -> Option<Shared<T>> {
    let first = of.next()?;
    let is_same = of.all(|other| other == first);
    Some(Shared { first, is_same })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn items_share_a_value_only_when_all_have_it() {
        let same = shared([1.0, 1.0].into_iter()).unwrap();
        assert_eq!((same.first, same.is_same), (1.0, true));
        let mixed = shared([1.0, 2.0].into_iter()).unwrap();
        assert_eq!((mixed.first, mixed.is_same), (1.0, false));
        assert_eq!(shared(std::iter::empty::<f64>()), None);
    }
}
