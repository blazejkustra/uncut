//! Effects on an item's picture and on a track's sound.

use serde_json::Value as Json;
use uncut_core::plan::{is_keyed, keys_field, keys_of};
use uncut_model::shader::SHADER_EFFECT;
use uncut_model::{Item, JsonField as _, Mixer, ModuleUse, Object, Track};

use super::super::board::Board;
use super::boxes::with_key;
use super::item::{one, set_item, set_track};
use super::{Plan, Planned, placed};
use crate::values::effects::{ADJUST, Choice, DUCK, Effect, LOOK, MASK, Param};
use crate::values::{local_frame, mask_property};

fn on_item(item: &Item) -> &[ModuleUse] {
    item.effects.as_deref().unwrap_or_default()
}

pub fn on_track(track: &Track) -> &[ModuleUse] {
    let mixer = track.mixer.as_ref();
    mixer
        .and_then(|mixer| mixer.effects.as_deref())
        .unwrap_or_default()
}

pub fn used<'a>(effects: &'a [ModuleUse], module: &str) -> Option<&'a ModuleUse> {
    effects.iter().find(|it| it.module == module)
}

fn field(effects: Vec<ModuleUse>) -> Object {
    let effects = match effects.is_empty() {
        true => Json::Null,
        false => effects.to_value(),
    };
    one("effects", effects)
}

/// The effects with one parameter changed. The effect is added if it isn't there, and an
/// adjustment or a look back at its default is left out.
fn with_param(effects: &[ModuleUse], module: &str, key: &str, value: Json) -> Vec<ModuleUse> {
    let mut effects = effects.to_vec();
    let at = effects.iter().position(|it| it.module == module);
    let at = at.unwrap_or_else(|| {
        effects.push(ModuleUse::new(module.to_string()));
        effects.len() - 1
    });
    let is_empty = with_param_at(&mut effects, at, key, value);
    if is_empty && module == ADJUST {
        effects.remove(at);
    }
    effects
}

/// True when nothing is left of its parameters.
pub(super) fn with_param_at(effects: &mut [ModuleUse], at: usize, key: &str, value: Json) -> bool {
    let params = effects[at].params.get_or_insert_default();
    match value {
        Json::Null => {
            params.shift_remove(key);
        }
        value => {
            params.insert(key.to_string(), value);
        }
    }
    let is_empty = params.is_empty();
    if is_empty {
        effects[at].params = None;
    }
    is_empty
}

impl Param {
    /// What is kept for a number the interface shows.
    pub fn kept(&self, now: f64) -> Json {
        let is_neutral = self.module == ADJUST && now == self.default;
        if self.off == Some(now) || is_neutral {
            return Json::Null;
        }
        ((now / self.times * 10_000.0).round() / 10_000.0).to_value()
    }
}

pub fn set_effect_number(
    board: &Board,
    id: &str,
    param: &'static Param,
    now: f64,
    frame: f64,
) -> Planned {
    let clip = board.at(placed(board, id)?);
    let property = mask_property(param.key).filter(|_| param.module == MASK);
    if let Some(property) = property.filter(|it| is_keyed(&clip.item, *it)) {
        let local = local_frame(clip, frame);
        let keys = with_key(keys_of(&clip.item), property, local, now.round());
        let set = Object::from_iter([keys_field(keys)]);
        return set_item(board, id, set, format!("Crop {}", clip.name));
    }
    let value = param.kept(now);
    let effects = with_param(on_item(&clip.item), param.module, param.key, value);
    let summary = format!("{} of {}", param.name, clip.name);
    set_item(board, id, field(effects), summary)
}

pub fn set_effect_choice(board: &Board, id: &str, module: &str, key: &str, value: Json) -> Planned {
    let clip = board.at(placed(board, id)?);
    let effects = with_param(on_item(&clip.item), module, key, value);
    set_item(board, id, field(effects), format!("Change {}", clip.name))
}

/// A colour look of a plugin.
#[derive(Clone, Debug, PartialEq)]
pub struct OwnLook {
    pub id: String,
    pub name: String,
    pub numbers: Json,
}

/// None takes the look away.
pub fn set_look(board: &Board, id: &str, look: Option<&str>) -> Planned {
    let clip = board.at(placed(board, id)?);
    let Some(look) = look else {
        return remove_effect(board, id, LOOK);
    };
    let summary = format!("Look of {}", clip.name);
    put_look(board, id, one("look", look), summary)
}

/// A look with its numbers, which stay in the clip when its plugin is gone.
pub fn set_own_look(board: &Board, id: &str, look: &OwnLook) -> Planned {
    let mut params = one("look", look.id.as_str());
    params.insert("custom".to_string(), look.numbers.clone());
    put_look(board, id, params, format!("Look {}", look.name))
}

