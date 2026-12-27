use std::collections::HashSet;
use std::sync::Arc;

use proptest::prelude::*;
use proptest::sample::select;
use serde_json::{Value, json};
use uncut_model::timeline::timeline_problems;
use uncut_model::{
    Edge, Frame, Item, ItemType, JsonField as _, Op, Project, SlipItem, SplitItem, TrimItem,
};

use super::with_links;
use crate::edit::apply_unchecked;
use crate::plan::{Desk, Plan, Ramp, Spot};
use crate::source::known_length;

const RATES: [f64; 5] = [23.976, 25.0, 29.97, 30.0, 59.94];

/// A clip of a take with its sound: the length of the media, and the part that plays. The sound can
/// start and end apart from the picture, and its file can be a bit longer or shorter.
#[derive(Clone, Debug)]
struct Shot {
    length: u32,
    from: u32,
    duration: u32,
    speed: f64,
    lead: i32,
    tail: i32,
    extra: i32,
}

impl Shot {
    fn plain(length: u32, from: u32, duration: u32, speed: f64) -> Self {
        Self {
            length,
            from,
            duration,
            speed,
            lead: 0,
            tail: 0,
            extra: 0,
        }
    }

    fn with_sound(self, (lead, tail, extra): (i32, i32, i32)) -> Self {
        Self {
            lead,
            tail,
            extra,
            ..self
        }
    }

    /// The in point, the start and the length of its sound, when it fits its file.
    fn sound(&self, start: u32) -> Option<(f64, f64, f64)> {
        let from = f64::from(self.from) + (f64::from(self.lead) * self.speed).round();
        let duration = f64::from(self.duration) - f64::from(self.lead) + f64::from(self.tail);
        let start = f64::from(start) + f64::from(self.lead);
        let room = f64::from(self.sound_length()) - from;
        let duration = duration.min((room / self.speed).floor());
        (from >= 0.0 && start >= 0.0 && duration >= 1.0).then_some((from, start, duration))
    }

    fn sound_length(&self) -> i32 {
        (self.length as i32 + self.extra).max(1)
    }
}

fn shot() -> impl Strategy<Value = Shot> {
    let speeds = prop_oneof![
        3 => Just(1.0),
        1 => select(vec![0.1, 0.12, 0.25, 0.3]),
        1 => (100_u32..=4000).prop_map(|speed| f64::from(speed) / 1000.0),
    ];
    let sound = prop_oneof![
        2 => Just((0, 0, 0)),
        1 => (-20..20_i32, -20..20_i32, -3..4_i32),
        1 => (Just(0), Just(0), -3..4_i32),
    ];
    let picture = (2_u32..2000, 0.0..1.0_f64, 0.0..=1.0_f64, speeds).prop_map(
        |(length, from, part, speed)| {
            let from = (f64::from(length - 1) * from * part.round()).floor();
            let room = ((f64::from(length) - from) / speed).floor();
            let duration = if part > 0.7 {
                room
            } else {
                (room * part).floor()
            };
            let speed = if room < 1.0 { 1.0 } else { speed };
            Shot::plain(length, from as u32, (duration as u32).max(1), speed)
        },
    );
    (picture, sound).prop_map(|(picture, sound)| picture.with_sound(sound))
}

/// Clips on the main track with their sounds on one track.
fn film(shots: &[Shot], fps: f64) -> Arc<Project> {
    film_on(shots, fps, &["audio"])
}

