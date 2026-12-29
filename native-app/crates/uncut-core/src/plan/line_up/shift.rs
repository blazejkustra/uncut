//! Sounds without a picture: whole recordings are shifted to go along with the first.

use uncut_compat::number::round;
use uncut_model::{Edge, Frame, Item, Op, TrimItem};

use super::{Recording, SameSounds, speed_of};
use crate::arrange::{taken_ids, update_item};
use crate::plan::desk::{Desk, Spot};
use crate::plan::fields::move_to;
use crate::plan::lanes::Lanes;
use crate::plan::{Plan, Planned, Tracked};
use crate::same_sound::SameSound;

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
}

impl Desk {
    /// Moves sounds to where the first of them heard the same. What is in the way of one sends it
    /// to another track.
    pub(super) fn shift_to(
        &self,
        stays: &Recording,
        others: &[&Recording],
        heard: &SameSounds,
    ) -> Planned<Tracked> {
        let to = self.name(&stays.lead);
        let (mut landings, mut notes) = (Vec::new(), Vec::new());
        for recording in others {
            let name = self.name(&recording.lead);
            let same = heard.between(stays.media(), recording.media());
            let fit = self.fit(&stays.lead, &recording.lead, same.unwrap_or_default());
            let landed = self.land(&stays.lead, recording, &fit).ok_or_else(|| {
                format!("{name} ended before the timeline starts. Move {to} later first.")
            })?;
            let pace = same.unwrap_or_default().pace;
            if pace != 0.0 && fit.faster != 1.0 {
                notes.push(self.clock_note(&name, pace));
            }
            if fit.start < 0.0 {
                notes.push(format!(
                    "What {name} heard before the timeline starts was cut off."
                ));
            }
            landings.extend(landed);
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
        let what = match others {
            [one] => format!("{} is", self.name(&one.lead)),
            many => format!("{} recordings are", many.len()),
        };
        let already = if is_done { " already" } else { "" };
        notes.insert(0, format!("{what} lined up with {to}{already}."));
        Ok(Tracked {
            plan: Plan::new(ops, format!("Line up with {to} by sound")),
            note: Some(notes.join(" ")),
        })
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
            };
        }
        let middle = (from + duration / 2.0 * speed) / fps;
        Fit {
            start: round(frame_of(middle) - duration / 2.0),
            faster: 1.0,
        }
    }

    /// None when a part of it would be over before the timeline starts.
    fn land<'a>(
        &self,
        stays: &Spot,
        recording: &Recording<'a>,
        fit: &Fit,
    ) -> Option<Vec<Landing<'a>>> {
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
                let wanted = round(item.duration / fit.faster).max(1.0);
                let (set, duration) = self.at_pace(item, fit.faster, wanted, stays.item);
                landing.ops.push(update_item(&item.id, set));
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

    fn landing_ops(&self, landings: &[Landing]) -> Vec<Op> {
        let mut taken = taken_ids(self.project());
        let mut lanes = Lanes::new(&self.project().tracks);
        let ids = landings.iter().map(|it| it.spot.item.id.as_str());
        lanes.take_out(&ids.collect());
        let mut ops = Vec::new();
        for landing in landings {
            let item = landing.spot.item;
            let own = &landing.spot.track.id;
            let track =
                lanes.room_beside(own, (landing.start, landing.duration), &mut taken, &mut ops);
            let mut moves = landing.ops.clone();
            if track != *own || !landing.stays() {
                let elsewhere = (track != *own).then_some(track.as_str());
                moves.push(move_to(&item.id, elsewhere, landing.start));
            }
            ops.extend(Plan::new(moves, "").alone(&item.id).ops);
            let landed = Item {
                start: Some(landing.start),
                duration: landing.duration,
                ..Item::clone(item)
            };
            lanes.put(&track, None, landed);
        }
        ops
    }
}
