use std::collections::HashSet;
use std::sync::Arc;

use uncut_model::timeline::{gap_of, project_duration};
use uncut_model::{
    EditSequence, Id, Item, ItemType, KeyOrder, NestItems, Sequence, Track, TrackKind, TrackRole,
};

use super::draft::{Draft, DraftSequence, DraftTrack, Halt, Part, refuse};
use super::locks::{guard, guard_track};
use super::stage::Stage;
use super::trail::Trail;

impl Draft {
    /// Neighbours on Main go into a new sequence, and an item that plays it takes their place.
    pub fn nest(&mut self, op: &NestItems) -> Result<(), Halt> {
        let Some((main, first)) = self.main_run(&op.items) else {
            return refuse("Only neighbouring items on Main, in order, nest together".to_owned());
        };
        let run = first..first + op.items.len();
        let track = &self.tracks[main];
        guard_track(track)?;
        for item in &track.items[run.clone()] {
            guard(track, item)?;
        }
        if let Some(follower) = self.follower(&op.items, &track.items[run.clone()]) {
            return refuse(format!(
                "\"{follower}\" is linked to a clip going into the sequence: unlink it first"
            ));
        }
        let mut items = Vec::with_capacity(op.items.len());
        for item in &track.items[run.clone()] {
            items.push(Arc::clone(item.read()?));
        }
        let name = op.name.clone();
        let mut nested = Item::new(op.item.clone(), ItemType::Sequence, 0.0);
        nested.sequence = Some(op.sequence.clone());
        nested.gap = Some(gap_of(&items[0])).filter(|gap| *gap > 0.0);
        nested.name = name.clone().filter(|name| !name.is_empty());
        Arc::make_mut(&mut items[0]).gap = None;
        nested.key_order = KeyOrder::listed(&["id", "type", "sequence", "duration", "gap", "name"]);
        nested.duration = items.iter().map(|item| gap_of(item) + item.duration).sum();

        let nested = Part::Read(Arc::new(nested));
        self.tracks[main].items.splice(run, [nested]);
        let id = format!("{}-main", op.sequence);
        let mut track = Track::new(id, TrackKind::Video, "Main".to_owned(), items);
        track.role = Some(TrackRole::Main);
        track.key_order = KeyOrder::listed(&["id", "kind", "role", "name", "items"]);
        let name = name.unwrap_or_else(|| op.sequence.clone());
        let sequence = Sequence::new(op.sequence.clone(), name, vec![Arc::new(track)]);
        self.hold_sequences()?;
        self.sequences.push(DraftSequence::of(&Arc::new(sequence)));
        Ok(())
    }

    /// The main track and the place of these items there, when they follow each other.
    fn main_run(&self, ids: &[Id]) -> Option<(usize, usize)> {
        let main = self.tracks.iter().position(DraftTrack::is_main)?;
        let items = &self.tracks[main].items;
        let first = items
            .iter()
            .position(|item| Some(item.id()) == ids.first().map(|id| &**id))?;
        let run = items.get(first..first + ids.len())?;
        let is_run = run.iter().zip(ids).all(|(item, id)| item.id() == id);
        is_run.then_some((main, first))
    }

    /// An item outside of `items` that is linked to one of them.
    fn follower(&self, ids: &[Id], items: &[Part<Item>]) -> Option<&str> {
        let ids: HashSet<&str> = ids.iter().map(String::as_str).collect();
        let links: HashSet<&str> = items.iter().filter_map(Part::link).collect();
        let mut others = self.items().filter(|item| !ids.contains(item.id()));
        let follower = others.find(|item| {
            let follows = item.linked_to().is_some_and(|id| ids.contains(id));
            follows || item.link().is_some_and(|link| links.contains(link))
        });
        follower.map(Part::<Item>::id)
    }

    /// The items of a sequence go back in the place of the item that plays it.
    pub fn unnest(&mut self, id: &str) -> Result<(), Halt> {
        let (track, index) = self.stage()?.editable(id)?;
        let item = Arc::clone(self.tracks[track].items[index].read()?);
        if item.item_type != ItemType::Sequence {
            return refuse(format!("\"{id}\" isn't a sequence item"));
        }
        let sequence = item.sequence.as_deref().unwrap_or_default();
        if !self.tracks[track].is_main() || !self.plays_all_alone(&item, sequence)? {
            return refuse(format!(
                "\"{id}\" can't be unnested: that needs the whole sequence, used once, with one track"
            ));
        }
        let place = self.sequence_index(sequence)?;
        let mut items = std::mem::take(&mut self.sequences[place].tracks[0].items);
        if let Some(first) = items.first_mut() {
            let gap = gap_of(&item) + gap_of(first.read()?);
            if gap > 0.0 {
                first.edit()?.gap = Some(gap);
            }
        }
        self.tracks[track].items.splice(index..=index, items);
        self.remove_sequence(sequence)
    }

    /// Whether an item is the only one to play a sequence, plays all of it, and only its main track
    /// is there: nothing is lost then without the sequence.
    fn plays_all_alone(&self, item: &Item, id: &str) -> Result<bool, Halt> {
        let Some(sequence) = self.sequences.iter().find(|sequence| sequence.id() == id) else {
            return Ok(false);
        };
        let uses = self.items().filter(|item| item.sequence() == Some(id));
        let length = project_duration(&sequence.finished_tracks()?);
        let plays_all = item.in_frame.unwrap_or(0.0) == 0.0 && item.duration == length;
        Ok(plays_all && sequence.tracks.len() == 1 && uses.count() == 1)
    }

    pub fn edit_sequence(&mut self, op: &EditSequence) -> Result<(), Halt> {
        let index = self.sequence_index(&op.sequence)?;
        let nested = self.sequences.iter().flat_map(|sequence| &sequence.tracks);
        for track in self.tracks.iter().chain(nested) {
            for item in &track.items {
                if item.sequence() == Some(&op.sequence) {
                    guard(track, item)?;
                }
            }
        }
        let mut stage = Stage {
            fps: self.fields.read()?.canvas.fps,
            tracks: &mut self.sequences[index].tracks,
            media: &self.media,
            loops: &mut self.loops,
            trail: &mut Trail::default(),
        };
        op.ops.iter().try_for_each(|op| stage.apply(op))
    }

    pub fn delete_sequence(&mut self, id: &str) -> Result<(), Halt> {
        self.sequence_index(id)?;
        let user = self.items().find(|item| item.sequence() == Some(id));
        if let Some(user) = user {
            let user = user.id();
            return refuse(format!("Sequence \"{id}\" is still used by \"{user}\""));
        }
        self.remove_sequence(id)
    }

    fn sequence_index(&self, id: &str) -> Result<usize, Halt> {
        let mut sequences = self.sequences.iter();
        match sequences.position(|sequence| sequence.id() == id) {
            Some(index) => Ok(index),
            None => refuse(format!("Sequence \"{id}\" does not exist")),
        }
    }

    fn hold_sequences(&mut self) -> Result<(), Halt> {
        let fields = self.fields.edit()?;
        if fields.sequences.is_none() {
            let before = fields.clone();
            fields.sequences = Some(Vec::new());
            fields.put_new_keys_last(&before);
        }
        Ok(())
    }

    fn remove_sequence(&mut self, id: &str) -> Result<(), Halt> {
        self.sequences.retain(|sequence| sequence.id() != id);
        if self.sequences.is_empty() {
            self.fields.edit()?.sequences = None;
        }
        Ok(())
    }
}
