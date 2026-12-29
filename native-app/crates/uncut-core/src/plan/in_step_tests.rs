//! Random films of a camera in pieces with the sounds that were lined up with them, and random
//! edits: whatever closes or opens a gap, every linked sound goes along with its picture.

use std::collections::BTreeSet;
use std::sync::{Arc, LazyLock};

use serde_json::{Value, json};
use uncut_model::{Edge, Frame, Id, ItemType, JsonField as _, Op, Project};

use super::agent::expand_placement;
use super::{DefaultLengths, Desk, Drag, MediaPart, Plan, RAMP_PRESETS, Ramp, Spot};
use crate::inside::{Opened, in_film, inner_film};
use crate::transcript::{CutWords, Speech, TextCutRequest, Transcript};

const FILMS: u64 = 300;
const EDITS: usize = 8;
const FPS: f64 = 30.0;
/// Pieces of the camera come from stretches of it this long, so that no frame is shown twice.
const STRETCH: f64 = 2000.0;
const STRETCHES: usize = 7;
const LENGTH: f64 = STRETCH * STRETCHES as f64;

/// How many frames after a camera each sound was started.
const LATER: [(&str, &str, f64); 5] = [
    ("cam", "cam", 0.0),
    ("mic", "cam", 131.0),
    ("phone", "cam", -77.0),
    ("second", "second", 0.0),
    ("mic", "second", 400.0),
];

struct Dice(u64);

impl Dice {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mixed = (self.0 ^ (self.0 >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        let mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        mixed ^ (mixed >> 31)
    }

    fn below(&mut self, count: usize) -> usize {
        (self.next() % count as u64) as usize
    }

    fn within(&mut self, from: f64, to: f64) -> f64 {
        from + self.below((to - from) as usize + 1) as f64
    }

    fn one_in(&mut self, count: usize) -> bool {
        self.below(count) == 0
    }

    fn of<'a, T>(&mut self, some: &'a [T]) -> Option<&'a T> {
        (!some.is_empty()).then(|| &some[self.below(some.len())])
    }
}

/// The tracks of a film that gets longer piece by piece.
#[derive(Default)]
struct Making {
    main: Vec<Value>,
    own: Vec<Value>,
    good: Vec<Value>,
    phone: Vec<Value>,
    over: Vec<Value>,
    sounds_over: Vec<Value>,
    end: f64,
}

impl Making {
    fn add_piece(&mut self, dice: &mut Dice, at: usize, stretch: usize) {
        let id = format!("piece{at}-a");
        let camera = if dice.one_in(4) { "second" } else { "cam" };
        let speed = *dice.of(&[1.0, 1.0, 1.0, 1.0, 2.0, 0.5]).unwrap();
        let duration = 2.0 * dice.within(60.0, 300.0);
        let from = STRETCH * stretch as f64 + dice.within(500.0, 580.0);
        let gap = if dice.one_in(3) {
            dice.within(1.0, 90.0)
        } else {
            0.0
        };
        let start = self.end + gap;
        self.end = start + duration;
        self.main.push(
            json!({ "id": id, "type": "clip", "media": camera, "in": from,
            "duration": duration, "speed": speed, "mute": true, "link": id,
            "gap": gap }),
        );
        let sound = |media: &str, from_local: f64, to_local: f64| {
            json!({ "id": format!("{id}-{media}-{from_local}"), "type": "audio", "media": media,
                "in": from + from_local * speed - later(media, camera).unwrap(),
                "start": start + from_local, "duration": to_local - from_local, "speed": speed,
                "link": id })
        };
        if !dice.one_in(5) {
            self.own.push(sound(camera, 0.0, duration));
        }
        let mut stretches = vec![(0.0, duration)];
        if dice.one_in(2) {
            stretches[0].0 = 2.0 * dice.within(1.0, duration / 6.0);
        }
        if dice.one_in(2) {
            stretches[0].1 -= 2.0 * dice.within(1.0, duration / 6.0);
        }
        if dice.one_in(4) {
            let middle = duration / 2.0;
            stretches = vec![
                (stretches[0].0, middle - 10.0),
                (middle + 8.0, stretches[0].1),
            ];
        }
        if dice.one_in(6) {
            stretches.clear();
        }
        let good = stretches.iter().map(|(from, to)| sound("mic", *from, *to));
        self.good.extend(good);
        if camera == "cam" && dice.one_in(2) {
            let to = 2.0 * dice.within(20.0, duration / 2.0);
            self.phone.push(sound("phone", 0.0, to));
        }
        if dice.one_in(4) {
            self.over.push(
                json!({ "id": format!("over{at}-a"), "type": "clip", "media": "coast",
                "in": 100, "start": start + 6.0, "duration": 80, "link": format!("over{at}") }),
            );
            self.sounds_over.push(
                json!({ "id": format!("waves{at}-a"), "type": "audio", "media": "waves",
                "in": 120, "start": start + 26.0, "duration": 40, "link": format!("over{at}") }),
            );
        }
    }

