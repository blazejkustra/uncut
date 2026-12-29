//! Edits of the Mixer: a track's volume, pan and chain of effects, and the master.

use serde_json::Value as Json;
use uncut_model::{JsonField as _, Loudness, Master, Mixer, ModuleUse, Project, Track};

use super::super::board::Board;
use super::effects::{on_track, set_track_effects, with_param_at};
use super::item::{one, set_project, set_track};
use super::{Plan, Planned};
use crate::number::decibels;
use crate::values::effects::{COMPRESS, EQUALISER, Effect, Param, effect};

pub const LIMITER: &str = "audio.limiter";
pub const DEFAULT_CEILING: f64 = -1.0;
pub const DEFAULT_TARGET: f64 = -14.0;
/// What films are brought to, by where they are shown.
pub const TARGETS: [(f64, &str); 3] = [(-14.0, "Normal"), (-16.0, "Quieter"), (-23.0, "Broadcast")];
/// Volumes from silence to the loudest.
pub const VOLUMES: (f64, f64) = (-60.0, 12.0);

/// A place in a track's chain, with the module that was seen there.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Slot {
    pub index: usize,
    pub module: String,
}

impl Slot {
    pub fn name(&self) -> &str {
        effect(&self.module).map_or(self.module.as_str(), |it| it.name)
    }

    /// None when the chain changed meanwhile.
    pub fn of<'a>(&self, track: &'a Track) -> Option<&'a ModuleUse> {
        let used = on_track(track).get(self.index);
        used.filter(|it| it.module == self.module)
    }

    fn check(&self, track: &Track) -> Result<Vec<ModuleUse>, String> {
        self.of(track)
            .ok_or("That effect isn't on the track any more.")?;
        Ok(on_track(track).to_vec())
    }
}

fn mixed(track: &Track, change: impl FnOnce(&mut Mixer), summary: String) -> Plan {
    let mut mixer = track.mixer.clone().unwrap_or_else(Mixer::new);
    change(&mut mixer);
    set_track(track, one("mixer", unless_empty(mixer.to_value())), summary)
}

fn unless_empty(value: Json) -> Json {
    match value.as_object().is_some_and(serde_json::Map::is_empty) {
        true => Json::Null,
        false => value,
    }
}

pub fn set_track_volume(board: &Board, track: &str, db: f64) -> Planned {
    board.desk().set_track_volume(track, db).map(Plan::from)
}

/// From -1, all the way left, to 1.
pub fn set_pan(board: &Board, track: &str, pan: f64) -> Planned {
    let track = super::track(board, track)?;
    let pan = (pan.clamp(-1.0, 1.0) * 100.0).round() / 100.0;
    let set = |mixer: &mut Mixer| mixer.pan = (pan != 0.0).then_some(pan);
    Ok(mixed(track, set, format!("Pan of {}", track.name)))
}

