//! Recordings of the same thing: lining them up by what they heard, and keeping the best sound.

mod use_sound;

use std::collections::{HashMap, HashSet};

use uncut_compat::number::{round, to_fixed};
use uncut_model::timeline::gap_of;
use uncut_model::{Edge, Frame, Id, Item, ItemType, MediaKind, Op, TrimItem};

pub use self::use_sound::SoundToUse;
use super::desk::{Desk, Spot, home_kind};
use super::fields::{Fields, move_to};
use super::labels::item_name;
use super::lanes::Lanes;
use super::{Plan, Planned, Tracked, drop_transitions};
use crate::arrange::{Retiming, retime_set, taken_ids, update_item};
use crate::same_sound::SameSound;
use crate::sound::sound_media;
use crate::source::Stock;

/// How the times of recordings go with those of the one that stays, by their media. One that isn't
/// certain to have heard the same isn't in it.
pub type SameSounds = HashMap<Id, SameSound>;

/// A clock that runs a little fast is made up for by less than this. Any other speed is on purpose.
const NEAR_NORMAL: f64 = 0.002;

const TOO_FEW: &str = "Select two or more clips or sounds of the same thing first.";

/// Items that are linked, seen as one recording.
struct Recording<'a> {
    /// The one that is listened to.
    lead: Spot<'a>,
    members: Vec<Spot<'a>>,
}

impl Recording<'_> {
    fn media(&self) -> &str {
        self.lead.item.media.as_deref().unwrap_or_default()
    }

    fn is_on_main(&self) -> bool {
        self.members.iter().any(Spot::is_main)
    }

    fn shares_time_with(&self, other: &Self) -> bool {
        self.lead.start < other.lead.end() && other.lead.start < self.lead.end()
    }
}

/// An item of a recording where it is going to play.
struct Landing<'a> {
    spot: Spot<'a>,
    start: Frame,
    duration: Frame,
    /// What changes about it besides its place.
    ops: Vec<Op>,
}

impl Landing<'_> {
    fn stays(&self) -> bool {
        self.ops.is_empty() && self.start == self.spot.start
    }
}

/// How a recording has to play to go along with the one that stays.
struct Fit {
    start: Frame,
    /// By this its speed changes. 1 when its clock runs alike.
    faster: f64,
    /// What its clock lost until its end, in seconds. Below 0 it gained.
    lost: f64,
}

impl Desk {
    /// Whether these are two or more recordings, which might be of the same thing.
    pub fn can_line_up(&self, items: &[Id]) -> bool {
        self.recordings(items).is_ok()
    }

    /// The media to listen to: first that of the recording that stays.
    pub fn sounds_to_hear(&self, items: &[Id]) -> Result<Vec<Id>, String> {
        let (stays, others) = self.recordings(items)?;
        let mut media = vec![stays.media().to_owned()];
        for recording in std::iter::once(&stays).chain(&others) {
            recording.check_speed(self)?;
            if !media.iter().any(|known| known == recording.media()) {
                media.push(recording.media().to_owned());
            }
        }
        for spot in others.iter().flat_map(|recording| &recording.members) {
            if spot.is_locked() {
                let name = self.name(spot);
                return Err(format!("{name} is locked. Unlock it to line it up."));
            }
        }
        Ok(media)
    }