    fn tracks(self, dice: &mut Dice) -> Value {
        let free = |id: &str, start: f64, duration: f64| json!({ "id": id, "type": "audio", "media": "song", "start": start, "duration": duration });
        let mut good = self.good;
        let mut others: Vec<(f64, f64)> = good.iter().map(span).collect();
        for at in 0..3 {
            let (start, duration) = (dice.within(0.0, self.end), dice.within(5.0, 60.0));
            let is_free = |(from, to): &(f64, f64)| *to <= start || start + duration <= *from;
            if others.iter().all(is_free) {
                others.push((start, start + duration));
                good.push(free(&format!("bell{at}-a"), start, duration));
            }
        }
        let title =
            json!({ "id": "title", "type": "text", "text": "Title", "start": 150, "duration": 60 });
        json!([
            { "id": "t1", "kind": "text", "name": "Text", "items": [title] },
            { "id": "v2", "kind": "video", "name": "Over", "items": self.over },
            { "id": "main", "kind": "video", "role": "main", "name": "Main", "items": self.main },
            { "id": "a1", "kind": "audio", "name": "Audio", "items": self.own },
            { "id": "a2", "kind": "audio", "name": "Audio 2", "items": good },
            { "id": "a3", "kind": "audio", "name": "Audio 3", "items": self.phone },
            { "id": "a4", "kind": "audio", "name": "Audio 4", "items": self.sounds_over },
            { "id": "a5", "kind": "audio", "name": "Music", "items": [free("song", 0.0, self.end)] },
        ])
    }
}

fn span(item: &Value) -> (f64, f64) {
    let start = item["start"].as_f64().unwrap();
    (start, start + item["duration"].as_f64().unwrap())
}

fn later(sound: &str, camera: &str) -> Option<f64> {
    let mut known = LATER.iter();
    let found = known.find(|(one, other, _)| *one == sound && *other == camera);
    found.map(|(_, _, later)| *later)
}

fn film(dice: &mut Dice) -> Arc<Project> {
    let mut order: Vec<_> = (0..STRETCHES).collect();
    for at in 0..STRETCHES {
        order.swap(at, dice.below(STRETCHES));
    }
    order.truncate(3 + dice.below(4));
    let mut making = Making::default();
    for (at, stretch) in order.into_iter().enumerate() {
        making.add_piece(dice, at, stretch);
    }
    let tracks = making.tracks(dice);
    let media = ["cam", "second", "coast", "mic", "phone", "waves", "song"].map(|id| {
        let is_video = ["cam", "second", "coast"].contains(&id);
        let kind = if is_video { "video" } else { "audio" };
        let has_sound = id != "coast";
        json!({ "id": id, "kind": kind, "name": id, "path": id,
            "probe": { "frames": LENGTH, "hasAudio": has_sound, "width": 1920, "height": 1080 } })
    });
    let around = json!([{ "id": "whole", "kind": "video", "role": "main", "name": "Main", "items": [
        { "id": "played", "type": "sequence", "sequence": "talk", "duration": 100 },
    ]}]);
    let project = |tracks: &Value, sequences: Value| {
        let value = json!({ "format": "uncut/0", "name": "Talk", "media": media, "tracks": tracks,
            "canvas": { "width": 1920, "height": 1080, "fps": FPS }, "sequences": sequences });
        Arc::new(Project::from_value(value).unwrap())
    };
    if dice.one_in(3) {
        let talk = json!([{ "id": "talk", "name": "Talk", "tracks": tracks }]);
        return project(&around, talk);
    }
    project(&tracks, json!([]))
}

/// A film, or the sequence in it that is open.
struct Open {
    film: Arc<Project>,
    desk: Desk,
}