#[derive(Clone, Copy, PartialEq)]
pub enum Added {
    One(&'static Effect),
    /// An EQ and a compressor for speech.
    VoicePreset,
}

fn with_params(effect: &Effect, params: &[(&str, f64)]) -> ModuleUse {
    let mut used = ModuleUse::new(effect.module.to_string());
    let params = params.iter();
    let params = params.map(|(key, value)| (key.to_string(), value.to_value()));
    used.params = Some(params.collect());
    used
}

pub fn add_to_track(track: &Track, added: Added) -> Plan {
    let mut effects = on_track(track).to_vec();
    let name = match added {
        Added::One(effect) => {
            effects.push(ModuleUse::new(effect.module.to_string()));
            effect.name
        }
        Added::VoicePreset => {
            effects.push(with_params(
                &EQUALISER,
                &[
                    ("lowCutHz", 80.0),
                    ("midGainDb", 4.0),
                    ("midHz", 3500.0),
                    ("midQ", 0.9),
                ],
            ));
            effects.push(with_params(
                &COMPRESS,
                &[
                    ("thresholdDb", -20.0),
                    ("ratio", 2.5),
                    ("attackMs", 10.0),
                    ("releaseMs", 150.0),
                    ("makeupDb", 2.0),
                ],
            ));
            "the voice preset"
        }
    };
    set_track_effects(track, effects, format!("Add {name} to {}", track.name))
}

pub fn set_slot_numbers(track: &Track, slot: &Slot, numbers: &[(&'static Param, f64)]) -> Planned {
    let mut effects = slot.check(track)?;
    for (param, now) in numbers {
        with_param_at(&mut effects, slot.index, param.key, param.kept(*now));
    }
    let summary = format!("{} on {}", slot.name(), track.name);
    Ok(set_track_effects(track, effects, summary))
}

pub fn switch_slot(track: &Track, slot: &Slot, is_on: bool) -> Planned {
    let mut effects = slot.check(track)?;
    effects[slot.index].bypass = (!is_on).then_some(true);
    let state = if is_on { "on" } else { "off" };
    let summary = format!("{} {state} for {}", slot.name(), track.name);
    Ok(set_track_effects(track, effects, summary))
}

pub fn remove_slot(track: &Track, slot: &Slot) -> Planned {
    let mut effects = slot.check(track)?;
    effects.remove(slot.index);
    let summary = format!("Remove {} from {}", slot.name(), track.name);
    Ok(set_track_effects(track, effects, summary))
}

/// Where a slot goes when it is moved one place, if there is one.
pub fn neighbour(track: &Track, slot: &Slot, is_later: bool) -> Option<Slot> {
    let index = match is_later {
        true => slot.index + 1,
        false => slot.index.checked_sub(1)?,
    };
    (index < on_track(track).len()).then(|| Slot {
        index,
        ..slot.clone()
    })
}

pub fn move_slot(track: &Track, slot: &Slot, is_later: bool) -> Planned {
    let mut effects = slot.check(track)?;
    let Some(to) = neighbour(track, slot, is_later) else {
        return Ok(Plan::default());
    };
    effects.swap(slot.index, to.index);
    let summary = format!("Move {} on {}", slot.name(), track.name);
    Ok(set_track_effects(track, effects, summary))
}

fn volume(db: f64) -> Option<f64> {
    let db = (db.clamp(VOLUMES.0, VOLUMES.1) * 10.0).round() / 10.0;
    (db != 0.0).then_some(db)
}

fn mastered(project: &Project, change: impl FnOnce(&mut Master), summary: String) -> Plan {
    let mut master = project.master.clone().unwrap_or_else(Master::new);
    change(&mut master);
    let set = one("master", unless_empty(master.to_value()));
    set_project(project, set, summary)
}

pub fn set_master_volume(project: &Project, db: f64) -> Plan {
    let summary = format!("Master volume to {}", decibels(db));
    mastered(project, |master| master.gain_db = volume(db), summary)
}

/// Where the limiter holds the master. None when it is off.
pub fn ceiling_of(project: &Project) -> Option<f64> {
    let effects = project.master.as_ref().and_then(|it| it.effects.as_ref());
    let used = effects.and_then(|it| it.iter().find(|it| it.module == LIMITER));
    let Some(used) = used else {
        return Some(DEFAULT_CEILING);
    };
    let params = used.params.as_ref();
    let ceiling = params.and_then(|it| it.get("ceilingDb")?.as_f64());
    (used.bypass != Some(true)).then_some(ceiling.unwrap_or(DEFAULT_CEILING))
}

pub fn set_ceiling(project: &Project, ceiling: Option<f64>) -> Plan {
    let limiter = match ceiling {
        Some(DEFAULT_CEILING) => None,
        Some(ceiling) => {
            let mut used = ModuleUse::new(LIMITER.to_string());
            let ceiling = (ceiling.clamp(-12.0, 0.0) * 10.0).round() / 10.0;
            used.params = Some(one("ceilingDb", ceiling.to_value()));
            Some(used)
        }
        None => {
            let mut used = ModuleUse::new(LIMITER.to_string());
            used.bypass = Some(true);
            Some(used)
        }
    };
    let change = |master: &mut Master| {
        let mut effects = master.effects.take().unwrap_or_default();
        effects.retain(|it| it.module != LIMITER);
        effects.extend(limiter);
        master.effects = (!effects.is_empty()).then_some(effects);
    };
    let summary = match ceiling {
        Some(ceiling) => format!("Limiter at {}", decibels(ceiling)),
        None => "Limiter off".to_string(),
    };
    mastered(project, change, summary)
}

pub fn target_of(project: &Project) -> f64 {
    let loudness = project.master.as_ref().and_then(|it| it.loudness.as_ref());
    loudness.map_or(DEFAULT_TARGET, |it| it.target_lufs)
}

pub fn set_target(project: &Project, lufs: f64) -> Plan {
    let loudness = (lufs != DEFAULT_TARGET).then(|| Loudness::new(lufs));
    let change = |master: &mut Master| master.loudness = loudness;
    mastered(project, change, "Loudness target".to_string())
}

#[cfg(test)]
mod tests {
    use super::super::super::board::tests::sample;
    use super::super::tests::sent;
    use super::*;
    use serde_json::json;

    fn after(plan: &Plan) -> Track {
        let board = plan.preview(&sample());
        (*board.lanes.last().unwrap().track).clone()
    }

    fn sound() -> Track {
        (*sample().lanes.last().unwrap().track).clone()
    }

    #[test]
    fn a_volume_and_a_pan_back_at_nothing_leave_nothing() {
        let board = sample();
        let quiet = set_track_volume(&board, "music", -6.04).unwrap();
        assert_eq!(sent(&quiet)[0]["set"], json!({ "mixer": { "gainDb": -6 } }));
        let left = set_pan(&board, "music", -0.3).unwrap().preview(&board);
        let middle = set_pan(&left, "music", 0.0).unwrap();
        assert_eq!(sent(&middle)[0]["set"], json!({ "mixer": null }));
    }

    #[test]
    fn slots_are_edited_moved_and_removed_by_their_place() {
        let track = after(&add_to_track(&sound(), Added::VoicePreset));
        let slots = on_track(&track);
        let at = slots.len() - 2;
        let eq = Slot {
            index: at,
            module: EQUALISER.module.into(),
        };
        assert_eq!(slots[at].params.as_ref().unwrap()["midHz"], 3500);
        let moved = after(&move_slot(&track, &eq, true).unwrap());
        assert_eq!(on_track(&moved)[at + 1].module, EQUALISER.module);
        assert!(
            remove_slot(&moved, &eq).is_err(),
            "another effect is there now"
        );
        let next = neighbour(&track, &eq, true).unwrap();
        let removed = after(&remove_slot(&moved, &next).unwrap());
        assert_eq!(on_track(&removed).len(), at + 1);
    }

    #[test]
    fn the_limiter_at_its_default_is_not_kept() {
        let mut project = (*sample().project).clone();
        project.master = None;
        assert_eq!(ceiling_of(&project), Some(-1.0));
        assert!(set_ceiling(&project, Some(-1.0)).ops.is_empty());
        let off = set_ceiling(&project, None);
        let effects = &sent(&off)[0]["set"]["master"]["effects"];
        assert_eq!(
            effects,
            &json!([{ "module": "audio.limiter", "bypass": true }])
        );
        let off = off.preview(&sample()).project;
        assert_eq!(ceiling_of(&off), None);
        let on = set_ceiling(&off, Some(-2.0)).preview(&sample()).project;
        assert_eq!(ceiling_of(&on), Some(-2.0));
    }
}
