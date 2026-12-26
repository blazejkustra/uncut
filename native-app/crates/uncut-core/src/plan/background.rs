use uncut_model::timeline::main_end;
use uncut_model::{Frame, Id, Item, ItemType, MediaKind, Object, Track, TrackKind};

use super::add::DefaultLengths;
use super::desk::{Desk, Spot};
use super::fields::{Fields, NewTrack};
use super::room::{free_name, is_free};
use super::{Plan, Planned};
use crate::arrange::{taken_ids, unique_id};
use crate::component::SOLID;

/// An element put on the timeline.
#[derive(Clone, Debug, PartialEq)]
pub struct Added {
    pub plan: Plan,
    pub item: Id,
    pub start: Frame,
}

impl Desk {
    /// Whether a background can go behind an item: one with a picture.
    pub fn can_go_behind(&self, item: &str) -> bool {
        let spot = self.find(item);
        let spot = spot.filter(|spot| spot.track.kind != TrackKind::Audio);
        spot.is_some_and(|spot| match spot.item.item_type {
            ItemType::Clip => {
                let media = self.media_of(spot.item);
                media.is_none_or(|media| media.kind != MediaKind::Audio)
            }
            ItemType::Text | ItemType::Graphic | ItemType::Component => true,
            _ => false,
        })
    }

    /// Adds a background with these colours. Behind an item it lasts as long as the item, on the
    /// video track right under it. Without one it goes under the whole edit when the playhead is
    /// over the footage, and else from the playhead to the end: on the main track when it would
    /// start right where that ends.
    pub fn add_background(
        &self,
        props: &Object,
        playhead: Frame,
        behind: Option<&str>,
        lengths: DefaultLengths,
    ) -> Planned<Added> {
        let behind = behind.filter(|item| self.can_go_behind(item));
        let behind = behind.and_then(|item| self.find(item));
        let main_lane = self.main_lane();
        let main_lane = main_lane.ok_or("This project has no main track.")?;
        let main = &self.project().tracks[main_lane];
        let (start, duration) = self.background_stretch(playhead, behind.as_ref(), lengths);
        let mut taken = taken_ids(self.project());
        let id = unique_id("background", &mut taken);
        let card = |track: &str, start: Option<Frame>| {
            Fields::new()
                .text("id", &id)
                .text("type", "component")
                .text("component", SOLID)
                .number("duration", duration)
                .value("props", props.clone().into())
                .when(start.is_some(), |fields| {
                    fields.number("start", start.unwrap_or_default())
                })
                .insert_on(track)
        };

        let follows_main = start == main_end(self.project()) && main.locked != Some(true);
        let above_main = behind.filter(|spot| !spot.is_main());
        let is_card = follows_main
            && match (&behind, &above_main) {
                (None, _) => true,
                (_, Some(spot)) => spot.lane + 1 == main_lane,
                _ => false,
            };
        if is_card {
            return Ok(Added {
                plan: Plan::new(vec![card(&main.id, None)], "Add a background"),
                item: id.clone(),
                start,
            });
        }

        let has_room = |track: &Track| {
            track.kind == TrackKind::Video
                && !track.is_main()
                && track.locked != Some(true)
                && is_free(track, start, duration)
        };
        let lane = above_main.map_or(main_lane, |spot| spot.lane) + 1;
        let mut under = self.project().tracks[lane..].iter();
        let under = match above_main {
            Some(_) => under.next().filter(|track| has_room(track)),
            None => under.find(|track| has_room(track)),
        };
        let mut ops = Vec::new();
        let track = under.map(|track| track.id.clone());
        let track = track.unwrap_or_else(|| {
            let names = self
                .project()
                .tracks
                .iter()
                .map(|track| track.name.as_str());
            let new = NewTrack {
                id: unique_id("background-track", &mut taken),
                kind: TrackKind::Video,
                name: free_name(names, "Background"),
            };
            ops.push(new.at(lane));
            new.id
        });
        ops.push(card(&track, Some(start)));
        let summary = match &behind {
            Some(spot) => format!("Add a background behind {}", name_or_id(spot.item)),
            None => "Add a background".to_owned(),
        };
        Ok(Added {
            plan: Plan::new(ops, summary),
            item: id.clone(),
            start,
        })
    }

    fn background_stretch(
        &self,
        playhead: Frame,
        behind: Option<&Spot>,
        lengths: DefaultLengths,
    ) -> (Frame, Frame) {
        if let Some(spot) = behind {
            return (spot.start, spot.item.duration);
        }
        let at = playhead.floor().max(0.0);
        let end = self.end();
        if at < main_end(self.project()) {
            return (0.0, end);
        }
        (at, f64::max(lengths.text_frames(self.fps()), end - at))
    }

    /// Where the last item ends, 0 without items.
    pub(super) fn end(&self) -> Frame {
        let has_items = self.spots().next().is_some();
        if has_items {
            self.layout().duration
        } else {
            0.0
        }
    }
}

fn name_or_id(item: &Item) -> &str {
    item.name.as_ref().unwrap_or(&item.id)
}