impl Open {
    fn new(film: Arc<Project>) -> Self {
        let own = match film.sequence("talk") {
            Some(talk) => Arc::new(inner_film(&film, talk)),
            None => Arc::clone(&film),
        };
        Self {
            film,
            desk: Desk::new(own),
        }
    }

    fn after(&self, ops: &[Op]) -> Result<Self, String> {
        let after = self.desk.draft(ops)?;
        if self.film.sequence("talk").is_none() {
            return Ok(Self::new(after));
        }
        let level = Opened {
            item: "played".to_owned(),
            sequence: "talk".to_owned(),
        };
        let ops = in_film(&self.film, &[level], ops, &after)?;
        let film = Desk::new(Arc::clone(&self.film)).draft(&ops)?;
        let inside = Self::new(film);
        assert_eq!(inside.desk.project().tracks, after.tracks);
        Ok(inside)
    }
}

const KINDS: [&str; 26] = [
    "delete",
    "delete and close",
    "delete two and close",
    "delete a free item and close",
    "cut words",
    "remove pauses",
    "remove fillers",
    "trim",
    "insert",
    "move on main",
    "drag",
    "speed",
    "ramp",
    "split",
    "split at shots",
    "agent splits and deletes",
    "agent trims a sound",
    "close a gap",
    "slip",
    "duplicate",
    "roll",
    "put on main",
    "nest",
    "agent places on main",
    "agent places beside",
    "agent's ops",
];

/// These may show a part of the camera with other sounds than before.
const CHANGES_SOUND: [&str; 3] = ["slip", "roll", "agent trims a sound"];

/// What stands over the footage goes along with these when that is switched on.
const MOVES_FOOTAGE: [&str; 12] = [
    "delete and close",
    "delete two and close",
    "delete a free item and close",
    "trim",
    "insert",
    "move on main",
    "drag",
    "speed",
    "ramp",
    "close a gap",
    "duplicate",
    "put on main",
];

struct Editing<'a> {
    desk: &'a Desk,
    dice: &'a mut Dice,
}

