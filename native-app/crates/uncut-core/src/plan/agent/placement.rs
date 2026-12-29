use std::collections::HashSet;
use std::sync::Arc;

use serde_json::Value;
use uncut_compat::number::{round, to_text};
use uncut_model::timeline::gap_of;
use uncut_model::transition::overlaps;
use uncut_model::{Frame, Id, Item, JsonField, MediaKind, Object, Project, Track, TrackKind};

use super::{at_op, check_fields, frames, project_after, whole};
use crate::arrange::{clear_transition, taken_ids};
use crate::plan::desk::{Desk, Spot};
use crate::plan::fields::Fields;
use crate::plan::room::{Busy, free_name, span_of};

const FIELDS: [&str; 6] = ["op", "track", "item", "start", "index", "place"];
const TRANSITION_FIELDS: [&str; 4] = ["op", "item", "transition", "allowTrim"];
/// A sum of a ramp may come out this much too high.
const ROUNDING: f64 = 1e-9;

/// Plain ops, and what they did where there was a choice.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Placed {
    pub ops: Vec<Value>,
    pub notes: Vec<PlacementNote>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PlacementNote {
    pub item: Id,
    pub track: Id,
    pub start: Option<Frame>,
    /// For the agent.
    pub how: String,
}

impl PlacementNote {
    pub fn to_value(&self) -> Value {
        let start = self.start;
        Fields::new()
            .text("item", &self.item)
            .text("track", &self.track)
            .when(start.is_some(), |fields| {
                fields.number("start", start.unwrap_or_default())
            })
            .text("how", &self.how)
            .into_value()
    }
}

/// Plain ops for each `place_item`, and trims for the transitions with `allowTrim` whose clips lack
/// media, planned on the project as the ops before it leave it. A transition that lacks media and
/// may not trim is refused with what it lacks.
pub fn expand_placement(project: &Arc<Project>, ops: &[Value]) -> Result<Placed, String> {
    let mut placed = Placed::default();
    for (index, raw) in ops.iter().enumerate() {
        let op = raw.as_object();
        let named = op.and_then(|op| Some((op, op.get("op")?.as_str()?)));
        match named {
            Some((op, "set_transition")) => placed.set_transition(project, index, op)?,
            Some((op, "place_item")) => {
                let done = placed.place(project, op);
                done.map_err(|why| at_op(index, "place_item", why))?;
            }
            _ => placed.ops.push(raw.clone()),
        }
    }
    Ok(placed)
}

/// Where a `place_item` puts an item when its place is taken.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Way {
    After,
    FreeTrack,
    Ripple,
}

/// The item of a `place_item`: a new one, or one to move.
struct Placing {
    id: Id,
    fields: Object,
    duration: Frame,
    is_move: bool,
}

impl Placing {
    /// The item to leave out when looking for room.
    fn own(&self) -> Option<&str> {
        self.is_move.then_some(self.id.as_str())
    }
}

impl Placed {
    fn set_transition(
        &mut self,
        project: &Arc<Project>,
        index: usize,
        op: &Object,
    ) -> Result<(), String> {
        let mut plain = op.clone();
        let may_trim = plain.shift_remove("allowTrim");
        let Some((item, module, duration)) = transition_of(op) else {
            self.ops.push(plain.into());
            return Ok(());
        };
        if may_trim.as_ref().is_some_and(|may| !may.is_boolean()) {
            let why = "allowTrim must be true or false.".to_owned();
            return Err(at_op(index, "set_transition", why));
        }
        let desk = Desk::new(project_after(project, &self.ops));
        let handles = Handles::new(&desk, item, module, duration);
        if let Some(handles) = handles.filter(Handles::are_missing) {
            let name = format!("set_transition {module} on \"{item}\"");
            let may_trim = may_trim == Some(Value::Bool(true));
            let trims = handles.trims(duration, may_trim);
            let (trims, words) = trims.map_err(|why| at_op(index, &name, why))?;
            self.ops.extend(trims);
            self.notes.push(PlacementNote {
                item: item.to_owned(),
                track: handles.item.track.id.clone(),
                start: None,
                how: format!("trimmed {words} for the {module}'s spare media"),
            });
        }
        self.ops.push(plain.into());
        Ok(())
    }