fn film_on(shots: &[Shot], fps: f64, tracks: &[&str]) -> Arc<Project> {
    let numbered = || shots.iter().enumerate();
    let media = numbered().flat_map(|(index, shot)| {
        let files = [
            ("m", f64::from(shot.length)),
            ("s", f64::from(shot.sound_length())),
        ];
        files.map(|(name, frames)| {
            json!({ "id": format!("{name}{index}"), "kind": "video",
                    "name": format!("{name}{index}.mp4"), "path": format!("{name}{index}.mp4"),
                    "probe": { "frames": frames, "fps": fps, "hasAudio": true } })
        })
    });
    let media: Vec<_> = media.collect();
    let part = |index: usize, shot: &Shot| {
        let mut part = json!({ "media": format!("m{index}"), "in": shot.from,
                               "duration": shot.duration, "link": format!("link-{index}") });
        if shot.speed != 1.0 {
            part["speed"] = json!(shot.speed);
        }
        part
    };
    let mut start = 0;
    let (mut clips, mut sounds) = (Vec::new(), Vec::new());
    for (index, shot) in numbered() {
        let mut clip = part(index, shot);
        let mut sound = clip.clone();
        clip["id"] = json!(format!("clip-{index}"));
        clip["type"] = json!("clip");
        sound["id"] = json!(format!("sound-{index}"));
        sound["type"] = json!("audio");
        if let Some((from, at, duration)) = shot.sound(start) {
            sound["media"] = json!(format!("s{index}"));
            sound["in"] = json!(from);
            sound["start"] = json!(at);
            sound["duration"] = json!(duration);
        }
        start += shot.duration;
        clips.push(clip);
        sounds.push(sound);
    }
    let mut lanes = vec![
        json!({ "id": "main", "kind": "video", "role": "main", "name": "Main", "items": clips }),
    ];
    for (lane, id) in tracks.iter().enumerate() {
        let items: Vec<_> = sounds.iter().skip(lane).step_by(tracks.len()).collect();
        lanes.push(json!({ "id": id, "kind": "audio", "name": "Audio", "items": items }));
    }
    project(json!(media), json!(lanes), fps)
}

fn project(media: Value, tracks: Value, fps: f64) -> Arc<Project> {
    let project = json!({
        "format": "uncut/0", "name": "Film",
        "canvas": { "width": 1920, "height": 1080, "fps": fps },
        "media": media, "tracks": tracks,
    });
    Arc::new(Project::from_value(project).unwrap())
}

/// As the session makes an edit: the ops, and what follows from them.
fn made(project: &Arc<Project>, ops: &[Op]) -> Result<Arc<Project>, String> {
    let ops = with_links(project, ops)?;
    let after = apply_unchecked(project, &ops).map_err(|error| error.message)?;
    match timeline_problems(&after).first() {
        Some(problem) => Err(problem.message.clone()),
        None => Ok(after),
    }
}

fn is_allowed(project: &Arc<Project>, ops: &[Op]) -> bool {
    super::try_ops(project, ops).is_ok()
}

fn span(desk: &Desk, id: &str) -> (Frame, Frame) {
    let spot = desk.find(id).unwrap();
    (spot.start, spot.end())
}

/// Every pair that is still linked shows the same moment as before, and where its picture and its
/// sound began or ended together they do to a frame. A sound may end where its file does.
fn check_pairs(before: &Arc<Project>, after: &Arc<Project>) -> Result<(), TestCaseError> {
    let before = Desk::new(Arc::clone(before));
    let desk = Desk::new(Arc::clone(after));
    for spot in desk.spots().filter(|spot| spot.is_main()) {
        for mate in desk.mates(&spot.item.id) {
            let id = &spot.item.id;
            prop_assert_eq!(spot.item.speed, mate.item.speed);
            let (was, was_mate) = match (before.find(id), before.find(&mate.item.id)) {
                (Some(was), Some(was_mate)) => (was, was_mate),
                _ => continue,
            };
            let is_a_frame = mate.item.duration == 1.0;
            let was_apart = apart(&before, &was, &was_mate);
            for (was, now) in was_apart.iter().zip(apart(&desk, &spot, &mate)) {
                prop_assert!(
                    is_a_frame || (now - was).abs() <= 1.5,
                    "{id} drifts from {was} to {now}"
                );
            }
            let is_early = in_of(mate.item) <= f64::from(u8::from(mate.item.is_reversed()));
            let mut shared = [was.start == was_mate.start, was.end() == was_mate.end()];
            if spot.item.is_reversed() != was.item.is_reversed() {
                shared.reverse();
            }
            if shared[0] && !(is_early && mate.start > spot.start) {
                prop_assert!((spot.start - mate.start).abs() <= 1.0, "{id} starts");
            }
            let length = known_length(desk.media_of(mate.item).unwrap()).unwrap();
            let longer = mate.item.source_frames(mate.item.duration + 1.0);
            let is_all = in_of(mate.item) + longer > length;
            if shared[1] && !(is_all && mate.end() < spot.end()) {
                prop_assert!((spot.end() - mate.end()).abs() <= 1.0, "{id} ends");
            }
        }
    }
    Ok(())
}

