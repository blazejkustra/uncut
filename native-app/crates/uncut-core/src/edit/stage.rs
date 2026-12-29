use serde_json::Value;
use uncut_model::timeline::gap_of;
use uncut_model::{
    AddTrack, Edge, Frame, Id, InsertItem, Item, Media, MoveItem, Object, Op, RollEdit, SplitItem,
    UpdateItem, UpdateTrack,
};

use super::cut::Cutter;
use super::draft::{DraftTrack, Halt, Part, refuse};
use super::locks::{guard, guard_track};
use super::loops::SharedLoops;
use super::trail::{Place, Trail};

/// A timeline that ops work on: the project's own, or that of a sequence.
pub(super) struct Stage<'a> {
    pub tracks: &'a mut Vec<DraftTrack>,
    pub media: &'a [Part<Media>],
    pub fps: f64,
    pub loops: &'a mut SharedLoops,
    pub trail: &'a mut Trail,
}

impl<'a> Stage<'a> {
    pub fn apply(&mut self, op: &Op) -> Result<(), Halt> {
        match op {
            Op::InsertItem(op) => self.insert(op),
            Op::UpdateItem(op) => self.update(op),
            Op::TrimItem(op) => self.trim(&op.item, op.edge, op.frames),
            Op::SlipItem(op) => {
                let cutter = self.cutter();
                cutter.slip(self.editable_item(&op.item)?, op.frames)
            }
            Op::RollEdit(op) => self.roll(op),
            Op::SplitItem(op) => self.split(op),
            Op::MoveItem(op) => self.move_item(op),
            Op::DeleteItem(op) => {
                let (track, index) = self.editable(&op.item)?;
                self.tracks[track].items.remove(index);
                self.loops.leave(&op.item);
                Ok(())
            }
            Op::SetTransition(op) => {
                let (track, index) = self.editable(&op.item)?;
                let mut set = Object::new();
                set.insert("transitionIn".to_owned(), op.transition.clone());
                self.tracks[track].items[index].set_fields(&set)
            }
            Op::AddTrack(op) => {
                self.add_track(op);
                Ok(())
            }
            Op::UpdateTrack(op) => self.update_track(op),
            Op::DeleteTrack(op) => self.delete_track(&op.track),
            _ => refuse(format!("{} can't run inside a sequence", op.name())),
        }
    }

