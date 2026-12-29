//! A linked item goes along when the other one plays its media another way: backwards, on a ramp,
//! in a loop or held.

use serde_json::Value;
use uncut_compat::json;
use uncut_compat::number::round;
use uncut_model::{Frame, Item, ItemType, JsonField, Media, MediaKind, Object, SpeedKey};

use super::retime::{Retiming, retime_set};
use super::round::{has_same_ramp, in_frame, is_ramped, speed_of};
use crate::edit::speed_keys_within;
use crate::source::known_length;

const SPEEDS: (f64, f64) = (0.1, 10.0);
/// Speeds this near to each other count as one.
const NEAR: f64 = 0.005;
const ROUNDING: f64 = 1e-9;
/// A ramp keeps the slowest speeds that there are, so that once can be too little.
const SLOWDOWNS: usize = 10;

/// The way an item plays its media.
struct Play<'a> {
    item: &'a Item,
    /// The length of the media, for one that plays backwards.
    backwards: Option<Frame>,
}

impl<'a> Play<'a> {
    fn new(item: &'a Item, length: Option<Frame>) -> Self {
        Self {
            item,
            backwards: length.filter(|_| item.is_reversed()),
        }
    }

    /// The place in the media, between two of its frames, at a place of the item's own time.
    fn media_at(&self, local: Frame) -> Frame {
        let played = in_frame(self.item) + self.item.source_frames(local);
        self.backwards.map_or(played, |length| length - played)
    }

    fn local_at(&self, media: Frame) -> Frame {
        let played = self.backwards.map_or(media, |length| length - media);
        self.item.local_frame(played - in_frame(self.item))
    }
}

/// An item that was changed: before and now, and how long its media is.
pub struct Leader<'a> {
    pub before: &'a Item,
    pub now: &'a Item,
    pub length: Option<Frame>,
    /// Where it starts now.
    pub start: Frame,
    pub fps: f64,
}

/// How an item that follows plays, and where it starts.
pub struct Paced {
    pub start: Frame,
    pub set: Object,
}

/// Whether an item plays the same media another way than before.
pub fn is_paced(before: &Item, now: &Item) -> bool {
    let is_ramp_changed = !has_same_ramp(before, now) && ramp_cut(before, now).is_none();
    now.id == before.id
        && now.media == before.media
        && (is_ramp_changed
            || now.is_reversed() != before.is_reversed()
            || (now.loops == Some(true)) != (before.loops == Some(true))
            || (now.hold == Some(true)) != (before.hold == Some(true)))
}

/// How many frames of a ramped item went off its start to make this piece of it.
pub fn ramp_cut(item: &Item, piece: &Item) -> Option<Frame> {
    let keys = item.speed_keys.as_deref().filter(|keys| !keys.is_empty())?;
    let left = piece.speed_keys.as_deref()?;
    let first = left.first()?;
    let near = item.local_frame(in_frame(piece) - in_frame(item));
    let cuts = keys.iter().map(|key| key.frame - first.frame);
    let fits = |cut: &Frame| speed_keys_within(shifted(keys, *cut), piece.duration) == left;
    let away = |cut: &Frame| (cut - near).abs();
    cuts.filter(fits)
        .min_by(|one, other| away(one).total_cmp(&away(other)))
}

fn shifted(keys: &[SpeedKey], by: Frame) -> Vec<SpeedKey> {
    let shift = |key: &SpeedKey| SpeedKey {
        frame: key.frame - by,
        ..key.clone()
    };
    keys.iter().map(shift).collect()
}