/// Frames of the media by which a sound is ahead of its picture, where both begin, in their middle
/// and where one ends.
fn apart(desk: &Desk, clip: &Spot, sound: &Spot) -> Vec<Frame> {
    let from = clip.start.max(sound.start);
    let to = clip.end().min(sound.end());
    let at = |frame| Some(moment(desk, sound, frame)? - moment(desk, clip, frame)?);
    let places = [from, (from + to) / 2.0, to];
    places
        .into_iter()
        .filter(|_| from < to)
        .filter_map(at)
        .collect()
}

/// The frame of its media that an item plays. None in later passes of a loop and past the media.
fn moment(desk: &Desk, spot: &Spot, frame: Frame) -> Option<Frame> {
    let length = known_length(desk.media_of(spot.item)?)?;
    let played = in_of(spot.item) + spot.item.source_frames(frame - spot.start);
    let is_first_pass = played <= length;
    is_first_pass.then(|| {
        if spot.item.is_reversed() {
            length - played
        } else {
            played
        }
    })
}

fn in_of(item: &Item) -> Frame {
    item.in_frame.unwrap_or(0.0)
}

fn sounds_of(project: &Project) -> HashSet<&str> {
    let items = project.tracks.iter().flat_map(|track| &track.items);
    let sounds = items.filter(|item| item.item_type == ItemType::Audio);
    sounds.map(|item| item.id.as_str()).collect()
}

fn speed_op(id: &str, speed: f64, duration: Frame) -> Op {
    let set = json!({ "speed": speed, "duration": duration });
    super::update_item(id, set.as_object().unwrap().clone())
}

#[derive(Clone, Debug)]
enum Step {
    Speed(usize, f64),
    Ramp(usize, usize),
    Backwards(usize, bool),
    Loop(usize, bool),
    Hold(usize, bool),
    Trim(usize, i32),
    Delete(usize),
}

fn step() -> impl Strategy<Value = Step> {
    let speed = (100_u32..=10_000).prop_map(|speed| f64::from(speed) / 1000.0);
    let speed = prop_oneof![select(vec![0.5, 1.5, 2.0, 3.0, 4.0, 10.0]), speed];
    prop_oneof![
        5 => (0..6_usize, speed).prop_map(|(clip, speed)| Step::Speed(clip, speed)),
        1 => (0..6_usize, 0..5_usize).prop_map(|(clip, ramp)| Step::Ramp(clip, ramp)),
        2 => (0..6_usize, any::<bool>()).prop_map(|(clip, on)| Step::Backwards(clip, on)),
        1 => (0..6_usize, any::<bool>()).prop_map(|(clip, on)| Step::Loop(clip, on)),
        1 => (0..6_usize, any::<bool>()).prop_map(|(clip, on)| Step::Hold(clip, on)),
        2 => (0..6_usize, -400..400_i32).prop_map(|(clip, by)| Step::Trim(clip, by)),
        1 => (0..6_usize).prop_map(Step::Delete),
    ]
}

/// What the timeline refuses for the clip alone is nothing a sound has to follow.
fn only_possible(desk: &Desk, planned: Result<Plan, String>) -> Option<Result<Vec<Op>, String>> {
    let ops = planned.ok()?.ops;
    is_allowed(desk.project(), &ops).then_some(Ok(ops))
}

