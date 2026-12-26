use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use serde_json::Value;
use uncut_compat::json::stringify;
use uncut_compat::number::to_text;
use uncut_model::timeline::{fits_track, resolve_starts};
use uncut_model::{Frame, Id, Item, ItemType, JsonField, Problem, Project, Track, TrackKind};

use super::placement::{Handles, free_from, fresh_id, other_free_track};
use super::project_after;
use crate::arrange::taken_ids;
use crate::plan::desk::{Desk, Spot};
use crate::plan::fields::Fields;
use crate::plan::room::span_of;

const TRACKS_NAMED: usize = 6;
const MEDIA_NAMED: usize = 10;

/// A problem of a refused edit, with what would do instead.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FixedProblem {
    pub problem: Problem,
    pub fix: Option<String>,
}

impl FixedProblem {
    pub fn to_value(&self) -> Value {
        let mut value = self.problem.to_value();
        if let Some(fix) = &self.fix {
            value["fix"] = fix.as_str().into();
        }
        value
    }
}

/// Every problem of a refused edit with a fix the agent can use as it is: a free frame or track, a
/// free id, the frames a transition lacks. `project` is the one before the edit.
pub fn refusal_fixes(
    project: &Arc<Project>,
    ops: &[Value],
    problems: &[Problem],
) -> Vec<FixedProblem> {
    let before = Desk::new(Arc::clone(project));
    let after = Desk::new(project_after(project, ops));
    let refused = Refused {
        starts: resolve_starts(&after.project().tracks),
        starts_before: resolve_starts(&before.project().tracks),
        taken: taken_ids(after.project()),
        before: &before,
        after: &after,
    };
    let fixed = problems.iter().map(|problem| {
        let problem = refused.about_the_placed_one(problem);
        FixedProblem {
            fix: refused.fix(&problem),
            problem,
        }
    });
    fixed.collect()
}

/// An edit that was refused: the project before it, and with it done all the same.
struct Refused<'a> {
    before: &'a Desk,
    after: &'a Desk,
    starts: HashMap<&'a str, Frame>,
    starts_before: HashMap<&'a str, Frame>,
    taken: HashSet<Id>,
}

impl<'a> Refused<'a> {
    /// An overlap is a problem of the later item. The fix is for the one that the edit put there.
    fn about_the_placed_one(&self, problem: &Problem) -> Problem {
        let mut problem = problem.clone();
        let other = quoted_after(&problem.message, "overlaps");
        let Some(other) = other.filter(|_| problem.code == "overlap") else {
            return problem;
        };
        if !self.has_changed(last_id(&problem.path)) && self.has_changed(other) {
            let folder = problem.path.rfind('/').map_or(0, |slash| slash + 1);
            problem.path = format!("{}{other}", &problem.path[..folder]);
        }
        problem
    }

    /// Whether the edit added, moved or resized an item.
    fn has_changed(&self, item: &str) -> bool {
        let (Some(was), Some(is)) = (self.before.find(item), self.after.find(item)) else {
            return true;
        };
        was.track.id != is.track.id
            || self.starts_before.get(item) != self.starts.get(item)
            || was.item.duration != is.item.duration
    }

    fn fix(&self, problem: &Problem) -> Option<String> {
        let fixed = |fix: &str| Some(fix.to_owned());
        let id = last_id(&problem.path);
        let spot = self.after.find(id);
        match problem.code {
            "overlap" => Some(self.free_place(&spot?)),
            "duplicate-id" => {
                let id = quoted_after(&problem.message, "id").unwrap_or(id);
                Some(format!("Use the id \"{}\".", fresh_id(id, &self.taken)))
            }
            "transition-handles" => self.spare_media(&spot?),
            "transition-too-long" => longest_transition(&spot?),
            "transition-first" => fixed(
                "Put the transition on the second or a later item of the main track (it goes into that item from the one before).",
            ),
            "transition-gap" => fixed(
                "The item has a gap before it: remove the gap (update_item set gap null) to put a transition there.",
            ),
            "gap-track" => {
                fixed("Only main-track items take a gap; give a free-track item a start instead.")
            }
            "transition-track" => fixed(
                "Only main-track items take transitions; animate an overlay in and out with its animation instead.",
            ),
            "item-track-kind" => Some(self.fitting_tracks(spot?.item.item_type)),
            "missing-start" => {
                let track = spot?.track;
                let others = track.items.iter().filter(|other| other.id != id);
                let end = others.map(|other| span_of(other).1).fold(0.0, f64::max);
                Some(format!(
                    "Give it a start frame; {} is free after the last item on \"{}\".",
                    to_text(end),
                    track.id
                ))
            }
            "main-item-start" => fixed(
                "Drop start: main-track items play in order; pass index on insert_item or move_item instead, and gap (empty frames before the item) to leave space.",
            ),
            "unknown-media" => Some(self.known_media()),
            "media-range" => longest_from_media(spot?.item, &problem.message),
            "fade-too-long" => Some(format!(
                "fadeIn plus fadeOut must be at most {} frames.",
                to_text(spot?.item.duration)
            )),
            "animation-too-long" => Some(format!(
                "Make the animation at most {} frames.",
                to_text(spot?.item.duration)
            )),
            _ => None,
        }
    }