impl Editing<'_> {
    fn make(&mut self, kind: &str) -> Result<Vec<Op>, String> {
        let clip = self.clip()?;
        let plan = match kind {
            "delete" => self.desk.delete(&self.desk.with_mates(&clip))?,
            "delete and close" => self.desk.delete_closing_up(&self.desk.with_mates(&clip))?,
            "delete two and close" => {
                let other = self.clip()?;
                let both = [clip, other].map(|clip| self.desk.with_mates(&clip));
                self.desk.delete_closing_up(&both.concat())?
            }
            "delete a free item and close" => {
                let free = |spot: &Spot| !spot.is_main() && !self.desk.is_linked(&spot.item.id);
                let free: Vec<Id> = self.ids(free);
                let free = self.dice.of(&free).ok_or("Nothing is free.")?;
                self.desk.delete_closing_up(std::slice::from_ref(free))?
            }
            "cut words" => self.cut_words(&clip)?,
            "remove pauses" => self.cut_text(TextCutRequest {
                pauses: Some(1.2),
                ..TextCutRequest::default()
            })?,
            "remove fillers" => self.cut_text(TextCutRequest {
                fillers: true,
                ..TextCutRequest::default()
            })?,
            "trim" => {
                let edge = self.edge();
                let by = self.dice.within(-90.0, 90.0);
                self.desk.trim(&clip, edge, by, None)?.plan
            }
            "insert" => {
                let lengths = DefaultLengths::default();
                let end = self.desk.find(&clip).unwrap().start;
                let at = end + self.dice.within(0.0, 200.0);
                let part = MediaPart {
                    from: 0.0,
                    frames: self.dice.within(10.0, 300.0),
                };
                let main = Some("main");
                self.desk
                    .drop_media("coast", at, main, Some(part), lengths)?
                    .plan
            }
            "move on main" => {
                let to = self.dice.within(0.0, 2500.0);
                self.desk.move_item(&clip, "main", to, None)?.plan
            }
            "drag" => {
                let drag = Drag {
                    frames: self.dice.within(-400.0, 400.0),
                    lanes_down: 0,
                    lanes: &[],
                };
                self.desk
                    .move_group(&self.desk.with_mates(&clip), &drag, None)?
                    .plan
            }
            "speed" => {
                let speed = *self.dice.of(&[0.5, 0.8, 1.0, 1.25, 1.5, 2.0]).unwrap();
                self.desk.set_speed(&clip, speed, None)?.plan
            }
            "ramp" => {
                let preset = self.dice.of(&RAMP_PRESETS).unwrap();
                self.desk.set_ramp(&clip, Ramp::Preset(preset.id))?.plan
            }
            "close a gap" => {
                let tracks = self.desk.project().tracks.iter();
                let gaps = tracks.flat_map(|track| self.desk.gaps(&track.id));
                let gaps: Vec<_> = gaps.collect();
                let gap = self.dice.of(&gaps).ok_or("There is no gap.")?;
                self.desk.close_gap(&gap.track, &gap.next)?
            }
            "slip" => {
                let by = self.dice.within(-100.0, 100.0);
                self.desk.slip(&clip, by)?.plan
            }
            "duplicate" => {
                let all = self.desk.with_mates(&clip);
                self.desk.duplicate(&all).ok_or("Nothing to copy.")??.plan
            }
            "roll" => {
                let by = self.dice.within(-80.0, 80.0);
                self.desk.roll(&clip, by)?.plan
            }
            "put on main" => {
                let over = self.ids(|spot| spot.track.id == "v2");
                let over = self.dice.of(&over).ok_or("Nothing is over it.")?;
                self.desk.put_on_main(over, None)?.plan
            }
            "nest" => {
                let ids = self.desk.with_mates(&clip);
                self.desk.nest(&ids)?
            }
            "agent places on main" => {
                let (index, id) = (self.dice.below(4), self.new_id());
                self.placed(json!({ "op": "place_item", "track": "main", "index": index, "place": "ripple",
                    "item": { "id": id, "type": "clip", "media": "coast", "in": 0, "duration": 77 } }))?
            }
            "agent places beside" => {
                let id = self.new_id();
                let sounds: Vec<_> = self
                    .desk
                    .spots()
                    .filter(|spot| spot.track.id == "a2")
                    .collect();
                let at = self.dice.of(&sounds).ok_or("The track is empty.")?.start;
                self.placed(json!({ "op": "place_item", "track": "a2", "start": at, "place": "ripple",
                    "item": { "id": id, "type": "audio", "media": "song", "in": 0, "duration": 50 } }))?
            }
            "split" => {
                let spot = self.desk.find(&clip).unwrap();
                let at = spot.start + self.dice.within(1.0, spot.item.duration - 1.0);
                self.desk.split(&[], at)?.plan
            }
            "split at shots" => self.split_at_shots(&clip)?,
            "agent splits and deletes" => self.split_and_delete(&clip),
            "agent trims a sound" => self.sound_op(&clip)?,
            _ => self.plain_op(&clip)?,
        };
        let plan = match MOVES_FOOTAGE.contains(&kind) && self.dice.one_in(2) {
            true => self.desk.with_overlays(plan),
            false => plan,
        };
        Ok(plan.ops)
    }

    fn ids(&self, is_wanted: impl Fn(&Spot<'_>) -> bool) -> Vec<Id> {
        let spots = self.desk.spots().filter(is_wanted);
        spots.map(|spot| spot.item.id.clone()).collect()
    }

    fn clip(&mut self) -> Result<Id, String> {
        let clips = self.ids(|spot| spot.is_main());
        self.dice
            .of(&clips)
            .cloned()
            .ok_or("No clip is left.".to_owned())
    }

    fn edge(&mut self) -> Edge {
        *self.dice.of(&[Edge::Start, Edge::End]).unwrap()
    }

    fn new_id(&mut self) -> String {
        format!("new{}-a", self.dice.next())
    }

    fn cut_words(&mut self, clip: &str) -> Result<Plan, String> {
        let spot = self.desk.find(clip).unwrap();
        let first = spot.item.in_frame.unwrap_or(0.0) / FPS;
        let seconds = spot.item.source_frames(spot.item.duration) / FPS;
        let mut words = Vec::new();
        for _ in 0..3 {
            let from = (first + self.dice.within(0.0, seconds.max(1.0))).floor();
            let to = from + self.dice.within(0.0, 2.0);
            words.push(CutWords {
                from,
                to,
                clip: None,
            });
        }
        let by_hand = self.dice.one_in(2);
        self.cut_text(TextCutRequest {
            words,
            by_hand,
            ..TextCutRequest::default()
        })
    }

    fn cut_text(&mut self, request: TextCutRequest) -> Result<Plan, String> {
        let media = *self.dice.of(&["cam", "mic", "second"]).unwrap();
        Ok(self.desk.cut_text(media, &SAID, &request)?.plan)
    }

    fn split_at_shots(&mut self, clip: &str) -> Result<Plan, String> {
        let starts = (0..40).map(|_| self.dice.within(0.0, LENGTH) / FPS);
        let mut starts: Vec<_> = starts.collect();
        starts.sort_by(f64::total_cmp);
        let starts = ["cam", "second"].map(|media| (media.to_owned(), starts.clone()));
        self.desk.split_at_shots(&[clip.to_owned()], &starts.into())
    }

    /// Cuts a clip in three and takes one of them out, in one edit.
    fn split_and_delete(&mut self, clip: &str) -> Plan {
        let length = self.desk.find(clip).unwrap().item.duration;
        let first = self.dice.within(5.0, length / 2.0);
        let second = self.dice.within(5.0, length / 2.0 - 1.0);
        let (next, last) = (self.new_id(), self.new_id());
        let gone = [clip, &next, &last][self.dice.below(3)];
        planned(vec![
            json!({ "op": "split_item", "item": clip, "at": first, "newId": next }),
            json!({ "op": "split_item", "item": next, "at": second, "newId": last }),
            json!({ "op": "delete_item", "item": gone }),
        ])
    }

    fn placed(&self, op: Value) -> Result<Plan, String> {
        let placed = expand_placement(self.desk.project(), &[op])?;
        Ok(planned(placed.ops))
    }

    fn plain_op(&mut self, clip: &str) -> Result<Plan, String> {
        let frames = self.dice.within(1.0, 60.0);
        let op = match self.dice.below(4) {
            0 => json!({ "op": "delete_item", "item": clip }),
            1 => json!({ "op": "move_item", "item": clip, "index": self.dice.below(4) }),
            2 => json!({ "op": "update_item", "item": clip, "set": { "gap": frames } }),
            _ => {
                json!({ "op": "trim_item", "item": clip, "edge": self.edge().to_value(), "frames": frames })
            }
        };
        Ok(planned(vec![op]))
    }

    fn sound_op(&mut self, clip: &str) -> Result<Plan, String> {
        let sounds: Vec<_> = self
            .desk
            .mates(clip)
            .map(|mate| mate.item.id.clone())
            .collect();
        let sound = self
            .dice
            .of(&sounds)
            .ok_or("Nothing is linked to it.")?
            .clone();
        let frames = self.dice.within(1.0, 60.0);
        Ok(planned(vec![match self.dice.below(2) {
            0 => json!({ "op": "delete_item", "item": sound }),
            _ => {
                json!({ "op": "trim_item", "item": sound, "edge": self.edge().to_value(), "frames": frames })
            }
        }]))
    }
}

