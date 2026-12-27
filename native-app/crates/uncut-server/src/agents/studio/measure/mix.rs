//! How loud the mix is by role as it is exported, and each effect against the voice or the music
//! around it.

use std::collections::HashSet;
use std::sync::Arc;

use serde_json::{Map, Value, json};
use uncut_agent::hosts::Edit;
use uncut_audio::LoudnessTrace;
use uncut_checks::{RoledSound, SfxKind, SoundRole, sound_roles};
use uncut_compat::json::number;
use uncut_compat::number::{pow, round, to_fixed, to_text};
use uncut_engine::{EngineError, trace_mix};
use uncut_media::Cancel;
use uncut_model::{Id, Item, Project};

use super::super::Bench;
use super::super::bench::sentence;
use super::tenths;
use crate::library::ProjectFiles;

/// How far under the voice an effect's loudest moment lies, in decibels. Set by ear.
const EFFECT_UNDER_VOICE: (f64, f64) = (22.0, 30.0);
const EFFECT_UNDER_MUSIC: (f64, f64) = (6.0, 18.0);
const MUSIC_UNDER_VOICE: (f64, f64) = (10.0, 20.0);
/// Seconds before and after an effect that count as around it.
const AROUND: f64 = 3.0;
/// In LUFS. What is quieter is silence.
const SILENT: f64 = -60.0;
const MOST_POINTS: f64 = 60.0;
const USUAL_TARGET: f64 = -14.0;
/// A momentary reading covers so many seconds.
const WINDOW: f64 = 0.4;
/// Fewer readings say nothing about the loudness.
const LEAST_READINGS: usize = 5;
const TIMES_NOTE: &str =
    "short-term loudness (3 s window, LUFS as exported) at the end of each step; null is silence";

const ROLES: [SoundRole; 4] = [
    SoundRole::Voice,
    SoundRole::Music,
    SoundRole::Effects,
    SoundRole::Other,
];

/// None when nothing sounds.
pub fn measure(bench: &Bench, edit: &Edit, cancel: &Cancel) -> Result<Option<Value>, String> {
    let project = &edit.project;
    let sounds = sound_roles(project, None);
    let groups = ROLES.map(|role| {
        let own = sounds.iter().filter(|sound| sound.role == role);
        own.map(|sound| sound.item.clone()).collect::<HashSet<Id>>()
    });
    let files = ProjectFiles::new(&edit.folder, project);
    let files = Arc::new(files.measuring(bench.tools.clone(), cancel.clone()));
    let traces = trace_mix(&bench.tools, files, project, &groups, cancel);
    let traces = traces.map_err(|error| match &error {
        EngineError::Audio(_) => format!("The sound couldn't be mixed: {error}"),
        _ => sentence(&error, edit),
    })?;
    let mut traces = traces.into_iter();
    let Some(master) = traces.next().flatten() else {
        return Ok(None);
    };
    let roles = ROLES.into_iter().zip(traces);
    let roles = roles.filter_map(|(role, trace)| Some((role, trace?)));
    let mix = Mix {
        master,
        roles: roles.collect(),
        shift: 0.0,
    };
    Ok(Some(mix.report(project, &sounds)))
}

struct Mix {
    master: LoudnessTrace,
    roles: Vec<(SoundRole, LoudnessTrace)>,
    /// What the export adds to bring the whole to the project's loudness.
    shift: f64,
}

impl Mix {
    fn role(&self, role: SoundRole) -> Option<&LoudnessTrace> {
        let mut roles = self.roles.iter();
        roles.find(|(own, _)| *own == role).map(|(_, trace)| trace)
    }

    fn as_exported(&self, level: Option<f64>) -> Value {
        level.map_or(Value::Null, |level| number(tenths(level + self.shift)))
    }

    fn report(mut self, project: &Project, sounds: &[RoledSound]) -> Value {
        let loudness = project
            .master
            .as_ref()
            .and_then(|master| master.loudness.as_ref());
        let target = loudness.map_or(USUAL_TARGET, |loudness| loudness.target_lufs);
        self.shift = self.master.lufs.map_or(0.0, |lufs| tenths(target - lufs));
        let mut report = json!({
            "levels": self.levels(target),
            "master": {
                "lufs": self.as_exported(self.master.lufs),
                "peakIntoLimiter": self.as_exported(self.master.true_peak_db),
                "exportGainDb": number(self.shift),
                "targetLufs": number(target),
            },
            "roles": self.each_role(|trace| json!({ "lufs": self.as_exported(trace.lufs) })),
        });
        if let Some(music) = self.music_under_voice() {
            report["music"] = music.into();
        }
        report["effects"] = self.effects(project, sounds).into();
        let every = self.master.momentary.len() as f64 * LoudnessTrace::STEP / MOST_POINTS;
        let every = every.ceil().max(1.0);
        let mut times = Map::new();
        times.insert("every".into(), format!("{} s", to_text(every)).into());
        times.insert("note".into(), TIMES_NOTE.into());
        times.extend(self.each_role(|trace| self.over_time(trace, every)));
        report["overTime"] = times.into();
        report
    }