    /// Moves recordings to where the same sound is at the same time. The first one on the main
    /// track stays, else the earliest. What is in the way of one sends it to another track.
    pub fn line_up(&self, items: &[Id], heard: &SameSounds) -> Planned<Tracked> {
        self.sounds_to_hear(items)?;
        let (stays, others) = self.recordings(items)?;
        let to = self.name(&stays.lead);
        let mut landings = Vec::new();
        let (mut lined_up, mut unsure, mut notes) = (Vec::new(), Vec::new(), Vec::new());
        for recording in &others {
            let name = self.name(&recording.lead);
            let same = match recording.media() == stays.media() {
                true => Some(SameSound::default()),
                false => heard.get(recording.media()).copied(),
            };
            let Some(same) = same else {
                unsure.push(name);
                continue;
            };
            let fit = self.fit(&stays.lead, &recording.lead, same);
            let landed = self.land(recording, &fit).ok_or_else(|| {
                format!("{name} ended before the timeline starts. Move {to} later first.")
            })?;
            notes.extend(self.clock_note(&name, &recording.lead, &fit));
            if fit.start < 0.0 {
                notes.push(format!(
                    "What {name} heard before the timeline starts was cut off."
                ));
            }
            landings.extend(landed);
            lined_up.push(name);
        }
        if lined_up.is_empty() {
            return Err(match others.len() {
                1 => "These two don't share a sound, so nothing was moved.".to_owned(),
                _ => format!("None of these share a sound with {to}, so nothing was moved."),
            });
        }

        let is_done = landings.iter().all(Landing::stays);
        let ops = if is_done {
            Vec::new()
        } else {
            self.landing_ops(&landings)
        };
        let after = Self::new(self.draft(&ops)?);
        let is_there = |landing: &Landing| {
            let now = after.find(&landing.spot.item.id);
            now.is_some_and(|now| now.start == landing.start)
        };
        if !landings.iter().all(is_there) {
            return Err("There's no room to line them up. Move what is around them first.".into());
        }
        let what = match &lined_up[..] {
            [one] => format!("{one} is"),
            many => format!("{} recordings are", many.len()),
        };
        let already = if is_done { " already" } else { "" };
        notes.insert(0, format!("{what} lined up with {to}{already}."));
        notes.extend(match &unsure[..] {
            [] => None,
            [one] => Some(format!(
                "{one} doesn't share a sound with them, so it stayed."
            )),
            many => Some(format!(
                "{} don't share a sound with them, so they stayed.",
                many.join(" and ")
            )),
        });
        Ok(Tracked {
            plan: Plan::new(ops, format!("Line up with {to} by sound")),
            note: Some(notes.join(" ")),
        })
    }

    /// `sound`: the recording that is heard from then on.
    pub(super) fn line_up_and_use(
        &self,
        items: &[Id],
        heard: &SameSounds,
        sound: Option<&str>,
    ) -> Planned<Tracked> {
        let mut lined_up = self.line_up(items, heard)?;
        if let Some(sound) = sound {
            let after = Self::new(self.draft(&lined_up.plan.ops)?);
            let used = after.use_sound_of(items, sound)?;
            lined_up.plan.ops.extend(used.plan.ops);
            let notes = lined_up.note.into_iter().chain(used.note);
            lined_up.note = Some(notes.collect::<Vec<_>>().join(" "));
        }
        Ok(lined_up)
    }

    /// The recordings that these items belong to: the one that stays and the others, in the order
    /// of the timeline. Pieces of the one that stays aren't moved off the main track.
    fn recordings(&self, items: &[Id]) -> Result<(Recording<'_>, Vec<Recording<'_>>), String> {
        let mut recordings = self.all_recordings(items)?;
        let stays = recordings.remove(0);
        recordings.retain(|it| it.media() != stays.media() || !it.is_on_main());
        if recordings.is_empty() {
            return Err(TOO_FEW.to_owned());
        }
        Ok((stays, recordings))
    }

