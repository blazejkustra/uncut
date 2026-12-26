//! How fast an item plays. It keeps playing the same stretch of its media, so its length changes.

use serde_json::Value as Json;
use uncut_core::arrange::retime_set;
use uncut_model::{Item, ItemType, JsonField as _, Object, RampEase, SpeedKey};

use super::super::board::{Board, Clip};
use super::item::{one, set_item, single};
use super::{Plan, Planned, drop_transition, placed};
use crate::number;

pub const SPEEDS: [f64; 9] = [0.25, 0.5, 0.75, 1.0, 1.25, 1.5, 2.0, 3.0, 4.0];
const RANGE: (f64, f64) = (0.1, 10.0);

pub struct Ramp {
    pub name: &'static str,
    /// Where along the clip, how fast, and how it goes on from there.
    pub keys: &'static [(f64, f64, RampEase)],
}

use RampEase::{In, InOut, Linear, Out};

pub static RAMPS: [Ramp; 5] = [
    Ramp {
        name: "Montage",
        keys: &[
            (0.0, 0.5, InOut),
            (0.25, 3.0, InOut),
            (0.5, 0.5, InOut),
            (0.75, 3.0, InOut),
            (1.0, 0.5, Linear),
        ],
    },
    Ramp {
        name: "Hero",
        keys: &[
            (0.0, 1.5, InOut),
            (0.35, 0.3, Linear),
            (0.65, 0.3, InOut),
            (1.0, 1.5, Linear),
        ],
    },
    Ramp {
        name: "Bullet",
        keys: &[
            (0.0, 3.0, InOut),
            (0.4, 0.15, Linear),
            (0.6, 0.15, InOut),
            (1.0, 3.0, Linear),
        ],
    },
    Ramp {
        name: "Flash in",
        keys: &[(0.0, 5.0, Out), (0.4, 1.0, Linear)],
    },
    Ramp {
        name: "Flash out",
        keys: &[(0.0, 1.0, Linear), (0.6, 1.0, In), (1.0, 5.0, Linear)],
    },
];

impl Ramp {
    fn over(&self, length: f64) -> Vec<SpeedKey> {
        let keys = self.keys.iter().map(|(at, speed, ease)| {
            let mut key = SpeedKey::new((at * length).round(), *speed);
            key.ease = Some(*ease).filter(|it| *it != RampEase::Linear);
            key
        });
        keys.collect()
    }
}

/// The ramp whose keys an item has.
pub fn ramp_of(item: &Item) -> Option<&'static Ramp> {
    let keys = item.speed_keys.as_ref()?;
    RAMPS.iter().find(|ramp| ramp.over(item.duration) == *keys)
}

pub fn is_ramped(item: &Item) -> bool {
    item.speed_curve().is_some()
}

fn timed<'a>(board: &'a Board, id: &str) -> Result<&'a Clip, String> {
    let clip = board.at(placed(board, id)?);
    match clip.item.item_type {
        ItemType::Clip | ItemType::Audio if clip.is_timed() => Ok(clip),
        ItemType::Clip => Err("A still picture has no speed.".into()),
        _ => Err("Only clips and sounds have a speed.".into()),
    }
}

/// Frames of the media from the item's first one on.
fn media_left(clip: &Clip) -> f64 {
    let is_endless = clip.item.loops == Some(true) || clip.item.hold == Some(true);
    match clip.media_frames().filter(|_| !is_endless) {
        Some(frames) => frames - clip.source_in,
        None => f64::MAX,
    }
}

/// Transitions beside the clip that are longer than half of it go, as the cut stays.
fn too_long(board: &Board, clip: &Clip, length: f64) -> Result<Vec<uncut_model::Op>, String> {
    let at = placed(board, clip.id())?;
    let next = board.lanes[at.lane].clips.get(at.clip + 1);
    let is_long = |clip: &&Clip| {
        let transition = clip.item.transition_in.as_ref();
        transition.is_some_and(|it| it.duration > length)
    };
    let both = [Some(clip), next].into_iter().flatten();
    Ok(both.filter(is_long).filter_map(drop_transition).collect())
}

fn retimed(
    board: &Board,
    clip: &Clip,
    length: f64,
    fields: Object,
    ratio: f64,
    summary: String,
) -> Planned {
    let at = placed(board, clip.id())?;
    let lane = &board.lanes[at.lane];
    if !lane.is_main() && !lane.is_free(clip.start, length, &[clip.id()]) {
        let name = &lane.track.name;
        return Err(format!(
            "There is no room on {name} at that speed. Move the next item first."
        ));
    }
    let set = retime_set(&clip.item, length, fields, ratio);
    let changed = set_item(board, clip.id(), set, summary)?;
    let mut ops = too_long(board, clip, length)?;
    ops.extend(changed.ops);
    Ok(Plan { ops, ..changed })
}

pub fn set_speed(board: &Board, id: &str, speed: f64) -> Planned {
    let clip = timed(board, id)?;
    let next = (speed.clamp(RANGE.0, RANGE.1) * 1000.0).round() / 1000.0;
    let old = clip.speed();
    let ramped = is_ramped(&clip.item);
    let wanted = match ramped {
        true => clip.item.source_span() / next,
        false => clip.duration * old / next,
    };
    let mut length = wanted.round().max(1.0);
    let left = media_left(clip);
    if length * next > left {
        length = (left / next).floor().max(1.0);
    }
    let own = Some(next).filter(|it| *it != 1.0);
    let mut fields = one("speed", own.map_or(Json::Null, |it| it.to_value()));
    if ramped {
        fields.extend(one("speedKeys", Json::Null));
    }
    let ratio = match ramped {
        true => length / clip.duration,
        false => old / next,
    };
    let summary = format!("Speed {}", number::speed(next));
    if next == old && !ramped {
        return Ok(Plan::default());
    }
    retimed(board, clip, length, fields, ratio, summary)
}