impl Leader<'_> {
    /// `mate` starts `offset` frames after the leader and shows what it shows, or the same moments
    /// of another recording. None for one that has no time of its own to play.
    pub fn followed_by(&self, mate: &Item, media: &Media, offset: Frame) -> Option<Paced> {
        let is_played = matches!(mate.item_type, ItemType::Clip | ItemType::Audio);
        let length = known_length(media);
        if !is_played || media.kind == MediaKind::Image {
            return None;
        }
        if self.now.is_reversed() && (length.is_none() || self.length.is_none()) {
            return None;
        }
        let (before, now) = (
            Play::new(self.before, self.length),
            Play::new(self.now, self.length),
        );
        let end = offset + mate.duration;
        let rate = self.rate_of(mate, offset);
        let own = Play::new(mate, length);
        let edges = [offset, end].map(|edge| {
            let shared = edge.clamp(0.0, self.before.duration);
            let beyond = own.media_at(edge - offset) - own.media_at(shared - offset);
            before.media_at(shared) + beyond / rate
        });
        let moment = own.media_at(0.0);
        let matching = |local: Frame| moment + rate * (now.media_at(local) - edges[0]);

        let is_turned = self.now.is_reversed() != self.before.is_reversed();
        let shares = [offset == 0.0, end == self.before.duration];
        let (first, last) = if is_turned { (1, 0) } else { (0, 1) };
        let mut from = match shares[first] {
            true => 0.0,
            false => round(now.local_at(edges[first])),
        };
        let to = match shares[last] {
            true => self.now.duration,
            false => round(now.local_at(edges[last])),
        };
        if offset < self.before.duration {
            from = from.min(self.now.duration - 1.0);
        }
        from = from.max(-self.start);

        let mut part = self.part_of(mate, rate);
        for _ in 0..2 {
            part.speed_keys = self.keys_from(from, rate);
            let place = matching(from);
            let place = match length.filter(|_| self.now.is_reversed()) {
                Some(length) => length - place,
                None => place,
            };
            let missing = -round(place);
            part.in_frame = Some(f64::max(0.0, -missing));
            if missing <= 0.0 {
                break;
            }
            from += part.local_frame(missing).ceil();
        }
        part.duration = f64::max(1.0, to - from);
        let ratio = part.duration / mate.duration;
        fit(&mut part, length);
        let to = Retiming {
            duration: part.duration,
            ratio,
            fps: self.fps,
        };
        Some(Paced {
            start: self.start + from,
            set: retime_set(mate, fields_of(&part), to),
        })
    }

    /// How fast the mate plays beside the leader.
    fn rate_of(&self, mate: &Item, offset: Frame) -> f64 {
        let leader = self.before;
        let from = offset.max(0.0);
        let to = leader.duration.min(offset + mate.duration);
        let played = |item: &Item, start: Frame| {
            item.source_frames(to - start) - item.source_frames(from - start)
        };
        let rate = if from < to && (is_ramped(mate) || is_ramped(leader)) {
            played(mate, offset) / played(leader, 0.0)
        } else {
            speed_of(mate) / speed_of(leader)
        };
        if (rate - 1.0).abs() < NEAR { 1.0 } else { rate }
    }

    fn part_of(&self, mate: &Item, rate: f64) -> Item {
        let speed = round(speed_of(self.now) * rate * 1000.0) / 1000.0;
        Item {
            speed: Some(speed).filter(|speed| *speed != 1.0 && !is_ramped(self.now)),
            keep_pitch: self.now.keep_pitch.filter(|keeps| !keeps),
            reverse: self.now.reverse.filter(|is_on| *is_on),
            loops: self.now.loops.filter(|is_on| *is_on),
            hold: self.now.hold.filter(|is_on| *is_on),
            ..mate.clone()
        }
    }

    fn keys_from(&self, from: Frame, rate: f64) -> Option<Vec<SpeedKey>> {
        let keys = self.now.speed_keys.as_deref();
        let keys = shifted(keys.filter(|keys| !keys.is_empty())?, from);
        let paced = keys.into_iter().map(|key| SpeedKey {
            speed: (key.speed * rate).clamp(SPEEDS.0, SPEEDS.1),
            ..key
        });
        Some(paced.collect())
    }
}

/// Ends an item with its media, unless it goes on in a loop or in silence, and its ramp with it.
fn fit(part: &mut Item, length: Option<Frame>) {
    let goes_on = part.loops == Some(true) || part.is_held();
    let length = length.filter(|_| !goes_on);
    let from = in_frame(part);
    let is_past =
        |part: &Item| length.is_some_and(|length| from + part.source_span() > length + ROUNDING);
    if let Some(length) = length.filter(|_| is_past(part)) {
        part.duration = f64::max(1.0, part.local_frame(length - from).ceil());
        while part.duration > 1.0 && is_past(part) {
            part.duration -= 1.0;
        }
    }
    let keys = part.speed_keys.take();
    part.speed_keys = keys.map(|keys| speed_keys_within(keys, part.duration));
    let Some(length) = length.filter(|_| is_past(part)) else {
        return;
    };
    part.in_frame = Some(f64::max(0.0, (length - part.source_span()).floor()));
    for _ in 0..SLOWDOWNS {
        if part.source_span() <= length {
            break;
        }
        slow_down(part, length / part.source_span());
    }
}

/// For a file that is too short for a single frame at that speed.
fn slow_down(part: &mut Item, times: f64) {
    let slower = |speed: f64| ((speed * times * 1000.0).floor() / 1000.0).max(SPEEDS.0);
    part.speed = part.speed.map(slower);
    for key in part.speed_keys.iter_mut().flatten() {
        key.speed = slower(key.speed);
    }
}

fn or_null(field: Option<impl JsonField>) -> Value {
    field.map_or(Value::Null, |field| field.to_value())
}

fn fields_of(part: &Item) -> Object {
    let mut fields = Object::new();
    let mut put = |key: &str, value| {
        fields.insert(key.to_owned(), value);
    };
    put("in", json::number(in_frame(part)));
    put("speed", or_null(part.speed));
    put("speedKeys", or_null(part.speed_keys.clone()));
    put("keepPitch", or_null(part.keep_pitch));
    put("reverse", or_null(part.reverse));
    put("loop", or_null(part.loops));
    put("hold", or_null(part.hold));
    fields
}