    fn free_place(&self, spot: &Spot<'a>) -> String {
        let (item, track) = (spot.item, spot.track);
        let start = self.starts.get(item.id.as_str()).copied().unwrap_or(0.0);
        let (free, after) = free_from(track, start, item.duration, Some(&item.id));
        let after = after.map(|after| format!(" (right after \"{after}\")"));
        let project = self.after.project();
        let other = other_free_track(project, track, start, item.duration, Some(&item.id));
        let other = other.map_or_else(
            || ", or a new track".to_owned(),
            |other| {
                format!(
                    ", or track \"{}\" (free at {}–{})",
                    other.id,
                    to_text(start),
                    to_text(start + item.duration)
                )
            },
        );
        format!(
            "Use start {} on \"{}\"{}{other}. place_item with place \"after\", \"free-track\" or \"ripple\" does it in one op.",
            to_text(free),
            track.id,
            after.unwrap_or_default()
        )
    }

    fn spare_media(&self, spot: &Spot) -> Option<String> {
        let transition = spot.item.transition_in.as_ref()?;
        let id = &spot.item.id;
        let handles = Handles::new(self.after, id, &transition.module, transition.duration)?;
        let mut missing = Vec::new();
        if handles.missing_before > 0.0 {
            let frames = to_text(handles.missing_before);
            missing.push(format!("{frames} frames before \"{id}\"'s in-point"));
        }
        if handles.missing_after > 0.0 {
            missing.push(format!(
                "{} after \"{}\"'s out-point",
                to_text(handles.missing_after),
                handles.previous.id
            ));
        }
        let shorter = if handles.fits > 0.0 {
            format!(", use duration {} or less", to_text(handles.fits))
        } else {
            String::new()
        };
        Some(format!(
            "It lacks {}. Pass allowTrim: true on the set_transition to trim them{shorter}, or use transition.dip-to-black (no spare media needed).",
            missing.join(" and ")
        ))
    }

    fn fitting_tracks(&self, item_type: ItemType) -> String {
        let kind = match item_type {
            ItemType::Text | ItemType::Captions => TrackKind::Text,
            ItemType::Audio => TrackKind::Audio,
            _ => TrackKind::Video,
        };
        let fits = |track: &&Arc<Track>| {
            let is_fit = if track.is_main() {
                fits_track(item_type, track)
            } else {
                track.kind == kind
            };
            is_fit && track.locked != Some(true)
        };
        let tracks = self.after.project().tracks.iter().filter(fits);
        let tracks: Vec<_> = tracks.map(|track| track.id.as_str()).collect();
        if tracks.is_empty() {
            return format!("Add a {kind} track first (add_track) and put it there.");
        }
        let main = if kind == TrackKind::Video || item_type == ItemType::Text {
            "the main track or "
        } else {
            ""
        };
        let named = tracks[..tracks.len().min(TRACKS_NAMED)].join(", ");
        format!("A {item_type} item goes on {main}a {kind} track: {named}.")
    }

    fn known_media(&self) -> String {
        let media = &self.after.project().media;
        if media.is_empty() {
            return "The project has no media yet: media_import or media_search first.".to_owned();
        }
        let ids = media
            .iter()
            .take(MEDIA_NAMED)
            .map(|media| media.id.as_str());
        let ids: Vec<_> = ids.collect();
        let more = match media.len().saturating_sub(MEDIA_NAMED) {
            0 => String::new(),
            more => format!(" and {more} more"),
        };
        format!("Media ids in the project: {}{more}.", ids.join(", "))
    }
}

fn last_id(path: &str) -> &str {
    let mut parts = path.split('/').filter(|part| !part.is_empty());
    parts.next_back().unwrap_or_default()
}

/// What stands in quotes after a word of a message.
fn quoted_after<'a>(message: &'a str, word: &str) -> Option<&'a str> {
    let start = message.find(&format!("{word} \""))? + word.len() + 2;
    let end = message[start..].find('"')?;
    Some(&message[start..start + end]).filter(|quoted| !quoted.is_empty())
}

fn longest_transition(spot: &Spot) -> Option<String> {
    let previous = spot.previous()?;
    let (before, after) = (previous.duration, spot.item.duration);
    let most = (f64::min(before, after) / 2.0).floor();
    Some(format!(
        "At most {} frames fits between \"{}\" ({}) and \"{}\" ({}).",
        to_text(most),
        previous.id,
        to_text(before),
        spot.item.id,
        to_text(after)
    ))
}

