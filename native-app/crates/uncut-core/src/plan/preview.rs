use std::sync::Arc;

use rustc_hash::FxHashSet;
use uncut_model::{Frame, Id, Item, Op, Project, Track};

use super::Planned;
use super::desk::{Desk, Spot};
use crate::Layout;

/// What the timeline shows of ops that aren't applied yet.
#[derive(Clone, Debug, PartialEq)]
pub struct Preview {
    /// As it will be, links followed.
    pub project: Arc<Project>,
    /// The items that change, where they land.
    pub places: Vec<Place>,
    /// The items that go away.
    pub gone: Vec<Id>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Place {
    pub item: Id,
    pub track: Id,
    pub start: Frame,
    pub duration: Frame,
    /// It isn't on the timeline yet.
    pub is_new: bool,
}

impl Desk {
    /// What ops would do, from the same answer that applying them gives. An error is a sentence for
    /// the user.
    pub fn preview(&self, ops: &[Op]) -> Planned<Preview> {
        let project = self.draft(ops)?;
        if Arc::ptr_eq(&project, self.project()) {
            return Ok(Preview {
                project,
                places: Vec::new(),
                gone: Vec::new(),
            });
        }
        let was_there = |track: &Arc<Track>| {
            let mut before = self.project().tracks.iter();
            before.any(|before| Arc::ptr_eq(before, track))
        };
        let layout = Layout::new(&project.tracks);
        let mut places = Vec::new();
        let mut kept = FxHashSet::default();
        for (lane, track) in project.tracks.iter().enumerate() {
            if was_there(track) {
                continue;
            }
            for (item, start) in track.items.iter().zip(layout.starts(lane)) {
                kept.insert(item.id.as_str());
                let was = self.find(&item.id);
                if was.is_none_or(|was| !is_as_it_was(&was, item, &track.id, *start)) {
                    places.push(Place {
                        item: item.id.clone(),
                        track: track.id.clone(),
                        start: *start,
                        duration: item.duration,
                        is_new: was.is_none(),
                    });
                }
            }
        }
        let before = self.project().tracks.iter();
        let changed = before.filter(|before| {
            let mut now = project.tracks.iter();
            !now.any(|now| Arc::ptr_eq(now, before))
        });
        let ids = changed.flat_map(|track| &track.items).map(|item| &item.id);
        let gone = ids
            .filter(|id| !kept.contains(id.as_str()))
            .cloned()
            .collect();
        drop(kept);
        Ok(Preview {
            project,
            places,
            gone,
        })
    }
}

fn is_as_it_was(was: &Spot, item: &Arc<Item>, track: &str, start: Frame) -> bool {
    was.start == start && was.track.id == track && (Arc::ptr_eq(was.item, item) || was.item == item)
}