    fn place(&mut self, project: &Arc<Project>, op: &Object) -> Result<(), String> {
        check_fields(op, &FIELDS)?;
        let way = match op.get("place").and_then(Value::as_str) {
            Some("after") => Way::After,
            Some("free-track") => Way::FreeTrack,
            Some("ripple") => Way::Ripple,
            _ => {
                return Err("place must be \"after\", \"free-track\" or \"ripple\".".to_owned());
            }
        };
        let desk = Desk::new(project_after(project, &self.ops));
        let taken = taken_ids(desk.project());
        let item = read_item(op.get("item"), &desk, &taken)?;
        let track = track_of(op, &item, &desk)?;
        if track.is_main() {
            self.place_on_main(op, &item, track, &desk);
            return Ok(());
        }

        let asked = op.get("start").and_then(Value::as_f64);
        let asked = asked.map(|start| round(start).max(0.0));
        let own = || item.fields.get("start").and_then(Value::as_f64);
        let wanted = asked.or_else(own).ok_or_else(|| {
            format!(
                "start (a frame) is needed on the free track \"{}\".",
                track.id
            )
        })?;
        if Busy::new(track, item.own()).is_free(wanted, item.duration) {
            self.put(
                &item,
                &track.id,
                wanted,
                "where asked (it was free)".to_owned(),
            );
            return Ok(());
        }
        match way {
            Way::After => {
                let (start, after) = free_from(track, wanted, item.duration, item.own());
                let after = after.map(|after| format!(", right after \"{after}\""));
                let how = format!(
                    "moved to frame {}{}",
                    to_text(start),
                    after.unwrap_or_default()
                );
                self.put(&item, &track.id, start, how);
            }
            Way::FreeTrack => self.place_beside(&item, track, wanted, &desk, &taken),
            Way::Ripple => self.push_later(&item, track, wanted, &desk)?,
        }
        Ok(())
    }

    fn put(&mut self, item: &Placing, track: &str, start: Frame, how: String) {
        let op = if item.is_move {
            Fields::new()
                .text("op", "move_item")
                .text("item", &item.id)
                .text("track", track)
                .number("start", start)
        } else {
            let mut fields = item.fields.clone();
            fields.insert("start".to_owned(), uncut_compat::json::number(start));
            Fields::new()
                .text("op", "insert_item")
                .text("track", track)
                .value("item", fields.into())
        };
        self.ops.push(op.into_value());
        self.notes.push(PlacementNote {
            item: item.id.clone(),
            track: track.to_owned(),
            start: Some(start),
            how,
        });
    }

    /// Items of the main track play in order: the ones after it always move.
    fn place_on_main(&mut self, op: &Object, item: &Placing, track: &Track, desk: &Desk) {
        let lane = desk.lane_of(&track.id);
        let others = lane.into_iter().flat_map(|lane| desk.spots_on(lane));
        let others: Vec<_> = others.filter(|other| other.item.id != item.id).collect();
        let last = others.len() as f64;
        let start = op.get("start").and_then(Value::as_f64);
        let at_start = || {
            let start = start?;
            let index = others.iter().position(|other| other.start >= start)?;
            Some(index as f64)
        };
        let index = op.get("index").and_then(whole);
        let index = index.map(|index| index.min(last)).or_else(at_start);
        let index = index.unwrap_or(last);
        let placed = if item.is_move {
            Fields::new()
                .text("op", "move_item")
                .text("item", &item.id)
                .text("track", &track.id)
                .number("index", index)
        } else {
            let mut fields = item.fields.clone();
            fields.shift_remove("start");
            Fields::new()
                .text("op", "insert_item")
                .text("track", &track.id)
                .number("index", index)
                .value("item", fields.into())
        };
        self.ops.push(placed.into_value());
        self.notes.push(PlacementNote {
            item: item.id.clone(),
            track: track.id.clone(),
            start: None,
            how: format!(
                "on the main track at index {} (items after it move later)",
                to_text(index)
            ),
        });
    }

    /// On another track of the same kind with room, else on a new one: over it, or under it for a
    /// sound.
    fn place_beside(
        &mut self,
        item: &Placing,
        track: &Track,
        wanted: Frame,
        desk: &Desk,
        taken: &HashSet<Id>,
    ) {
        if let Some(other) = free_track_like(desk.project(), track, wanted, item) {
            let how = format!("on track \"{}\", free there", other.id);
            self.put(item, &other.id, wanted, how);
            return;
        }
        let new = fresh_id(&track.id, taken);
        let names = desk
            .project()
            .tracks
            .iter()
            .map(|track| track.name.as_str());
        let names = names.chain([track.name.as_str()]);
        let lane = desk.lane_of(&track.id).unwrap_or(0);
        let index = match track.kind {
            TrackKind::Audio => lane + 1,
            _ => lane,
        };
        let added = Fields::new()
            .text("id", &new)
            .text("kind", &track.kind.to_string())
            .text("name", &free_name(names, &track.name));
        let op = Fields::new()
            .text("op", "add_track")
            .value("track", added.into_value())
            .number("index", index as f64);
        self.ops.push(op.into_value());
        let how = format!("on a new track \"{new}\" (nothing was free there)");
        self.put(item, &new, wanted, how);
    }