fn planned(ops: Vec<Value>) -> Plan {
    Plan::new(Vec::<Op>::from_value(ops.into()).unwrap(), "")
}

/// A word every second, each sixth without a meaning, and a longer pause after each ninth.
static SAID: LazyLock<Speech> = LazyLock::new(|| {
    let words = (0..(LENGTH / FPS) as usize).map(|at| {
        let start = at as f64;
        let text = if at % 6 == 5 { "um" } else { "word" };
        let long = if at % 9 == 8 { 0.1 } else { 0.7 };
        json!({ "text": text, "start": start + 0.1, "end": start + 0.1 + long, "q": 3 })
    });
    let words: Vec<_> = words.collect();
    let found =
        json!({ "hasAudio": true, "language": "en", "seconds": LENGTH / FPS, "words": words });
    Speech::of(Transcript::from_analysis(&found).unwrap())
});

fn source_at(spot: &Spot, frame: Frame) -> Frame {
    spot.item.in_frame.unwrap_or(0.0) + spot.item.source_frames(frame - spot.start)
}

/// Every sound that was lined up belongs to a picture and plays what was said in it.
fn out_of_step(desk: &Desk) -> Option<String> {
    let lined_up = |spot: &Spot| {
        let media = spot.item.media.as_deref().unwrap_or_default();
        !spot.is_main() && ["cam", "second", "mic", "phone", "waves"].contains(&media)
    };
    desk.spots().filter(lined_up).find_map(|sound| {
        let id = &sound.item.id;
        let media = sound.item.media.as_deref()?;
        let picture = desk
            .mates(id)
            .find(|mate| mate.item.item_type == ItemType::Clip);
        let Some(picture) = picture else {
            return Some(format!("{id} has lost its picture"));
        };
        let camera = picture.item.media.as_deref()?;
        let later = if media == "waves" {
            0.0
        } else {
            later(media, camera)?
        };
        let (from, to) = (
            sound.start.max(picture.start),
            sound.end().min(picture.end()),
        );
        if from >= to {
            return Some(format!("{id} is beside its picture"));
        }
        [from, (from + to) / 2.0, to - 1.0]
            .into_iter()
            .find_map(|frame| {
                let off = source_at(&sound, frame) + later - source_at(&picture, frame);
                let one = source_at(&picture, frame + 1.0) - source_at(&picture, frame);
                // On a ramp the in points of both are rounded, and again by each cut.
                let most = if picture.item.speed_curve().is_some() {
                    2.0
                } else {
                    1.0
                };
                (off.abs() > most * one.max(1.0) + 1e-6)
                    .then(|| format!("{id} is {off} frames off at {frame}"))
            })
    })
}