    /// The one that stays first. At least one.
    fn all_recordings(&self, items: &[Id]) -> Result<Vec<Recording<'_>>, String> {
        let mut seen = HashSet::new();
        let mut recordings = Vec::new();
        for spot in self.find_all(items) {
            let members = std::iter::once(spot).chain(self.mates(&spot.item.id));
            let members = members.filter(|it| {
                matches!(it.item.item_type, ItemType::Clip | ItemType::Audio)
                    && seen.insert(it.item.id.clone())
            });
            let members: Vec<_> = members.collect();
            if members.is_empty() {
                continue;
            }
            let lead = self.lead(&members).ok_or_else(|| {
                format!("{} has no sound to line it up by.", self.name(&members[0]))
            })?;
            recordings.push(Recording { lead, members });
        }
        recordings.sort_by_key(Recording::rank);
        if recordings.is_empty() {
            return Err(TOO_FEW.to_owned());
        }
        Ok(recordings)
    }

    fn lead<'a>(&self, members: &[Spot<'a>]) -> Option<Spot<'a>> {
        let heard = members.iter().filter(|member| self.has_sound(member.item));
        let lead = heard.min_by_key(|it| (!it.is_main(), it.item.item_type != ItemType::Clip));
        lead.copied()
    }

    fn name(&self, spot: &Spot) -> String {
        item_name(self.project(), spot.item)
    }

    /// Whether its media has a sound, whatever the item does with it.
    fn has_sound(&self, item: &Item) -> bool {
        let loud = Item {
            mute: None,
            ..item.clone()
        };
        sound_media(self.project(), &loud).is_some()
    }

    fn fit(&self, stays: &Spot, lead: &Spot, same: SameSound) -> Fit {
        let fps = self.fps();
        let speed = speed_of(lead.item);
        let from = lead.item.in_frame.unwrap_or(0.0);
        let frame_of = |seconds: f64| {
            let played = same.at(seconds) * fps - stays.item.in_frame.unwrap_or(0.0);
            stays.start + played / speed_of(stays.item)
        };
        let faster = speed_of(stays.item) / (1.0 + same.pace) / speed;
        let duration = lead.item.duration;
        if (duration * (faster - 1.0)).abs() >= 1.0 {
            return Fit {
                start: round(frame_of(from / fps)),
                faster,
                lost: same.pace * duration * speed / fps,
            };
        }
        let middle = (from + duration / 2.0 * speed) / fps;
        Fit {
            start: round(frame_of(middle) - duration / 2.0),
            faster: 1.0,
            lost: 0.0,
        }
    }

    /// None when a part of it would be over before the timeline starts.
    fn land<'a>(&self, recording: &Recording<'a>, fit: &Fit) -> Option<Vec<Landing<'a>>> {
        let landed = recording.members.iter().map(|spot| {
            let item = spot.item;
            let after_lead = spot.start - recording.lead.start;
            let start = fit.start + round(after_lead / fit.faster);
            let mut landing = Landing {
                spot: *spot,
                start: start.max(0.0),
                duration: item.duration,
                ops: Vec::new(),
            };
            if fit.faster != 1.0 && self.has_time(item) {
                let (op, duration) = self.at_pace(item, fit.faster);
                landing.ops.push(op);
                landing.duration = duration;
            }
            if start < 0.0 {
                landing.duration += start;
                landing
                    .ops
                    .push(TrimItem::new(item.id.clone(), Edge::Start, -start).into());
            }
            (landing.duration >= 1.0).then_some(landing)
        });
        landed.collect()
    }

    fn has_time(&self, item: &Item) -> bool {
        let media = self.media_of(item);
        media.is_some_and(|media| media.kind != MediaKind::Image)
    }

    /// The same part of the media at the pace of another clock. That changes the pitch by less
    /// than anybody hears, and keeping it would cost some of the sound.
    fn at_pace(&self, item: &Item, faster: f64) -> (Op, Frame) {
        const STEPS: f64 = 1e7;
        let old = speed_of(item);
        let new = round(old * faster * STEPS) / STEPS;
        let from = item.in_frame.unwrap_or(0.0);
        let wanted = round(item.duration * old / new).max(1.0);
        let (starts, duration) = Stock::of(self.project(), item).fit(from, new, wanted);
        let set = Fields::new()
            .number("speed", new)
            .flag("keepPitch", false)
            .when(starts != from, |fields| fields.number("in", starts))
            .when(item.speed_span.is_some(), |fields| fields.null("speedSpan"));
        let to = Retiming {
            duration,
            ratio: old / new,
            fps: self.fps(),
        };
        let set = retime_set(item, set.into_object(), to);
        (update_item(&item.id, set), duration)
    }

    fn clock_note(&self, name: &str, lead: &Spot, fit: &Fit) -> Option<String> {
        if fit.faster == 1.0 {
            return None;
        }
        let seconds = lead.item.duration / self.fps();
        let length = match seconds {
            seconds if seconds < 100.0 => format!("{} s", to_fixed(seconds, 0)),
            seconds => format!("{} min", to_fixed(seconds / 60.0, 0)),
        };
        let lost = if fit.lost > 0.0 { "lost" } else { "gained" };
        let by = to_fixed(fit.lost.abs(), 2);
        Some(format!(
            "The clock that recorded {name} {lost} {by} s in {length}, so its speed was adjusted."
        ))
    }

    fn landing_ops(&self, landings: &[Landing]) -> Vec<Op> {
        let tracks = &self.project().tracks;
        let mut taken = taken_ids(self.project());
        let mut lanes = Lanes::new(tracks);
        let ids = landings.iter().map(|it| it.spot.item.id.as_str());
        lanes.take_out(&ids.collect());
        let gaps = self.gaps_on_main(landings);
        let mut ops = self.cuts_that_end(landings, &gaps);

        let (at_home, away): (Vec<_>, Vec<_>) = landings.iter().partition(|landing| {
            let is_free = lanes.is_free(&landing.spot.track.id, landing.start, landing.duration);
            landing.stays() || !landing.spot.is_main() && is_free
        });
        for landing in at_home.into_iter().chain(away) {
            let item = landing.spot.item;
            let mut own = landing.ops.clone();
            let mut track = landing.spot.track.id.clone();
            if let Some(gap) = gaps.get(item.id.as_str()) {
                if *gap != gap_of(item) {
                    own.push(Fields::new().positive("gap", *gap).update(&item.id));
                }
            } else {
                if landing.spot.is_main() || !lanes.is_free(&track, landing.start, landing.duration)
                {
                    let (new, id) = other_track(&mut lanes, landing, &mut taken);
                    ops.extend(new);
                    track = id;
                }
                let is_elsewhere = track != landing.spot.track.id;
                if is_elsewhere || !landing.stays() {
                    let track = is_elsewhere.then_some(track.as_str());
                    own.push(move_to(&item.id, track, landing.start));
                }
            }
            ops.extend(Plan::new(own, "").alone(&item.id).ops);
            let landed = Item {
                start: Some(landing.start),
                duration: landing.duration,
                ..Item::clone(item)
            };
            lanes.put(&track, None, landed);
        }
        ops
    }

    /// The gaps before those that can stay on the main track, where nothing that isn't lined up
    /// moves with them: later clips of the same camera most of all.
    fn gaps_on_main<'a>(&self, landings: &'a [Landing]) -> HashMap<&'a str, Frame> {
        let mut gaps = HashMap::new();
        let Some(lane) = self.main_lane() else {
            return gaps;
        };
        let spots: Vec<_> = self.spots_on(lane).collect();
        let landing_of = |spot: &Spot| landings.iter().find(|it| it.spot.item.id == spot.item.id);
        let last_other = spots.iter().rposition(|spot| landing_of(spot).is_none());
        let mut end = 0.0;
        for (index, spot) in spots.iter().enumerate() {
            let usual = end + gap_of(spot.item);
            let Some(landing) = landing_of(spot) else {
                end = usual + spot.item.duration;
                continue;
            };
            let is_last = last_other.is_none_or(|last| last < index);
            if landing.start == usual || is_last && landing.start >= end {
                gaps.insert(landing.spot.item.id.as_str(), landing.start - end);
                end = landing.start + landing.duration;
            }
        }
        gaps
    }

    /// Takes the transitions away that lose the clip before them or get a gap there.
    fn cuts_that_end(&self, landings: &[Landing], gaps: &HashMap<&str, Frame>) -> Vec<Op> {
        let on_main = landings.iter().filter(|landing| landing.spot.is_main());
        let lost = on_main.flat_map(|landing| {
            let is_kept = gaps.get(landing.spot.item.id.as_str()) == Some(&0.0);
            let own = (!is_kept).then_some(landing.spot.item);
            let next = (!is_kept).then(|| landing.spot.next()).flatten();
            own.into_iter().chain(next)
        });
        drop_transitions(lost.map(|item| &**item))
    }
}