    /// At the frame asked for, where what is on the track from there on moves later, and the main
    /// track from the first clip on that something of it is linked to.
    fn push_later(
        &mut self,
        item: &Placing,
        track: &Track,
        wanted: Frame,
        desk: &Desk,
    ) -> Result<(), String> {
        let others = track.items.iter();
        let others: Vec<_> = others
            .filter(|other| Some(other.id.as_str()) != item.own())
            .collect();
        let is_across = |other: &&&Arc<Item>| {
            let (start, end) = span_of(other);
            start < wanted && wanted < end
        };
        if let Some(across) = others.iter().find(is_across) {
            let (start, end) = span_of(across);
            let (start, end) = (to_text(start), to_text(end));
            return Err(format!(
                "\"{}\" runs across frame {} ({start}–{end}), so ripple can't push it. Fix: start at {end}, or place \"free-track\".",
                across.id,
                to_text(wanted)
            ));
        }
        let later = others
            .into_iter()
            .filter(|other| span_of(other).0 >= wanted);
        let mut later: Vec<_> = later.collect();
        later.sort_by(|one, other| span_of(one).0.total_cmp(&span_of(other).0));
        let next = later.first().and_then(|first| first.start);
        let next = next.unwrap_or(f64::INFINITY);
        let shift = f64::max(0.0, wanted + item.duration - next);
        if shift == 0.0 {
            self.put(
                item,
                &track.id,
                wanted,
                format!("at frame {}", to_text(wanted)),
            );
            return Ok(());
        }
        if let Some(locked) = later.iter().find(|other| other.locked == Some(true)) {
            return Err(format!(
                "ripple would move \"{}\", which is locked. Fix: place \"after\" or \"free-track\".",
                locked.id
            ));
        }
        let clip_of = |other: &Arc<Item>| desk.mates(&other.id).find(Spot::is_main);
        let clips = later.iter().filter_map(|other| clip_of(other));
        if let Some(first) = clips.min_by(|one, other| one.start.total_cmp(&other.start)) {
            self.widen_gap(&first, shift);
        }
        let unled = later.iter().filter(|other| clip_of(other).is_none());
        // The last one first, so that none passes through another.
        for other in unled.rev() {
            let op = Fields::new()
                .text("op", "move_item")
                .text("item", &other.id)
                .number("start", span_of(other).0 + shift);
            self.ops.push(op.into_value());
        }
        let count = later.len();
        let s = if count == 1 { "" } else { "s" };
        let how = format!(
            "at frame {}; {count} item{s} after it on \"{}\" moved {} frames later",
            to_text(wanted),
            track.id,
            to_text(shift)
        );
        self.put(item, &track.id, wanted, how);
        Ok(())
    }

    fn widen_gap(&mut self, clip: &Spot, by: Frame) {
        if clip.item.transition_in.is_some() {
            self.ops.push(clear_transition(&clip.item.id).to_value());
        }
        let gap = Fields::new().number("gap", gap_of(clip.item) + by);
        self.ops.push(gap.update(&clip.item.id).to_value());
    }
}

fn read_item(value: Option<&Value>, desk: &Desk, taken: &HashSet<Id>) -> Result<Placing, String> {
    let (fields, is_move) = match value {
        Some(Value::String(id)) => {
            let spot = desk.find(id).ok_or_else(|| {
                format!("there's no item \"{id}\". Pass the item's id to move it, or a new item object to add one.")
            })?;
            (spot.item.to_value(), true)
        }
        value => (value.cloned().unwrap_or_default(), false),
    };
    let Value::Object(fields) = fields else {
        return Err(
            "item must be a new item ({id, type, duration, …}) or the id of one to move."
                .to_owned(),
        );
    };
    let id = fields.get("id").and_then(Value::as_str);
    let id = id.filter(|id| !id.is_empty());
    let id = id.ok_or("the new item needs an id.")?.to_owned();
    if !is_move && taken.contains(&id) {
        let free = fresh_id(&id, taken);
        return Err(format!("the id \"{id}\" is taken. Fix: use \"{free}\"."));
    }
    let duration = fields.get("duration").and_then(whole);
    let duration = duration.filter(|duration| *duration > 0.0);
    let duration =
        duration.ok_or("the item needs a duration in frames (a whole number above 0).")?;
    Ok(Placing {
        id,
        fields,
        duration,
        is_move,
    })
}