fn put_look(board: &Board, id: &str, mut look: Object, summary: String) -> Planned {
    let clip = board.at(placed(board, id)?);
    let effects = on_item(&clip.item);
    let mut others: Vec<ModuleUse> = effects.to_vec();
    others.retain(|it| it.module != LOOK);
    let before = used(effects, LOOK).and_then(|it| it.params.as_ref()?.get("intensity").cloned());
    look.extend(before.map(|strength| ("intensity".to_string(), strength)));
    let mut with = ModuleUse::new(LOOK.to_string());
    with.params = Some(look);
    others.insert(0, with);
    set_item(board, id, field(others), summary)
}

pub fn add_effect(board: &Board, id: &str, effect: &Effect) -> Planned {
    let clip = board.at(placed(board, id)?);
    let mut effects = on_item(&clip.item).to_vec();
    if used(&effects, effect.module).is_some() {
        return Ok(Plan::default());
    }
    let mut added = ModuleUse::new(effect.module.to_string());
    let choices = effect.choices.iter().filter_map(|choice| match choice {
        Choice::Colour { key, default, .. } => Some((key.to_string(), Json::from(*default))),
        Choice::One { key, of, .. } => Some((key.to_string(), Json::from(of[0].0))),
        Choice::Switch { .. } => None,
    });
    let params: Object = choices.collect();
    added.params = (!params.is_empty()).then_some(params);
    effects.push(added);
    let summary = format!("Add {} to {}", effect.name.to_lowercase(), clip.name);
    set_item(board, id, field(effects), summary)
}

pub fn remove_effect(board: &Board, id: &str, module: &str) -> Planned {
    let clip = board.at(placed(board, id)?);
    let mut effects = on_item(&clip.item).to_vec();
    effects.retain(|it| it.module != module);
    let name = crate::values::effects::effect(module).map_or("an effect", |it| it.name);
    let summary = format!("Remove {} from {}", name.to_lowercase(), clip.name);
    set_item(board, id, field(effects), summary)
}

/// Puts a shader on a clip in place of the one it has: a clip is drawn through one of them.
pub fn set_shader(board: &Board, id: &str, shader: Option<ModuleUse>, name: &str) -> Planned {
    let clip = board.at(placed(board, id)?);
    let mut effects = on_item(&clip.item).to_vec();
    effects.retain(|it| it.module != SHADER_EFFECT);
    let verb = if shader.is_some() { "Add" } else { "Remove" };
    effects.extend(shader);
    let summary = format!("{verb} {} on {}", name.to_lowercase(), clip.name);
    set_item(board, id, field(effects), summary)
}

/// One of the settings a shader has of its own.
#[derive(Clone, Debug, PartialEq)]
pub struct ShaderSetting {
    pub shader: Json,
    pub key: String,
    pub label: String,
}

/// Leaves a clip alone that has another shader by now.
pub fn set_shader_value(board: &Board, id: &str, to: &ShaderSetting, value: Json) -> Planned {
    let clip = board.at(placed(board, id)?);
    let mut effects = on_item(&clip.item).to_vec();
    let is_meant = |params: &&mut Object| params.get("shader") == Some(&to.shader);
    let shader = effects.iter_mut().find(|it| it.module == SHADER_EFFECT);
    let params = shader.and_then(|it| it.params.as_mut()).filter(is_meant);
    let Some(params) = params else {
        return Ok(Plan::default());
    };
    let mut values = params.get("values").and_then(Json::as_object).cloned();
    values.get_or_insert_default().insert(to.key.clone(), value);
    params.insert("values".to_string(), values.into());
    let summary = format!("{} of {}", to.label, clip.name);
    set_item(board, id, field(effects), summary)
}

/// Turns an effect off and keeps its settings, or on again.
pub fn bypass_effect(board: &Board, id: &str, module: &str, is_off: bool) -> Planned {
    let clip = board.at(placed(board, id)?);
    let mut effects = on_item(&clip.item).to_vec();
    for effect in effects.iter_mut().filter(|it| it.module == module) {
        effect.bypass = is_off.then_some(true);
    }
    let verb = if is_off { "Turn off" } else { "Turn on" };
    let summary = format!("{verb} an effect of {}", clip.name);
    set_item(board, id, field(effects), summary)
}

pub(super) fn set_track_effects(track: &Track, effects: Vec<ModuleUse>, summary: String) -> Plan {
    let mut mixer = track.mixer.clone().unwrap_or_else(Mixer::new);
    mixer.effects = (!effects.is_empty()).then_some(effects);
    set_track(track, one("mixer", mixer.to_value()), summary)
}

pub fn set_track_number(track: &Track, param: &'static Param, now: f64) -> Plan {
    let effects = with_param(on_track(track), param.module, param.key, param.kept(now));
    set_track_effects(track, effects, format!("{} of {}", param.name, track.name))
}