/// What was lined up with a frame of a camera and plays with it. None at an edge, and when the
/// frame isn't shown exactly once.
fn heard_with(desk: &Desk, camera: &str, source: Frame) -> Option<BTreeSet<String>> {
    let shows = |spot: &Spot| {
        let (from, to) = (source_at(spot, spot.start), source_at(spot, spot.end()));
        spot.is_main()
            && spot.item.media.as_deref() == Some(camera)
            && from <= source
            && source < to
    };
    let mut shown = desk.spots().filter(shows);
    let clip = shown.next().filter(|_| shown.next().is_none())?;
    let frame = clip.start
        + clip
            .item
            .local_frame(source - clip.item.in_frame.unwrap_or(0.0));
    let around = [-4.0, 0.0, 4.0].map(|by| {
        let plays = |mate: &Spot| mate.start <= frame + by && frame + by < mate.end();
        let is_inside = plays(&clip);
        let heard = desk.mates(&clip.item.id).filter(plays);
        let heard: BTreeSet<_> = heard.filter_map(|mate| mate.item.media.clone()).collect();
        is_inside.then_some(heard)
    });
    let [Some(before), Some(now), Some(after)] = around else {
        return None;
    };
    (before == now && now == after).then_some(now)
}

/// A part of a sound that is gone though its picture is there.
fn lost_sound(before: &Desk, after: &Desk) -> Option<String> {
    let mut clips = after.spots().filter(Spot::is_main);
    clips.find_map(|clip| {
        let camera = clip.item.media.as_deref()?;
        let steps = (0..clip.item.duration as usize).step_by(23);
        steps.into_iter().find_map(|local| {
            let source = source_at(&clip, clip.start + local as f64);
            let was = heard_with(before, camera, source)?;
            let is = heard_with(after, camera, source)?;
            (was != is).then(|| format!("{camera} {source} had {was:?} and now {is:?}"))
        })
    })
}

#[test]
fn every_linked_sound_goes_along_with_its_picture_through_any_edit() {
    let (mut made, mut refused) = (0, 0);
    for seed in 0..FILMS {
        let mut dice = Dice(seed);
        let mut open = Open::new(film(&mut dice));
        assert_eq!(out_of_step(&open.desk), None, "film {seed}");
        let mut done = Vec::new();
        for _ in 0..EDITS {
            let kind = *dice.of(&KINDS).unwrap();
            let mut editing = Editing {
                desk: &open.desk,
                dice: &mut dice,
            };
            let ops = editing.make(kind);
            let Ok((after, ops)) = ops.and_then(|ops| Ok((open.after(&ops)?, ops))) else {
                refused += 1;
                continue;
            };
            made += 1;
            done.push(kind);
            let lost = || lost_sound(&open.desk, &after.desk);
            let lost = || lost().filter(|_| !CHANGES_SOUND.contains(&kind));
            if let Some(problem) = out_of_step(&after.desk).or_else(lost) {
                panic!("film {seed}, {done:?}: {problem}\n{ops:?}");
            }
            open = after;
        }
    }
    assert!(made > 5 * refused, "{made} edits made, {refused} refused");
}
