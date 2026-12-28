use uncut_compat::number::{round, to_text};
use uncut_model::speed::SpeedCurve;
use uncut_model::{
    Frame, Item, ItemType, JsonField, Media, MediaKind, Op, RampEase, SpeedKey, SpeedSpan,
};

use super::desk::{Desk, Spot, try_sentence};
use super::fields::Fields;
use super::{GONE, Plan, Planned, drop_transitions};
use crate::arrange::{Retiming, retime_set, update_item};
use crate::edit::{speed_keys_within, whole_source_frames};
use crate::source::{Stock, known_length, media_of, reversed_range};

/// The speeds the interface offers.
pub const SPEED_PRESETS: [f64; 9] = [0.25, 0.5, 0.75, 1.0, 1.25, 1.5, 2.0, 3.0, 4.0];
pub const SLOWEST: f64 = 0.1;
pub const FASTEST: f64 = 10.0;

const CUTOUT: &str = "effect.cutout";
/// A sum of a ramp may come out this much too high.
const ROUNDING: f64 = 1e-9;

/// An edit of how an item plays, and the length it leaves it with.
#[derive(Clone, Debug, PartialEq)]
pub struct Retime {
    pub plan: Plan,
    pub duration: Frame,
}

/// A ramp for clips of any length.
#[derive(Debug, PartialEq)]
pub struct RampPreset {
    pub id: &'static str,
    pub label: &'static str,
    /// The share of the clip's length, the speed there, and the ease to the next key.
    keys: &'static [(f64, f64, RampEase)],
}

pub const RAMP_PRESETS: [RampPreset; 5] = {
    use RampEase::{In, InOut, Linear, Out};
    [
        RampPreset {
            id: "montage",
            label: "Montage",
            keys: &[
                (0.0, 0.5, InOut),
                (0.25, 3.0, InOut),
                (0.5, 0.5, InOut),
                (0.75, 3.0, InOut),
                (1.0, 0.5, Linear),
            ],
        },
        RampPreset {
            id: "hero",
            label: "Hero",
            keys: &[
                (0.0, 1.5, InOut),
                (0.35, 0.3, Linear),
                (0.65, 0.3, InOut),
                (1.0, 1.5, Linear),
            ],
        },
        RampPreset {
            id: "bullet",
            label: "Bullet",
            keys: &[
                (0.0, 3.0, InOut),
                (0.4, 0.15, Linear),
                (0.6, 0.15, InOut),
                (1.0, 3.0, Linear),
            ],
        },
        RampPreset {
            id: "flashIn",
            label: "Flash in",
            keys: &[(0.0, 5.0, Out), (0.4, 1.0, Linear)],
        },
        RampPreset {
            id: "flashOut",
            label: "Flash out",
            keys: &[(0.0, 1.0, Linear), (0.6, 1.0, In), (1.0, 5.0, Linear)],
        },
    ]
};

impl RampPreset {
    pub fn named(id: &str) -> Option<&'static Self> {
        RAMP_PRESETS.iter().find(|preset| preset.id == id)
    }

    /// The preset that these keys of an item this long are.
    pub fn of(keys: &[SpeedKey], duration: Frame) -> Option<&'static Self> {
        let curve = SpeedCurve::new(keys)?;
        let is_same =
            |preset: &&Self| SpeedCurve::new(&preset.keys(duration)).as_ref() == Some(&curve);
        RAMP_PRESETS.iter().find(is_same)
    }

    pub fn keys(&self, duration: Frame) -> Vec<SpeedKey> {
        let key = |(share, speed, ease): &(f64, f64, RampEase)| SpeedKey {
            ease: (*ease != RampEase::Linear).then_some(*ease),
            ..SpeedKey::new(round(share * duration), *speed)
        };
        self.keys.iter().map(key).collect()
    }
}