/// The message says how long the media is: "has 300 frames".
fn longest_from_media(item: &Item, message: &str) -> Option<String> {
    let frames = message.split("has ").skip(1).find_map(|rest| {
        let digits = rest.split(|letter: char| !letter.is_ascii_digit()).next()?;
        digits.parse::<f64>().ok()
    })?;
    let from = item.in_frame.unwrap_or(0.0);
    let longest = item.local_frame(frames - from).floor().max(1.0);
    Some(format!(
        "Make it at most {} frames long from in {}, or set hold: true (freeze the last frame) or loop: true.",
        to_text(longest),
        to_text(from)
    ))
}

/// What an edit does, for the agent to look at first: items added, removed, moved or changed, and
/// tracks and media added or removed.
pub fn project_diff(before: &Project, after: &Project) -> Value {
    let was = Placements::new(before);
    let is = Placements::new(after);
    let added = is
        .not_in(&was)
        .map(|placement| placement.span().into_value());
    let removed = was
        .not_in(&is)
        .map(|placement| placement.span().into_value());
    let mut moved = Vec::new();
    let mut changed = Vec::new();
    for new in &is.all {
        let Some(old) = was.of(&new.item.id) else {
            continue;
        };
        if old.track != new.track || old.start != new.start {
            let from = Fields::new()
                .text("track", old.track)
                .number("start", old.start);
            moved.push(new.span().value("from", from.into_value()).into_value());
        } else if !is_same(old.item, new.item) {
            changed.push(Value::from(new.item.id.as_str()));
        }
    }
    let track_ids = |project: &Project| {
        project
            .tracks
            .iter()
            .map(|track| track.id.clone())
            .collect()
    };
    let media_ids =
        |project: &Project| project.media.iter().map(|media| media.id.clone()).collect();
    let (tracks_before, tracks_after): (Vec<_>, Vec<_>) = (track_ids(before), track_ids(after));
    let (media_before, media_after): (Vec<_>, Vec<_>) = (media_ids(before), media_ids(after));
    let parts = [
        ("added", added.collect()),
        ("removed", removed.collect()),
        ("moved", moved),
        ("changed", changed),
        ("tracksAdded", missing_from(&tracks_before, &tracks_after)),
        ("tracksRemoved", missing_from(&tracks_after, &tracks_before)),
        ("mediaAdded", missing_from(&media_before, &media_after)),
        ("mediaRemoved", missing_from(&media_after, &media_before)),
    ];
    let parts = parts.into_iter().filter(|(_, values)| !values.is_empty());
    let diff = parts.fold(Fields::new(), |diff, (name, values)| {
        diff.value(name, Value::Array(values))
    });
    diff.into_value()
}

fn is_same(one: &Arc<Item>, other: &Arc<Item>) -> bool {
    Arc::ptr_eq(one, other) || stringify(&one.to_value()) == stringify(&other.to_value())
}

/// The ids of `all` that `ids` doesn't have.
fn missing_from(ids: &[Id], all: &[Id]) -> Vec<Value> {
    let ids: HashSet<_> = ids.iter().collect();
    let missing = all.iter().filter(|id| !ids.contains(id));
    missing.map(|id| Value::from(id.as_str())).collect()
}

struct Placement<'a> {
    item: &'a Arc<Item>,
    track: &'a str,
    start: Frame,
}

impl Placement<'_> {
    fn span(&self) -> Fields {
        Fields::new()
            .text("id", &self.item.id)
            .text("type", &self.item.item_type.to_string())
            .text("track", self.track)
            .number("start", self.start)
            .number("end", self.start + self.item.duration)
    }
}

/// Where every item of a project is.
struct Placements<'a> {
    all: Vec<Placement<'a>>,
    by_id: HashMap<&'a str, usize>,
}

impl<'a> Placements<'a> {
    fn new(project: &'a Project) -> Self {
        let starts = resolve_starts(&project.tracks);
        let mut all: Vec<Placement> = Vec::new();
        let mut by_id = HashMap::new();
        for track in &project.tracks {
            for item in &track.items {
                by_id.insert(item.id.as_str(), all.len());
                all.push(Placement {
                    item,
                    track: &track.id,
                    start: starts.get(item.id.as_str()).copied().unwrap_or(0.0),
                });
            }
        }
        Self { all, by_id }
    }

    fn of(&self, item: &str) -> Option<&Placement<'a>> {
        self.by_id.get(item).map(|index| &self.all[*index])
    }

    fn not_in(&self, other: &Self) -> impl Iterator<Item = &Placement<'a>> {
        let missing = |placement: &&Placement| other.of(&placement.item.id).is_none();
        self.all.iter().filter(missing)
    }
}