    fn cutter(&self) -> Cutter<'a> {
        Cutter {
            media: self.media,
            fps: self.fps,
        }
    }

    fn track_index(&self, id: &str) -> Result<usize, Halt> {
        match self.tracks.iter().position(|track| track.id() == id) {
            Some(index) => Ok(index),
            None => refuse(format!("Track \"{id}\" does not exist")),
        }
    }

    fn place_of(&self, id: &str) -> Result<Place, Halt> {
        if let Some(place) = self.trail.next_place(self.tracks, id) {
            return Ok(place);
        }
        let mut places = self.tracks.iter().enumerate().filter_map(|(track, on)| {
            let index = on.items.iter().position(|item| item.id() == id)?;
            Some((track, index))
        });
        match places.next() {
            Some(place) => Ok(place),
            None => refuse(format!("Item \"{id}\" does not exist")),
        }
    }

    /// Where an item is, refused when it or its track is locked.
    pub fn editable(&self, id: &str) -> Result<Place, Halt> {
        let (track, index) = self.place_of(id)?;
        guard(&self.tracks[track], &self.tracks[track].items[index])?;
        Ok((track, index))
    }

    fn editable_item(&mut self, id: &str) -> Result<&mut Item, Halt> {
        let (track, index) = self.editable(id)?;
        self.tracks[track].items[index].edit()
    }

    fn insert(&mut self, op: &InsertItem) -> Result<(), Halt> {
        let track = self.track_index(&op.track)?;
        let track = &mut self.tracks[track];
        guard_track(track)?;
        let index = op.index.filter(|_| track.is_main());
        let part = Part::<Item>::new(op.item.clone());
        self.loops.leave(part.id());
        insert_at(&mut track.items, index, part);
        Ok(())
    }

    /// A locked item takes its lock, and its gap: that is its place, which an edit before it shifts.
    fn update(&mut self, op: &UpdateItem) -> Result<(), Halt> {
        let mut keys = op.set.keys();
        let (track, index) = if keys.all(|key| key == "locked" || key == "gap") {
            self.place_of(&op.item)?
        } else {
            self.editable(&op.item)?
        };
        if op.set.contains_key("animation") {
            self.loops.leave(&op.item);
        }
        self.tracks[track].items[index].set_fields(&op.set)
    }

    fn trim(&mut self, id: &str, edge: Edge, frames: Frame) -> Result<(), Halt> {
        let cutter = self.cutter();
        cutter.trim(self.editable_item(id)?, edge, frames)
    }

    fn roll(&mut self, op: &RollEdit) -> Result<(), Halt> {
        let (track, index) = self.editable(&op.item)?;
        let Some(next) = item_after(&self.tracks[track], index)? else {
            return refuse(format!(
                "Nothing plays right after \"{}\", so there's no cut to roll: use trim_item",
                op.item
            ));
        };
        self.editable(&next)?;
        self.trim(&op.item, Edge::End, -op.frames)?;
        self.trim(&next, Edge::Start, op.frames)
    }

    fn split(&mut self, op: &SplitItem) -> Result<(), Halt> {
        let (track, index) = self.editable(&op.item)?;
        let cutter = self.cutter();
        let items = &mut self.tracks[track].items;
        let first = items[index].edit()?;
        let second = cutter.split(first, op.at, &op.new_id)?;
        self.loops.split(first, &second);
        items.insert(index + 1, Part::Read(second.into()));
        Ok(())
    }

    fn move_item(&mut self, op: &MoveItem) -> Result<(), Halt> {
        let (track, index) = self.editable(&op.item)?;
        let target = match op.track.as_deref().filter(|id| !id.is_empty()) {
            Some(id) => self.track_index(id)?,
            None => track,
        };
        guard_track(&self.tracks[target])?;
        let mut part = self.tracks[track].items.remove(index);
        self.trail.left((track, index));
        let item = part.edit()?;
        item.gap = None;
        let target = &mut self.tracks[target];
        if target.is_main() {
            item.start = None;
            insert_at(&mut target.items, op.index, part);
            return Ok(());
        }
        item.start = op.start.or(item.start);
        if item.start.is_none() {
            return refuse(format!(
                "Moving \"{}\" to a free track needs a start",
                item.id
            ));
        }
        item.transition_in = None;
        target.items.push(part);
        Ok(())
    }

    fn add_track(&mut self, op: &AddTrack) {
        let mut track = Object::new();
        track.insert("items".to_owned(), Value::Array(Vec::new()));
        track.extend(op.track.clone());
        let track = DraftTrack::read(track);
        insert_at(self.tracks, op.index, track);
    }

    fn update_track(&mut self, op: &UpdateTrack) -> Result<(), Halt> {
        let index = self.track_index(&op.track)?;
        let track = &mut self.tracks[index];
        let own = ["items", "id"].into_iter();
        if let Some(key) = own.clone().find(|key| op.set.contains_key(*key)) {
            return refuse(format!(
                "A track's {key} can't be changed with update_track"
            ));
        }
        if op.set.contains_key("kind") || op.set.contains_key("role") {
            guard_track(track)?;
        }
        track.fields.merge(&op.set)
    }

    fn delete_track(&mut self, id: &str) -> Result<(), Halt> {
        let track = &self.tracks[self.track_index(id)?];
        guard_track(track)?;
        for item in &track.items {
            guard(track, item)?;
        }
        self.tracks.retain(|track| track.id() != id);
        Ok(())
    }
}

/// Puts a value into a list, at its end without an index or with one past it.
fn insert_at<T>(list: &mut Vec<T>, index: Option<f64>, value: T) {
    let index = index.map_or(list.len(), |index| (index as usize).min(list.len()));
    list.insert(index, value);
}

/// The item that plays right after another of its track, without a frame between them.
pub(super) fn item_after(track: &DraftTrack, index: usize) -> Result<Option<Id>, Halt> {
    let item = track.items[index].read()?;
    if track.is_main() {
        let next = track.items.get(index + 1).map(Part::read).transpose()?;
        let next = next.filter(|next| gap_of(next) == 0.0);
        return Ok(next.map(|next| next.id.clone()));
    }
    let end = item.start.unwrap_or(0.0) + item.duration;
    for other in &track.items {
        let other = other.read()?;
        if other.start == Some(end) {
            return Ok(Some(other.id.clone()));
        }
    }
    Ok(None)
}