fn track_of<'a>(op: &Object, item: &Placing, desk: &'a Desk) -> Result<&'a Track, String> {
    let own = || {
        let spot = desk.find(&item.id).filter(|_| item.is_move)?;
        Some(spot.track.id.as_str())
    };
    let id = op.get("track").and_then(Value::as_str).or_else(own);
    let id = id.filter(|id| !id.is_empty());
    let id = id.ok_or("track is the id of the track to put it on.")?;
    let track = desk.track(id).ok_or_else(|| {
        let name = |track: &Arc<Track>| {
            let main = if track.is_main() { ", main" } else { "" };
            format!("{} ({}{main})", track.id, track.kind)
        };
        let tracks: Vec<_> = desk.project().tracks.iter().map(name).collect();
        format!("there's no track \"{id}\". Tracks: {}.", tracks.join(", "))
    })?;
    if track.locked == Some(true) {
        return Err(format!("the track \"{id}\" is locked."));
    }
    Ok(track)
}

/// The first frame from `start` on at which something this long has room, and the item it then
/// follows.
pub(super) fn free_from<'a>(
    track: &'a Track,
    start: Frame,
    duration: Frame,
    except: Option<&str>,
) -> (Frame, Option<&'a str>) {
    let others = track.items.iter();
    let others = others.filter(|other| Some(other.id.as_str()) != except);
    let mut others: Vec<_> = others
        .map(|other| (span_of(other), other.id.as_str()))
        .collect();
    others.sort_by(|((one, _), _), ((other, _), _)| one.total_cmp(other));
    let mut free = start.max(0.0);
    let mut after = None;
    for ((busy, end), id) in others {
        if free + duration <= busy {
            break;
        }
        if free < end {
            free = end;
            after = Some(id);
        }
    }
    (free, after)
}

fn free_track_like<'a>(
    project: &'a Project,
    track: &Track,
    start: Frame,
    item: &Placing,
) -> Option<&'a Arc<Track>> {
    other_free_track(project, track, start, item.duration, item.own())
}

/// Another unlocked track of the same kind with room.
pub(super) fn other_free_track<'a>(
    project: &'a Project,
    track: &Track,
    start: Frame,
    duration: Frame,
    except: Option<&str>,
) -> Option<&'a Arc<Track>> {
    project.tracks.iter().find(|other| {
        other.id != track.id
            && other.kind == track.kind
            && !other.is_main()
            && other.locked != Some(true)
            && Busy::new(other, except).is_free(start, duration)
    })
}

/// A free id like a taken one: `title-3` for `title-2`, `text-2` for `text`.
pub(super) fn fresh_id(base: &str, taken: &HashSet<Id>) -> Id {
    let numbered = base.rsplit_once('-').and_then(|(stem, number)| {
        let is_number = !number.is_empty() && number.bytes().all(|digit| digit.is_ascii_digit());
        is_number.then(|| Some((stem, number.parse::<u64>().ok()?)))?
    });
    let (stem, next) = numbered.map_or((base, 2), |(stem, number)| (stem, number + 1));
    let mut ids = (next..).map(|number| format!("{stem}-{number}"));
    let id = ids.find(|id| !taken.contains(id));
    id.expect("a set in memory leaves a number free")
}

/// The transition a well formed `set_transition` puts on an item.
fn transition_of(op: &Object) -> Option<(&str, &str, Frame)> {
    let is_known = |key: &String| TRANSITION_FIELDS.contains(&key.as_str());
    if !op.keys().all(is_known) {
        return None;
    }
    let transition = op.get("transition")?;
    let module = transition["module"].as_str()?;
    let duration = transition["duration"].as_f64()?;
    Some((op.get("item")?.as_str()?, module, duration))
}

/// The media beyond the ends of two clips that an overlapping transition between them plays.
pub(super) struct Handles<'a> {
    pub item: Spot<'a>,
    pub previous: &'a Item,
    /// What it plays of each.
    half: Frame,
    has_before: Frame,
    has_after: Frame,
    pub missing_before: Frame,
    pub missing_after: Frame,
    /// The longest transition that fits the clips as they are.
    pub fits: Frame,
}