/// The speed changes of a clip.
#[derive(Clone, Copy, Debug)]
pub enum Ramp<'a> {
    Preset(&'a str),
    Keys(&'a [SpeedKey]),
    /// Back to normal speed.
    None,
}

/// What an item played before a speed left it with a length of whole frames, which is a little more
/// or less. The next speed starts from this, so that nothing is lost.
fn played_whole(item: &Item) -> Option<Frame> {
    let kept = item.speed_span.as_ref()?;
    let is_true = item.speed == Some(kept.speed) && item.duration == kept.duration;
    is_true.then_some(kept.frames)
}

fn remember_whole(set: Fields, item: &Item, frames: Frame, now: (f64, Frame)) -> Fields {
    let (speed, duration) = now;
    if (duration * speed - frames).abs() > ROUNDING && speed != 1.0 {
        let kept = SpeedSpan::new(frames, speed, duration);
        return set.value("speedSpan", kept.to_value());
    }
    set.when(item.speed_span.is_some(), |set| set.null("speedSpan"))
}

/// "2×", "0.5×".
pub fn speed_label(speed: f64) -> String {
    format!("{}×", to_text(round(speed * 100.0) / 100.0))
}

impl Desk {
    /// Changes the speed of a clip or a sound, which plays the same part of its media in another
    /// time. `keep_pitch`: whether the pitch stays, None as it is.
    pub fn set_speed(&self, item: &str, speed: f64, keep_pitch: Option<bool>) -> Planned<Retime> {
        let spot = self.find(item).ok_or(GONE)?;
        let item = spot.item;
        if !matches!(item.item_type, ItemType::Clip | ItemType::Audio) {
            return Err("Only clips and audio items have a speed.".to_owned());
        }
        let media = self.media_of(item);
        let media = media.filter(|media| media.kind != MediaKind::Image);
        if media.is_none() {
            return Err("A still picture has no speed.".to_owned());
        }
        spot.check_unlocked()?;
        if !(SLOWEST..=FASTEST).contains(&speed) {
            return Err(format!("Pick a speed from {SLOWEST}× to {FASTEST}×."));
        }
        let is_ramped = item.speed_curve().is_some();
        let old = item.speed.unwrap_or(1.0);
        let new = round(speed * 1000.0) / 1000.0;
        if new == old && keep_pitch.is_none() && !is_ramped {
            return Ok(unchanged(item));
        }

        let span = if is_ramped {
            item.source_span()
        } else {
            played_whole(item).unwrap_or(item.duration * old)
        };
        let wanted = span / new;
        let from = item.in_frame.unwrap_or(0.0);
        let stock = Stock::of(self.project(), item);
        let (starts, duration) = stock.fit(from, new, round(wanted).max(1.0));
        let set = Fields::new()
            .when(new == 1.0, |fields| fields.null("speed"))
            .when(new != 1.0, |fields| fields.number("speed", new))
            .number("duration", duration)
            .when(starts != from, |fields| fields.number("in", starts))
            .when(is_ramped, |fields| fields.null("speedKeys"));
        let set = remember_whole(set, item, span, (new, duration));
        let set = match keep_pitch {
            Some(true) => set.null("keepPitch"),
            Some(false) => set.flag("keepPitch", false),
            None => set,
        };
        let summary = match keep_pitch {
            Some(keeps) if new == old && !is_ramped => pitch_summary(keeps).to_owned(),
            _ => format!("Speed {}", speed_label(new)),
        };
        let ratio = if is_ramped {
            duration / item.duration
        } else {
            old / new
        };
        let change = Change {
            duration,
            set,
            ratio,
            why: "at that speed",
        };
        self.retimed(&spot, change, summary)
    }

    /// Whether another speed leaves the pitch of an item as it is.
    pub fn set_keeps_pitch(&self, item: &str, keeps: bool) -> Planned {
        let set = match keeps {
            true => Fields::new().null("keepPitch"),
            false => Fields::new().flag("keepPitch", false),
        };
        self.update(item, set, pitch_summary(keeps).to_owned())
    }

    /// The new length of an item with everything that follows from it. A transition on the main
    /// track that no longer fits goes.
    fn retimed(&self, spot: &Spot, change: Change, summary: String) -> Planned<Retime> {
        let item = spot.item;
        let to = Retiming {
            duration: change.duration,
            ratio: change.ratio,
            fps: self.fps(),
        };
        let set = retime_set(item, change.set.into_object(), to);
        let ops = vec![update_item(&item.id, set)];
        let answer = |ops| Retime {
            plan: Plan::new(ops, summary),
            duration: change.duration,
        };
        let Err(problem) = try_sentence(self.project(), &ops) else {
            return Ok(answer(ops));
        };
        if spot.is_main() {
            let around = [Some(item), spot.next()].into_iter().flatten();
            let mut without = drop_transitions(around.map(|item| &**item));
            without.extend(ops);
            try_sentence(self.project(), &without)?;
            return Ok(answer(without));
        }
        let is_in_the_way = problem.contains("overlaps");
        if is_in_the_way && item.item_type == ItemType::Audio {
            return self.draft(&ops).map(|_| answer(ops));
        }
        if is_in_the_way {
            return Err(format!(
                "There's no room on this track for it {}: move the next item first.",
                change.why
            ));
        }
        Err(problem)
    }

    /// Gives a clip a speed ramp or takes it away. It plays the same part of its media, so its
    /// length becomes what the ramp takes for that.
    pub fn set_ramp(&self, item: &str, ramp: Ramp) -> Planned<Retime> {
        let spot = self.editable(item)?;
        let item = spot.item;
        if matches!(ramp, Ramp::None) {
            return if item.speed_curve().is_some() {
                self.set_speed(&item.id, 1.0, None)
            } else {
                Ok(unchanged(item))
            };
        }
        if let Some(problem) = self.ramp_problem(item) {
            return Err(problem.to_owned());
        }
        let length = self.media_of(item).and_then(known_length);
        let length = length.unwrap_or(f64::INFINITY);
        let room = length - item.in_frame.unwrap_or(0.0);
        let span = item.source_span();
        let (duration, keys, label) = match ramp {
            Ramp::Preset(id) => {
                let preset = RampPreset::named(id).ok_or_else(|| no_ramp(id))?;
                let duration = preset_length(preset, span, room);
                (duration, preset.keys(duration), preset.label)
            }
            Ramp::Keys(keys) => {
                check_keys(keys)?;
                let duration = f64::max(1.0, round(local_frame(keys, span)));
                let duration = within_room(duration, room, |_| keys.to_vec());
                (duration, speed_keys_within(keys.to_vec(), duration), "")
            }
            Ramp::None => return Ok(unchanged(item)),
        };
        let change = Change {
            duration,
            set: Fields::new()
                .null("speed")
                .value("speedKeys", keys.to_value()),
            ratio: duration / item.duration,
            why: "with that ramp",
        };
        let summary = format!("Speed ramp {label}").trim_end().to_owned();
        self.retimed(&spot, change, summary)
    }

    /// Plays a clip backwards, or forwards again: the same part of its media the other way.
    pub fn set_reverse(&self, item: &str, reverse: bool) -> Planned<Retime> {
        let spot = self.editable(item)?;
        let item = spot.item;
        if (item.reverse == Some(true)) == reverse {
            return Ok(unchanged(item));
        }
        if let Some(problem) = self.reverse_problem(item) {
            return Err(problem.to_owned());
        }
        let length = self.media_of(item).and_then(known_length);
        let length = length.unwrap_or(0.0);
        let from_end = length - item.in_frame.unwrap_or(0.0) - item.source_span();
        let from = f64::max(0.0, (from_end + ROUNDING).floor());
        let set = Fields::new()
            .when(reverse, |fields| fields.flag("reverse", true))
            .when(!reverse, |fields| fields.null("reverse"))
            .number("in", from);
        let ops: Vec<Op> = vec![set.update(&item.id)];
        try_sentence(self.project(), &ops)?;
        let summary = if reverse { "Reverse" } else { "Play forwards" };
        Ok(Retime {
            plan: Plan::new(ops, summary),
            duration: item.duration,
        })
    }

    /// Why a clip can't play backwards.
    pub fn reverse_problem(&self, item: &Item) -> Option<&'static str> {
        if item.item_type != ItemType::Clip {
            return Some("Only clips play backwards.");
        }
        let Some(media) = self.video_of(item) else {
            return Some("Only video clips play backwards.");
        };
        if known_length(media).is_none() {
            return Some("Uncut doesn't know this video's length yet, so it can't reverse it.");
        }
        if is_looped_or_held(item) {
            return Some(
                "A looped or held clip can't play backwards: turn Loop and Hold off first.",
            );
        }
        let mut effects = item.effects.iter().flatten();
        if effects.any(|entry| entry.module == CUTOUT && entry.bypass != Some(true)) {
            return Some(
                "A clip with its background removed can't play backwards: remove Remove background first.",
            );
        }
        None
    }

    /// Why a clip can't have a speed ramp.
    pub fn ramp_problem(&self, item: &Item) -> Option<&'static str> {
        if item.item_type != ItemType::Clip || self.video_of(item).is_none() {
            return Some("Speed ramps are for video clips.");
        }
        if is_looped_or_held(item) {
            return Some(
                "A looped or held clip can't take a speed ramp: turn Loop and Hold off first.",
            );
        }
        None
    }

    fn video_of(&self, item: &Item) -> Option<&Media> {
        let media = media_of(self.project(), item)?;
        (media.kind == MediaKind::Video).then_some(media)
    }

    /// The frame of an item at which its media, or a reversed clip's copy of it, is at `seconds`.
    /// Loops and holds aside.
    pub fn local_at_seconds(&self, spot: &Spot, seconds: f64) -> Frame {
        let range = reversed_range(self.project(), spot.track, spot.index);
        let length = self.media_of(spot.item).and_then(known_length);
        let from_end = range.map_or(0.0, |range| range.to - length.unwrap_or(0.0));
        let frames = seconds * self.fps() - from_end;
        let played = frames - spot.item.in_frame.unwrap_or(0.0);
        spot.item.local_frame(played)
    }
}

