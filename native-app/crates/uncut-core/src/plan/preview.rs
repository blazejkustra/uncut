use std::collections::HashSet;
use std::sync::Arc;

use uncut_model::{Frame, Id, Item, Op, Project};

use super::Planned;
use super::desk::Desk;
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
        let layout = Layout::new(&project.tracks);
        let mut places = Vec::new();
        let mut kept = HashSet::new();
        for (lane, track) in project.tracks.iter().enumerate() {
            for (item, start) in track.items.iter().zip(layout.starts(lane)) {
                kept.insert(item.id.as_str());
                let is_new = self.find(&item.id).is_none();
                if is_new || !self.is_as_it_was(item, &track.id, *start) {
                    places.push(Place {
                        item: item.id.clone(),
                        track: track.id.clone(),
                        start: *start,
                        duration: item.duration,
                        is_new,
                    });
                }
            }
        }
        let ids = self.spots().map(|spot| &spot.item.id);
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

    fn is_as_it_was(&self, item: &Arc<Item>, track: &str, start: Frame) -> bool {
        self.find(&item.id).is_some_and(|was| {
            was.start == start
                && was.track.id == track
                && (Arc::ptr_eq(was.item, item) || was.item == item)
        })
    }
}
