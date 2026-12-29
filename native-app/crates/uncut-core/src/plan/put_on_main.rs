use std::collections::HashSet;

use uncut_model::timeline::{fits_track, main_starts};
use uncut_model::{DeleteTrack, Frame, Id, Item, ItemType, Op, TrackKind};

use super::desk::{Desk, Spot};
use super::fields::{Fields, move_to, move_to_slot};
use super::lanes::Lanes;
use super::pairs::with_sound_pairs;
use super::room::{is_free, slot_at};
use super::{GONE, Plan, Planned, drop_transitions};
use crate::arrange::{link_set, taken_ids, unique_id, update_item};
use crate::links::link_names;

/// A picture put on the main track.
#[derive(Clone, Debug, PartialEq)]
pub struct PutOnMain {
    pub plan: Plan,
    /// The one that went there. For a sound of a take it's the take's picture.
    pub item: Id,
    pub index: usize,
    /// The parts of its take, now linked to it.
    pub linked: Vec<Id>,
}

impl Desk {
    /// Puts a picture from another track on the main one, at the cut nearest to where its middle is
    /// (or would be if it started at `frame`). The parts of its take that play exactly its stretch
    /// become linked to it and start where it does, on another track when theirs has no room. The
    /// track it leaves empty goes.
    pub fn put_on_main(&self, item: &str, frame: Option<Frame>) -> Planned<PutOnMain> {
        let found = self.find(item).ok_or(GONE)?;
        let main = self.project().main_track();
        let main = main.ok_or("This project has no main track.")?;
        if found.is_main() {
            return Err("It's already on the main track.".to_owned());
        }
        let spot = self.take_picture(found).ok_or_else(|| {
            let why = match found.item.item_type {
                ItemType::Captions => "Captions follow the speech: they stay on their own track.",
                _ => "A sound stays on an audio track: put its picture on the main track.",
            };
            why.to_owned()
        })?;
        spot.check_unlocked()?;
        if main.locked == Some(true) {
            return Err(format!(
                "The {} track is locked. Unlock it to add to it.",
                main.name
            ));
        }

        let picture = spot.item;
        let wanted = frame.filter(|frame| frame.is_finite());
        let wanted = wanted.map_or(spot.start, |frame| frame.max(0.0));
        let index = slot_at(&main.items, wanted + picture.duration / 2.0);
        let start = index.checked_sub(1).map_or(0.0, |before| {
            main_starts(&main.items)[before] + main.items[before].duration
        });
        let pushed = main.items.get(index).map(|item| &**item);
        let mut ops = drop_transitions(pushed);
        ops.push(move_to_slot(&picture.id, Some(&main.id), index));
        let own = leave_take(picture);
        if !own.is_empty() {
            ops.push(own.update(&picture.id));
        }

        let members = self.take_of(&spot);
        let (parts, rest): (Vec<_>, Vec<_>) = members
            .into_iter()
            .partition(|part| plays_with(part, &spot));
        let link = picture.link.clone();
        let link = link.unwrap_or_else(|| unique_id("link", &mut link_names(self.project())));
        let mut lanes = Lanes::new(&self.project().tracks);
        let moving = parts.iter().chain([&spot]);
        lanes.take_out(&moving.map(|spot| spot.item.id.as_str()).collect());
        let mut taken = taken_ids(self.project());
        for part in &parts {
            ops.extend(move_part(part, start, &link, &mut lanes, &mut taken));
        }
        let has_link = picture.link.as_ref().is_some_and(|link| !link.is_empty());
        if !parts.is_empty() && !has_link {
            ops.push(Fields::new().text("link", &link).update(&picture.id));
        }
        if let [alone] = &rest[..] {
            ops.push(Fields::new().null("group").update(&alone.item.id));
        }
        let left = lanes.find(&spot.track.id);
        if left.is_some_and(|track| track.items.is_empty()) {
            ops.push(DeleteTrack::new(spot.track.id.clone()).into());
        }

        let ops = with_sound_pairs(self.project(), ops, std::slice::from_ref(&picture.id));
        self.draft(&ops)?;
        let name = picture.name.as_ref().unwrap_or(&picture.id);
        Ok(PutOnMain {
            plan: Plan::new(ops, format!("Put {name} on Main")),
            item: picture.id.clone(),
            index,
            linked: parts.iter().map(|part| part.item.id.clone()).collect(),
        })
    }