/// How the length of an item changes.
struct Change {
    duration: Frame,
    set: Fields,
    /// What its keys and animations are scaled by.
    ratio: f64,
    /// Ends the sentence that says there is no room.
    why: &'static str,
}

fn unchanged(item: &Item) -> Retime {
    Retime {
        plan: Plan::default(),
        duration: item.duration,
    }
}

fn pitch_summary(keeps: bool) -> &'static str {
    if keeps {
        "Keep pitch"
    } else {
        "Pitch follows speed"
    }
}

fn is_looped_or_held(item: &Item) -> bool {
    item.loops == Some(true) || item.hold == Some(true)
}

/// Whole media frames that an item plays in its first `local` frames: how far its in point goes
/// when they are cut off.
pub fn taken_in(item: &Item, local: Frame) -> Frame {
    whole_source_frames(item, local)
}

/// The keys of a ramp for the part of an item that starts at one of its frames.
pub fn ramp_part(keys: &[SpeedKey], from: Frame, duration: Frame) -> Vec<SpeedKey> {
    let moved = keys.iter().map(|key| SpeedKey {
        frame: key.frame - from,
        ..key.clone()
    });
    speed_keys_within(moved.collect(), duration)
}

fn no_ramp(id: &str) -> String {
    let known: Vec<_> = RAMP_PRESETS.iter().map(|preset| preset.id).collect();
    format!(
        "There's no ramp called \"{id}\": pick {}.",
        known.join(", ")
    )
}