impl<'a> Recording<'a> {
    /// The one that stays has the lowest.
    fn rank(&self) -> (bool, i64) {
        (!self.is_on_main(), self.lead.start as i64)
    }

    fn check_speed(&self, desk: &Desk) -> Result<(), String> {
        let item = self.lead.item;
        let is_plain = item.speed_curve().is_none()
            && !item.is_reversed()
            && item.reverse != Some(true)
            && item.loops != Some(true)
            && (speed_of(item) - 1.0).abs() <= NEAR_NORMAL;
        if is_plain {
            return Ok(());
        }
        let name = desk.name(&self.lead);
        Err(format!(
            "{name} doesn't play at its normal speed. Set that back to line it up by its sound."
        ))
    }

    /// Its items that are heard, or would be. A clip whose sound lies apart isn't among them.
    fn sounds(&self) -> Vec<Spot<'a>> {
        let is_sound = |it: &&Spot| {
            it.item.item_type == ItemType::Audio && it.item.media == self.lead.item.media
        };
        let apart: Vec<_> = self.members.iter().filter(is_sound).copied().collect();
        if apart.is_empty() {
            vec![self.lead]
        } else {
            apart
        }
    }
}

/// A track with room for what has none on its own, and the op that adds it when it is new.
fn other_track(lanes: &mut Lanes, landing: &Landing, taken: &mut HashSet<Id>) -> (Option<Op>, Id) {
    let Landing {
        spot,
        start,
        duration,
        ..
    } = landing;
    let free = match spot.is_main() {
        true => lanes.free(home_kind(spot.item.item_type), *start, *duration),
        false => lanes.next_free(&spot.track.id, *start, *duration),
    };
    if let Some(track) = free {
        return (None, track.id.clone());
    }
    let (op, id) = lanes.add_beside(&spot.track.id, taken);
    (Some(op), id)
}

fn speed_of(item: &Item) -> f64 {
    item.speed.unwrap_or(1.0)
}

#[cfg(test)]
mod tests;