fn ops_of(desk: &Desk, step: &Step) -> Option<Result<Vec<Op>, String>> {
    let id = |clip: &usize| format!("clip-{clip}");
    let retime = match step {
        Step::Speed(clip, speed) => {
            let item = desk.find(&id(clip))?.item;
            let sound = desk.mates(&id(clip)).next().map_or(item, |mate| mate.item);
            let length = |item| known_length(desk.media_of(item)?);
            let is_possible = *speed <= length(item)?.min(length(sound)?);
            is_possible.then(|| desk.set_speed(&id(clip), *speed, None))?
        }
        Step::Ramp(clip, ramp) => {
            let ramp = Ramp::Preset(crate::plan::RAMP_PRESETS[*ramp].id);
            desk.find(&id(clip))?;
            desk.set_ramp(&id(clip), ramp).ok().map(Ok)?
        }
        Step::Backwards(clip, on) => {
            desk.find(&id(clip))?;
            desk.set_reverse(&id(clip), *on).ok().map(Ok)?
        }
        Step::Loop(clip, on) => return only_possible(desk, desk.set_loop(&id(clip), *on)),
        Step::Hold(clip, on) => return only_possible(desk, desk.set_hold(&id(clip), *on)),
        Step::Trim(clip, by) => {
            desk.find(&id(clip))?;
            let trim = TrimItem::new(id(clip), Edge::End, f64::from(*by)).into();
            let ops = vec![trim];
            return made(desk.project(), &ops).ok().map(|_| Ok(ops));
        }
        Step::Delete(clip) => {
            desk.find(&id(clip))?;
            return desk
                .unlink(&[format!("sound-{clip}")])
                .ok()
                .map(|plan| Ok(plan.ops));
        }
    };
    Some(retime.map(|retime| retime.plan.ops))
}

impl Step {
    fn of(self, clip: usize) -> Self {
        match self {
            Self::Speed(_, speed) => Self::Speed(clip, speed),
            Self::Ramp(_, ramp) => Self::Ramp(clip, ramp),
            Self::Backwards(..) | Self::Delete(_) => Self::Backwards(clip, true),
            Self::Loop(_, on) => Self::Loop(clip, on),
            Self::Hold(_, on) => Self::Hold(clip, on),
            Self::Trim(_, by) => Self::Trim(clip, by),
        }
    }
}

fn paced(project: Arc<Project>, step: &Option<Step>) -> Arc<Project> {
    let desk = Desk::new(Arc::clone(&project));
    let ops = step.as_ref().and_then(|step| ops_of(&desk, step));
    match ops {
        Some(ops) => made(&project, &ops.unwrap()).unwrap(),
        None => project,
    }
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 500, max_global_rejects: 100_000, failure_persistence: None, ..ProptestConfig::default() })]

    #[test]
    fn a_clip_takes_any_speed_and_its_sound_goes_along(
        shots in prop::collection::vec(shot(), 1..4),
        fps in select(RATES.to_vec()),
        at in 0..4_usize,
        speed in (100_u32..=16_000).prop_map(|speed| f64::from(speed) / 1000.0),
    ) {
        let project = film(&shots, fps);
        prop_assume!(timeline_problems(&project).is_empty());
        let at = at % shots.len();
        let shot = &shots[at];
        prop_assume!(speed <= f64::from(shot.sound_length().min(shot.length as i32)));
        let id = format!("clip-{at}");
        let ops = if speed <= 10.0 {
            Desk::new(Arc::clone(&project)).set_speed(&id, speed, None).unwrap().plan.ops
        } else {
            let left = f64::from(shot.length - shot.from);
            prop_assume!(speed <= left);
            let wanted = (f64::from(shot.duration) * shot.speed / speed).round();
            vec![speed_op(&id, speed, wanted.min((left / speed).floor()).max(1.0))]
        };
        if !ops.is_empty() {
            let after = made(&project, &ops);
            prop_assert!(after.is_ok(), "{after:?}");
            check_pairs(&project, &after.unwrap())?;
        }
    }

    #[test]
    fn a_film_takes_one_pace_after_another(
        shots in prop::collection::vec(shot(), 6),
        fps in select(RATES.to_vec()),
        steps in prop::collection::vec(step(), 1..12),
    ) {
        let mut now = film(&shots, fps);
        prop_assume!(timeline_problems(&now).is_empty());
        for step in &steps {
            let desk = Desk::new(Arc::clone(&now));
            let Some(ops) = ops_of(&desk, step) else { continue };
            let after = ops.and_then(|ops| made(&now, &ops));
            prop_assert!(after.is_ok(), "{step:?}: {}", after.unwrap_err());
            let after = after.unwrap();
            let is_cut = matches!(step, Step::Trim(..));
            prop_assert!(is_cut || sounds_of(&now) == sounds_of(&after), "{step:?}");
            check_pairs(&now, &after)?;
            now = after;
        }
    }

    #[test]
    fn a_sound_follows_a_trim_a_slip_and_a_split(
        shots in prop::collection::vec(shot(), 1..4),
        fps in select(RATES.to_vec()),
        at in 0..4_usize,
        kind in 0..4_usize,
        part in 0.0..1.0_f64,
        is_back in any::<bool>(),
        pace in prop::option::of(step()),
    ) {
        let project = film_on(&shots, fps, &["one", "two", "three"]);
        prop_assume!(timeline_problems(&project).is_empty());
        let at = at % shots.len();
        let id = format!("clip-{at}");
        let project = paced(project, &pace.map(|step| step.of(at)));
        let duration = Desk::new(Arc::clone(&project)).find(&id).unwrap().item.duration;
        let frames = (duration * part).floor();
        let signed = if is_back { -frames } else { frames };
        let op: Op = match kind {
            0 => TrimItem::new(id, Edge::Start, signed).into(),
            1 => TrimItem::new(id, Edge::End, signed).into(),
            2 => SlipItem::new(id, signed).into(),
            _ => SplitItem::new(id, frames, "piece".into()).into(),
        };
        let ops = [op];
        prop_assume!(is_allowed(&project, &ops));
        let after = made(&project, &ops);
        prop_assert!(after.is_ok(), "{after:?}");
        check_pairs(&project, &after.unwrap())?;
    }

    #[test]
    fn a_clip_splits_anywhere(shot in shot(), part in 0.0..1.0_f64) {
        let project = film(std::slice::from_ref(&shot), 30.0);
        prop_assume!(timeline_problems(&project).is_empty());
        let at = (f64::from(shot.duration) * part).floor();
        prop_assume!(at >= 1.0);
        let after = made(&project, &[SplitItem::new("clip-0".into(), at, "piece".into()).into()]);
        prop_assert!(after.is_ok(), "{after:?}");
    }
}