impl<'a> Handles<'a> {
    /// None for an item that no other comes before on the main track.
    pub fn new(desk: &'a Desk, item: &str, module: &str, duration: Frame) -> Option<Self> {
        let spot = desk.find(item).filter(Spot::is_main)?;
        let previous: &Item = spot.previous()?;
        let half = if overlaps(module) {
            (duration / 2.0).ceil()
        } else {
            0.0
        };
        let video = |item: &Item| {
            let media = desk.media_of(item).filter(|_| half > 0.0)?;
            (media.kind == MediaKind::Video).then_some(media)
        };
        let in_frame = |item: &Item| item.in_frame.unwrap_or(0.0);
        let has_before = video(spot.item).map_or(f64::INFINITY, |_| in_frame(spot.item));
        let length = video(previous).and_then(crate::source::known_length);
        let has_after = length.map_or(f64::INFINITY, |length| {
            length - (in_frame(previous) + previous.duration)
        });
        let missing = |has: Frame| {
            if has.is_finite() {
                f64::max(0.0, half - has)
            } else {
                0.0
            }
        };
        let shorter = f64::min(previous.duration, spot.item.duration);
        Some(Self {
            item: spot,
            previous,
            half,
            has_before,
            has_after,
            missing_before: missing(has_before),
            missing_after: missing(has_after),
            fits: (shorter / 2.0)
                .floor()
                .min(2.0 * has_before.min(has_after))
                .max(0.0),
        })
    }

    pub fn are_missing(&self) -> bool {
        self.missing_before != 0.0 || self.missing_after != 0.0
    }

    /// The trims that make the missing media, and what they are in words.
    fn trims(&self, duration: Frame, may_trim: bool) -> Result<(Vec<Value>, String), String> {
        let (item, previous) = (self.item.item, self.previous);
        let off_start = if self.missing_before > 0.0 {
            (item.local_frame(self.missing_before) - ROUNDING).ceil()
        } else {
            0.0
        };
        let off_end = self.missing_after;
        let start_words = format!("{} off the start of \"{}\"", frames(off_start), item.id);
        let end_words = format!("{} off the end of \"{}\"", to_text(off_end), previous.id);
        let words = [(off_start, start_words), (off_end, end_words)];
        let words = words.into_iter().filter(|(frames, _)| *frames != 0.0);
        let words: Vec<_> = words.map(|(_, words)| words).collect();
        let words = words.join(" and ");
        if !may_trim {
            let shorter = if self.fits > 0.0 {
                format!(", or use duration {} or less", to_text(self.fits))
            } else {
                String::new()
            };
            return Err(format!(
                "a {}-frame overlapping transition needs {} frames of spare media on each side of the cut; {}. Fix: pass allowTrim: true on this set_transition to trim {words}{shorter}, or use transition.dip-to-black (it needs no spare media).",
                to_text(duration),
                to_text(self.half),
                self.what_is_missing(),
            ));
        }
        let least = 2.0 * duration;
        if item.duration - off_start < least || previous.duration - off_end < least {
            return Err(format!(
                "trimming {words} would leave a clip shorter than twice the transition ({} frames). Use a shorter transition or transition.dip-to-black.",
                to_text(least)
            ));
        }
        let trim = |item: &Item, edge: &str, frames: Frame| {
            let op = Fields::new()
                .text("op", "trim_item")
                .text("item", &item.id)
                .text("edge", edge)
                .number("frames", frames);
            (frames != 0.0).then(|| op.into_value())
        };
        let trims = [
            trim(previous, "end", off_end),
            trim(item, "start", off_start),
        ];
        Ok((trims.into_iter().flatten().collect(), words))
    }

    fn what_is_missing(&self) -> String {
        let mut missing = Vec::new();
        if self.missing_before > 0.0 {
            missing.push(format!(
                "\"{}\" has {} of media before its in-point ({} missing)",
                self.item.item.id,
                frames(self.has_before),
                to_text(self.missing_before)
            ));
        }
        if self.missing_after > 0.0 {
            missing.push(format!(
                "\"{}\" has {} after its out-point ({} missing)",
                self.previous.id,
                to_text(self.has_after),
                to_text(self.missing_after)
            ));
        }
        missing.join(" and ")
    }
}