fn played(keys: &[SpeedKey], length: f64) -> f64 {
    let curve = uncut_model::speed::SpeedCurve::new(keys);
    curve.map_or(length, |curve| curve.source_frames(length))
}

/// The length at which the ramp plays as much of the media as the clip does now.
fn ramp_length(ramp: &Ramp, span: f64, left: f64) -> f64 {
    let mut length = span.round().max(1.0);
    for _ in 0..4 {
        let plays = played(&ramp.over(length), length).max(1e-9);
        length = (length * span / plays).round().max(1.0);
    }
    while length > 1.0 && played(&ramp.over(length), length) > left {
        length -= 1.0;
    }
    length
}

fn can_ramp(clip: &Clip) -> Result<(), String> {
    if clip.item.item_type != ItemType::Clip {
        return Err("Only clips have a speed ramp.".into());
    }
    match clip.item.loops {
        Some(true) => Err("Turn off the loop first.".into()),
        _ => Ok(()),
    }
}

/// None goes back to one speed.
pub fn set_ramp(board: &Board, id: &str, ramp: Option<&Ramp>) -> Planned {
    let clip = timed(board, id)?;
    let Some(ramp) = ramp else {
        return match is_ramped(&clip.item) {
            true => set_speed(board, id, 1.0),
            false => Ok(Plan::default()),
        };
    };
    can_ramp(clip)?;
    let length = ramp_length(ramp, clip.item.source_span(), media_left(clip));
    let summary = format!("Speed ramp {}", ramp.name);
    set_curve(board, clip, ramp.over(length), length, summary)
}

/// Keys of its own.
pub(super) fn set_speed_keys(board: &Board, id: &str, keys: Vec<SpeedKey>) -> Planned {
    let clip = timed(board, id)?;
    can_ramp(clip)?;
    let Some(curve) = uncut_model::speed::SpeedCurve::new(&keys) else {
        return set_speed(board, id, 1.0);
    };
    let mut length = curve.local_frame(clip.item.source_span()).round().max(1.0);
    while length > 1.0 && curve.source_frames(length) > media_left(clip) {
        length -= 1.0;
    }
    set_curve(board, clip, keys, length, "Speed ramp".to_string())
}

fn set_curve(
    board: &Board,
    clip: &Clip,
    keys: Vec<SpeedKey>,
    length: f64,
    summary: String,
) -> Planned {
    let mut fields = one("speed", Json::Null);
    fields.extend(one("speedKeys", keys.to_value()));
    let ratio = length / clip.duration;
    retimed(board, clip, length, fields, ratio, summary)
}

pub fn set_reverse(board: &Board, id: &str, is_reversed: bool) -> Planned {
    let clip = timed(board, id)?;
    let Some(frames) = clip
        .media_frames()
        .filter(|_| clip.item.item_type == ItemType::Clip)
    else {
        return Err("Only videos play backwards.".into());
    };
    let span = clip.item.source_span();
    let first = (frames - clip.source_in - span + 1e-9).floor().max(0.0);
    let mut set = one(
        "reverse",
        if is_reversed { true.into() } else { Json::Null },
    );
    set.extend(one("in", first.to_value()));
    let summary = if is_reversed {
        "Play backwards"
    } else {
        "Play forwards"
    };
    Ok(single(
        uncut_model::UpdateItem::new(id.to_string(), set),
        summary,
    ))
}

pub fn set_keeps_pitch(board: &Board, id: &str, keeps: bool) -> Planned {
    timed(board, id)?;
    let value = if keeps { Json::Null } else { false.into() };
    set_item(board, id, one("keepPitch", value), "Pitch at another speed")
}

#[cfg(test)]
mod tests {
    use super::super::super::board::tests::sample;
    use super::super::tests::sent;
    use super::*;

    fn a_video(board: &Board) -> &Clip {
        let mut clips = board.lanes[board.main().unwrap()].clips.iter();
        clips.find(|clip| clip.media_frames().is_some()).unwrap()
    }

    #[test]
    fn twice_as_fast_is_half_as_long() {
        let board = sample();
        let clip = a_video(&board);
        let plan = set_speed(&board, clip.id(), 2.0).unwrap();
        let set = &sent(&plan)[0]["set"];
        assert_eq!(set["speed"], 2);
        assert_eq!(
            set["duration"].as_f64(),
            Some((clip.duration / 2.0).round())
        );
    }

    #[test]
    fn a_ramp_plays_the_same_stretch_of_the_media() {
        let board = sample();
        let clip = a_video(&board);
        let span = clip.item.source_span();
        for ramp in &RAMPS {
            let plan = set_ramp(&board, clip.id(), Some(ramp)).unwrap();
            let after = plan.preview(&board);
            let item = &after.clip(clip.id()).unwrap().item;
            let plays = item.source_span();
            assert!(
                (plays - span).abs() < 6.0,
                "{}: {plays} for {span}",
                ramp.name
            );
            assert_eq!(ramp_of(item).map(|it| it.name), Some(ramp.name));
        }
    }

    #[test]
    fn backwards_twice_is_where_it_was() {
        let board = sample();
        let clip = a_video(&board);
        let back = set_reverse(&board, clip.id(), true)
            .unwrap()
            .preview(&board);
        let again = set_reverse(&back, clip.id(), false).unwrap().preview(&back);
        let after = again.clip(clip.id()).unwrap();
        assert!((after.source_in - clip.source_in).abs() <= 1.0);
        assert_eq!(after.item.reverse, None);
    }
}