fn take(id: &str, frames: u32) -> Value {
    json!({ "id": id, "kind": "video", "name": "take.mp4", "path": "take.mp4",
            "probe": { "frames": frames, "fps": 30, "hasAudio": true } })
}

#[test]
fn a_locked_sound_stays_and_the_one_that_follows_moves() {
    let shots = [719, 600].map(|length| Shot::plain(length, 0, length, 1.0));
    let film = film(&shots, 30.0);
    let lock = json!({ "locked": true, "link": null })
        .as_object()
        .unwrap()
        .clone();
    let free = json!({ "link": null }).as_object().unwrap().clone();
    let locked = made(
        &film,
        &[
            super::update_item("clip-0", free),
            super::update_item("sound-0", lock),
        ],
    )
    .unwrap();
    let ops = Desk::new(Arc::clone(&locked))
        .set_speed("clip-0", 2.0, None)
        .unwrap()
        .plan
        .ops;
    let after = Desk::new(made(&locked, &ops).unwrap());
    assert_eq!(after.find("sound-0").unwrap().track.id, "audio");
    let moved = after.find("sound-1").unwrap();
    assert_eq!((moved.track.name.as_str(), moved.start), ("Audio 2", 359.0));
    assert_eq!(span(&after, "clip-1"), span(&after, "sound-1"));
}

#[test]
fn a_sound_in_the_way_goes_where_it_sounds_the_same() {
    let sound = |id: &str, start: u32| json!({ "id": id, "type": "audio", "media": "m", "in": 0, "start": start, "duration": 100 });
    let quiet = json!({ "gainDb": -12 });
    let before = project(
        json!([take("m", 100)]),
        json!([
            { "id": "main", "kind": "video", "role": "main", "name": "Main", "items": [] },
            { "id": "a", "kind": "audio", "name": "Audio", "mixer": quiet,
              "items": [sound("one", 0), sound("two", 100)] },
            { "id": "b", "kind": "audio", "name": "Audio 2", "items": [] },
        ]),
        30.0,
    );
    let ops = Desk::new(Arc::clone(&before))
        .set_speed("one", 0.5, None)
        .unwrap()
        .plan
        .ops;
    let after = Desk::new(made(&before, &ops).unwrap());
    let moved = after.find("two").unwrap();
    assert_eq!((moved.track.name.as_str(), moved.start), ("Audio 3", 100.0));
    assert_eq!(moved.track.mixer, before.tracks[1].mixer);
}