    fn each_role(&self, of: impl Fn(&LoudnessTrace) -> Value) -> Map<String, Value> {
        let roles = self.roles.iter();
        roles
            .map(|(role, trace)| (role.as_str().to_owned(), of(trace)))
            .collect()
    }

    fn levels(&self, target: f64) -> String {
        let level = |name: &str, lufs: Option<f64>| match lufs {
            Some(lufs) => format!("{name} {}", in_lufs(lufs)),
            None => format!("{name} silent"),
        };
        let master = level("master", self.master.lufs.map(|_| target));
        let roles = self.roles.iter().map(|(role, trace)| {
            let lufs = trace.lufs.map(|lufs| tenths(lufs + self.shift));
            level(role.as_str(), lufs)
        });
        let all: Vec<_> = std::iter::once(master).chain(roles).collect();
        format!("Integrated loudness as exported: {}.", all.join(", "))
    }

    fn over_time(&self, trace: &LoudnessTrace, every: f64) -> Value {
        let step = (round(every / LoudnessTrace::STEP) as usize).max(1);
        let ends = trace.short_term.iter().skip(step - 1).step_by(step);
        let level = |lufs: &f64| match *lufs > SILENT {
            true => number(round(lufs + self.shift)),
            false => Value::Null,
        };
        ends.map(level).collect()
    }

    fn music_under_voice(&self) -> Option<String> {
        let voice = &self.role(SoundRole::Voice)?.momentary;
        let music = &self.role(SoundRole::Music)?.momentary;
        let both = voice.iter().zip(music);
        let both = both.filter(|(voice, music)| **voice > SILENT && **music > SILENT);
        let (voice, music): (Vec<f64>, Vec<f64>) = both.unzip();
        let under = tenths(loudness_of(&voice)? - loudness_of(&music)?);
        let (least, most) = MUSIC_UNDER_VOICE;
        let verdict = if under < least {
            format!(
                "too loud under speech (typical {least} to {most} dB under); duck it or lower its gain"
            )
        } else if under > most {
            format!("likely too quiet to hear (typical {least} to {most} dB under)")
        } else {
            format!("fine (typical {least} to {most} dB under)")
        };
        let place = distance(under, "the voice");
        Some(format!(
            "While someone speaks the music sits {place}: {verdict}."
        ))
    }

    fn effects(&self, project: &Project, sounds: &[RoledSound]) -> Vec<Value> {
        let effects = sounds
            .iter()
            .filter(|sound| sound.role == SoundRole::Effects);
        let mut told: Vec<_> = effects
            .filter_map(|sound| {
                let from = sound.start / project.canvas.fps;
                let to = from + item_of(project, &sound.item)?.duration / project.canvas.fps;
                Some((tenths(from), self.effect(sound, from, to)))
            })
            .collect();
        told.sort_by(|(one, _), (other, _)| one.total_cmp(other));
        told.into_iter().map(|(_, effect)| effect).collect()
    }

    fn effect(&self, sound: &RoledSound, from: f64, to: f64) -> Value {
        let own = self.role(SoundRole::Effects);
        let own = own.map(|trace| readings(trace, from + LoudnessTrace::STEP, to + WINDOW));
        let heard = own.unwrap_or_default().iter().copied();
        let peak = heard.filter(|lufs| *lufs > SILENT).reduce(f64::max);
        let around = |role: SoundRole| {
            let trace = self.role(role)?;
            let level = loudness_of(readings(trace, from - AROUND, to + AROUND))?;
            Some((role, level))
        };
        let around = around(SoundRole::Voice).or_else(|| around(SoundRole::Music));
        let against = peak.zip(around);
        let against = against.map(|(peak, (role, level))| (role, tenths(level - peak)));
        let verdict = match (peak, against) {
            (None, _) => "silent in the mix (muted by its gain or fades)".to_owned(),
            (_, Some((role, under))) => verdict(role, under),
            _ => "plays with nothing else sounding around it; judge it against the film's overall level".to_owned(),
        };
        json!({
            "item": sound.item,
            "label": sound.label,
            "kind": sound.kind.map_or("other", SfxKind::as_str),
            "at": number(tenths(from)),
            "peak": self.as_exported(peak),
            "against": around.map(|(role, _)| role.as_str()),
            "under": against.map_or(Value::Null, |(_, under)| number(under)),
            "verdict": verdict,
        })
    }
}