/// What is wrong with the keys of a ramp that can't be used.
pub(super) fn bad_keys() -> String {
    format!(
        "Each key needs a whole frame, a speed from {SLOWEST}× to {FASTEST}× and an ease of linear, in, out, inOut (or none)."
    )
}

fn check_keys(keys: &[SpeedKey]) -> Result<(), String> {
    let is_good = |key: &SpeedKey| {
        key.frame.is_finite()
            && key.frame.fract() == 0.0
            && (SLOWEST..=FASTEST).contains(&key.speed)
    };
    if keys.is_empty() || !keys.iter().all(is_good) {
        return Err(bad_keys());
    }
    Ok(())
}

fn source_frames(keys: &[SpeedKey], local: Frame) -> Frame {
    SpeedCurve::new(keys).map_or(local, |curve| curve.source_frames(local))
}

fn local_frame(keys: &[SpeedKey], played: Frame) -> Frame {
    SpeedCurve::new(keys).map_or(played, |curve| curve.local_frame(played))
}

/// The length at which a preset over all of it plays `span` media frames, and no more than `room`.
fn preset_length(preset: &RampPreset, span: Frame, room: Frame) -> Frame {
    let mut duration = f64::max(1.0, round(span));
    for _ in 0..4 {
        let played = source_frames(&preset.keys(duration), duration);
        duration = f64::max(1.0, round(duration * span / f64::max(ROUNDING, played)));
    }
    within_room(duration, room, |duration| preset.keys(duration))
}

fn within_room(mut duration: Frame, room: Frame, keys: impl Fn(Frame) -> Vec<SpeedKey>) -> Frame {
    while duration > 1.0 && source_frames(&keys(duration), duration) > room {
        duration -= 1.0;
    }
    duration
}