/// Turning one off keeps its settings.
pub fn switch_track_effect(track: &Track, effect: &Effect, is_on: bool) -> Plan {
    let mut effects = on_track(track).to_vec();
    match effects.iter_mut().find(|it| it.module == effect.module) {
        Some(known) => known.bypass = (!is_on).then_some(true),
        None if is_on => effects.push(ModuleUse::new(effect.module.to_string())),
        None => {}
    }
    let state = if is_on { "on" } else { "off" };
    let summary = format!("{} {state} for {}", effect.name, track.name);
    set_track_effects(track, effects, summary)
}

/// Turning ducking on needs a track to go down under: `usual` is taken when none was chosen.
pub fn switch_ducking(track: &Track, usual: Option<String>, is_on: bool) -> Plan {
    let mut under = ducks_under(track);
    if under.is_empty() && is_on {
        under.extend(usual);
    }
    let mut effects = with_param(on_track(track), DUCK, "under", Json::from(under));
    for effect in effects.iter_mut().filter(|it| it.module == DUCK) {
        effect.bypass = (!is_on).then_some(true);
    }
    let state = if is_on { "on" } else { "off" };
    set_track_effects(
        track,
        effects,
        format!("Ducking {state} for {}", track.name),
    )
}

/// The tracks a track goes down under.
pub fn ducks_under(track: &Track) -> Vec<String> {
    let under = used(on_track(track), DUCK).and_then(|it| it.params.as_ref()?.get("under"));
    let ids = under.and_then(Json::as_array).into_iter().flatten();
    ids.filter_map(|id| id.as_str().map(str::to_string))
        .collect()
}

pub fn set_ducks_under(track: &Track, under: Vec<String>) -> Plan {
    let effects = with_param(on_track(track), DUCK, "under", Json::from(under));
    set_track_effects(track, effects, format!("Ducking of {}", track.name))
}

pub fn is_active(effects: &[ModuleUse], module: &str) -> bool {
    used(effects, module).is_some_and(|it| it.bypass != Some(true))
}

#[cfg(test)]
mod tests {
    use super::super::super::board::tests::sample;
    use super::super::tests::sent;
    use super::*;
    use crate::values::effects::{ADJUSTMENTS, COMPRESS, EFFECTS, EQUALISER};
    use serde_json::json;

    #[test]
    fn an_adjustment_back_at_nothing_leaves_no_effect() {
        let board = sample();
        let id = board.lanes[board.main().unwrap()].clips[0].id().to_string();
        let contrast = &ADJUSTMENTS[1];
        let plan = set_effect_number(&board, &id, contrast, 40.0, 0.0).unwrap();
        assert_eq!(
            sent(&plan)[0]["set"]["effects"],
            json!([{ "module": "effect.color", "params": { "contrast": 0.4 } }])
        );
        let after = plan.preview(&board);
        let back = set_effect_number(&after, &id, contrast, 0.0, 0.0).unwrap();
        assert_eq!(sent(&back)[0]["set"], json!({ "effects": null }));
    }

    #[test]
    fn a_look_goes_first_and_keeps_its_strength() {
        let board = sample();
        let id = board.lanes[board.main().unwrap()].clips[0].id().to_string();
        let blurred = add_effect(&board, &id, &EFFECTS[0])
            .unwrap()
            .preview(&board);
        let warm = set_look(&blurred, &id, Some("warm")).unwrap();
        let effects = &sent(&warm)[0]["set"]["effects"];
        assert_eq!(effects[0]["params"]["look"], "warm");
        assert_eq!(effects[1]["module"], "effect.blur");
    }

    #[test]
    fn a_track_keeps_the_settings_of_what_is_off() {
        let board = sample();
        let sound = board.lanes.last().unwrap();
        let ratio = &COMPRESS.params[1];
        let set = set_track_number(&sound.track, ratio, 5.0).preview(&board);
        let track = &set.lanes.last().unwrap().track;
        assert!(is_active(on_track(track), COMPRESS.module));
        let off = switch_track_effect(track, &COMPRESS, false);
        assert_eq!(
            sent(&off)[0]["set"]["mixer"]["effects"],
            json!([{ "module": "audio.compressor", "params": { "ratio": 5 }, "bypass": true }])
        );
    }

    #[test]
    fn a_cut_of_the_eq_at_its_end_is_off() {
        let board = sample();
        let track = &board.lanes.last().unwrap().track;
        let low_cut = &EQUALISER.params[0];
        let on = set_track_number(track, low_cut, 80.0);
        let params = &sent(&on)[0]["set"]["mixer"]["effects"][0]["params"];
        assert_eq!(params["lowCutHz"], 80);
        let board = on.preview(&board);
        let off = set_track_number(&board.lanes.last().unwrap().track, low_cut, 20.0);
        let effect = &sent(&off)[0]["set"]["mixer"]["effects"][0];
        assert!(effect.get("params").is_none(), "{effect}");
    }
}