fn item_of<'a>(project: &'a Project, id: &str) -> Option<&'a Item> {
    let mut items = project.tracks.iter().flat_map(|track| &track.items);
    items.find(|item| item.id == id).map(|item| &**item)
}

fn in_lufs(lufs: f64) -> String {
    let sign = if lufs < 0.0 { "−" } else { "" };
    format!("{sign}{} LUFS", to_fixed(tenths(lufs).abs(), 1))
}

fn distance(under: f64, what: &str) -> String {
    match under >= 0.0 {
        true => format!("{} dB under {what}", to_text(under)),
        false => format!("{} dB over {what}", to_text(-under)),
    }
}

fn verdict(against: SoundRole, under: f64) -> String {
    let (least, most) = match against {
        SoundRole::Voice => EFFECT_UNDER_VOICE,
        _ => EFFECT_UNDER_MUSIC,
    };
    let place = distance(under, &format!("the {}", against.as_str()));
    let typical = format!("typical {least} to {most} dB under");
    let to_middle = round((least + most) / 2.0 - under);
    if under < least {
        format!(
            "{place}: likely too loud for a background effect ({typical}); lower its gain by about {to_middle} dB"
        )
    } else if under > most {
        let more = -to_middle;
        format!(
            "{place}: likely too quiet to notice ({typical}); raise its gain by about {more} dB"
        )
    } else {
        format!("{place}: fine ({typical})")
    }
}

/// The momentary readings whose window ends between two times.
fn readings(trace: &LoudnessTrace, from: f64, to: f64) -> &[f64] {
    let step = LoudnessTrace::STEP;
    let first = ((from / step).ceil() - 1.0).max(0.0) as usize;
    let end = ((to / step).floor().max(0.0) as usize).min(trace.momentary.len());
    trace.momentary.get(first..end).unwrap_or_default()
}

/// The loudness of what is heard, without the parts far quieter than the rest.
fn loudness_of(readings: &[f64]) -> Option<f64> {
    let mean = |readings: &[f64]| {
        let energy: f64 = readings.iter().map(|lufs| pow(10.0, lufs / 10.0)).sum();
        10.0 * (energy / readings.len() as f64).log10()
    };
    let heard = readings.iter().copied().filter(|lufs| *lufs > SILENT);
    let heard: Vec<_> = heard.collect();
    if heard.len() < LEAST_READINGS {
        return None;
    }
    let gate = mean(&heard) - 10.0;
    let kept: Vec<_> = heard.into_iter().filter(|lufs| *lufs > gate).collect();
    (!kept.is_empty()).then(|| mean(&kept))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_effect_is_judged_by_what_sounds_around_it() {
        assert_eq!(
            verdict(SoundRole::Voice, 26.0),
            "26 dB under the voice: fine (typical 22 to 30 dB under)"
        );
        assert_eq!(
            verdict(SoundRole::Voice, -2.0),
            "2 dB over the voice: likely too loud for a background effect (typical 22 to 30 dB under); lower its gain by about 28 dB"
        );
        assert_eq!(
            verdict(SoundRole::Music, 20.5),
            "20.5 dB under the music: likely too quiet to notice (typical 6 to 18 dB under); raise its gain by about 8 dB"
        );
    }

    #[test]
    fn readings_are_those_that_end_in_the_time() {
        let trace = LoudnessTrace {
            momentary: (0..10).map(f64::from).collect(),
            ..LoudnessTrace::default()
        };
        assert_eq!(readings(&trace, 0.2, 0.5), [1.0, 2.0, 3.0, 4.0]);
        assert_eq!(readings(&trace, -1.0, 0.1), [0.0]);
        assert_eq!(readings(&trace, 5.0, 9.0), [0.0; 0]);
    }

    #[test]
    fn quiet_parts_dont_count() {
        let mut readings = vec![-20.0; 10];
        readings.extend([-35.0; 10]);
        assert!((loudness_of(&readings).unwrap() + 20.0).abs() < 1e-9);
        assert_eq!(loudness_of(&[-20.0; 4]), None);
        assert_eq!(loudness_of(&[-80.0; 40]), None);
    }
}