    /// The picture that goes on the main track for an item: itself, or for an unlinked sound of a
    /// take its screen, else its camera, else its first picture.
    fn take_picture<'a>(&'a self, spot: Spot<'a>) -> Option<Spot<'a>> {
        if self.fits_main(spot.item) {
            return Some(spot);
        }
        if self.is_linked(&spot.item.id) {
            return None;
        }
        let pictures = self.take_of(&spot).into_iter();
        let pictures: Vec<_> = pictures
            .filter(|part| part.item.item_type == ItemType::Clip)
            .collect();
        let named = |word: &str| {
            let mut pictures = pictures.iter();
            pictures.find(|part| {
                let media = self.media_of(part.item).map(|media| &media.name);
                let mut names = [Some(&part.track.name), media].into_iter().flatten();
                names.any(|name| name.to_ascii_lowercase().contains(word))
            })
        };
        let picture = named("screen").or_else(|| named("camera"));
        picture.or(pictures.first()).copied()
    }

    fn fits_main(&self, item: &Item) -> bool {
        let main = self.project().main_track();
        main.is_some_and(|main| fits_track(item.item_type, main))
    }

    /// The others of an item's group beside the main track.
    fn take_of(&self, spot: &Spot) -> Vec<Spot<'_>> {
        let group = spot.item.group.as_ref().filter(|group| !group.is_empty());
        if group.is_none() {
            return Vec::new();
        }
        let is_part = |other: &Spot| {
            !other.is_main() && other.item.group.as_ref() == group && other.item.id != spot.item.id
        };
        self.spots().filter(is_part).collect()
    }
}

fn leave_take(picture: &Item) -> Fields {
    let is_set = |text: &Option<String>| text.as_ref().is_some_and(|text| !text.is_empty());
    Fields::new()
        .when(is_set(&picture.group), |fields| fields.null("group"))
        .when(is_set(&picture.linked_to), |fields| fields.null("linkedTo"))
}

/// Whether a part of a take plays exactly the stretch of its picture.
fn plays_with(part: &Spot, picture: &Spot) -> bool {
    matches!(part.item.item_type, ItemType::Audio | ItemType::Clip)
        && part.start == picture.start
        && part.item.duration == picture.item.duration
        && !part.is_locked()
}

/// Moves a part of a take to where its picture starts, and links it.
fn move_part(
    part: &Spot,
    start: Frame,
    link: &String,
    lanes: &mut Lanes,
    taken: &mut HashSet<Id>,
) -> Vec<Op> {
    let item = part.item;
    let mut ops = Vec::new();
    let has_room = |track: &_| is_free(track, start, item.duration);
    let is_free_there = lanes
        .find(&part.track.id)
        .is_some_and(|track| has_room(track));
    let target = if is_free_there {
        part.track.id.clone()
    } else {
        let kind = match item.item_type {
            ItemType::Audio => TrackKind::Audio,
            _ => TrackKind::Video,
        };
        let other = lanes.free(kind, start, item.duration);
        let other = other.map(|track| track.id.clone());
        other.unwrap_or_else(|| {
            let (op, id) = lanes.add(kind, taken);
            ops.push(op);
            id
        })
    };
    let track = (target != part.track.id).then_some(target.as_str());
    ops.push(move_to(&item.id, track, start));
    let mut set = link_set(Some(link), item);
    let linked_to = set.shift_remove("linkedTo");
    set.insert("group".to_owned(), serde_json::Value::Null);
    set.extend(linked_to.map(|none| ("linkedTo".to_owned(), none)));
    ops.push(update_item(&item.id, set));
    let moved = Item {
        start: Some(start),
        ..Item::clone(item)
    };
    lanes.put(&target, None, moved);
    ops
}
