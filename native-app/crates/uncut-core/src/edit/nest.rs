use std::collections::HashSet;
use std::ops::Range;
use std::sync::Arc;

use uncut_model::timeline::{gap_of, main_starts, project_duration};
use uncut_model::{
    EditSequence, Frame, Id, Item, ItemType, KeyOrder, NestItems, Sequence, Track, TrackKind,
    TrackRole,
};

use super::draft::{Draft, DraftSequence, DraftTrack, Halt, Part, refuse};
use super::locks::{guard, guard_track};
use super::stage::Stage;
use super::trail::Trail;
use crate::nesting::{has_room, is_as_at_home};

/// What tells the items that belong to a run of clips.
struct LinkedTo<'a> {
    ids: HashSet<&'a str>,
    links: HashSet<String>,
}

impl<'a> LinkedTo<'a> {
    fn of(ids: &'a [Id], items: &[Part<Item>]) -> Self {
        let links = items.iter().filter_map(Part::link);
        Self {
            ids: ids.iter().map(String::as_str).collect(),
            links: links.map(str::to_owned).collect(),
        }
    }

    fn has(&self, item: &Part<Item>) -> bool {
        let follows = item.linked_to().is_some_and(|id| self.ids.contains(id));
        follows || item.link().is_some_and(|link| self.links.contains(link))
    }
}

impl Draft {
    /// Neighbours on Main go into a new sequence together with what is linked to them, and an item
    /// that plays it takes their place.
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
        let linked = LinkedTo::of(&op.items, &track.items[run.clone()]);
        let mut others = track.items[..first].iter().chain(&track.items[run.end..]);
        if let Some(other) = others.find(|item| linked.has(item)) {
            return refuse(format!(
                "\"{}\" is linked to a clip going into the sequence: nest it too, or unlink it first",
                other.id()
            ));
        }
        let mut items = Vec::with_capacity(op.items.len());
        for item in &track.items[run.clone()] {
            items.push(Arc::clone(item.read()?));
        }
        let start = main_starts(&track.track()?.items)[first];
        let name = op.name.clone();
        let mut nested = Item::new(op.item.clone(), ItemType::Sequence, 0.0);
        nested.sequence = Some(op.sequence.clone());
        nested.gap = Some(gap_of(&items[0])).filter(|gap| *gap > 0.0);
        nested.name = name.clone().filter(|name| !name.is_empty());
        Arc::make_mut(&mut items[0]).gap = None;
        nested.key_order = KeyOrder::listed(&["id", "type", "sequence", "duration", "gap", "name"]);
        nested.duration = items.iter().map(|item| gap_of(item) + item.duration).sum();

        let played = start..start + nested.duration;
        let nested = Part::Read(Arc::new(nested));
        self.tracks[main].items.splice(run, [nested]);
        let id = format!("{}-main", op.sequence);
        let mut track = Track::new(id, TrackKind::Video, "Main".to_owned(), items);
        track.role = Some(TrackRole::Main);
        track.key_order = KeyOrder::listed(&["id", "kind", "role", "name", "items"]);
        let mut tracks = Vec::new();
        for index in 0..self.tracks.len() {
            if index == main {
                tracks.push(Arc::new(track.clone()));
            } else {
                tracks.extend(self.take_linked(index, &op.sequence, &linked, &played)?);
            }
        }
        let name = name.unwrap_or_else(|| op.sequence.clone());
        let sequence = Sequence::new(op.sequence.clone(), name, tracks);
        self.hold_sequences()?;
        self.sequences.push(DraftSequence::of(&Arc::new(sequence)));
        Ok(())
    }

    /// The items of a track beside Main that go into a sequence, on a track of their own there.
    fn take_linked(
        &mut self,
        index: usize,
        sequence: &str,
        linked: &LinkedTo,
        played: &Range<Frame>,
    ) -> Result<Option<Arc<Track>>, Halt> {
        let track = &mut self.tracks[index];
        if !track.items.iter().any(|item| linked.has(item)) {
            return Ok(None);
        }
        let mut taken = Vec::new();
        for item in track.items.iter().filter(|item| linked.has(item)) {
            guard(track, item)?;
            let mut item = Arc::clone(item.read()?);
            let start = item.start.unwrap_or(0.0);
            if start < played.start || start + item.duration > played.end {
                return refuse(format!(
                    "\"{}\" plays on beyond the clip it is linked to: trim it or unlink it first",
                    item.id
                ));
            }
            Arc::make_mut(&mut item).start = Some(start - played.start);
            taken.push(item);
        }
        track.items.retain(|item| !linked.has(item));
        let fields = track.fields.read()?;
        let mut inside = Track::new(
            format!("{sequence}-{}", fields.id),
            fields.kind,
            fields.name.clone(),
            taken,
        );
        inside.home = Some(fields.id.clone());
        Ok(Some(Arc::new(inside)))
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
                "\"{id}\" can't be unnested: that needs the whole sequence, used once"
            ));
        }
        let start = main_starts(&self.tracks[track].track()?.items)[index];
        let place = self.sequence_index(sequence)?;
        let mut tracks = std::mem::take(&mut self.sequences[place].tracks);
        let Some(main) = tracks.iter().position(DraftTrack::is_main) else {
            return refuse(format!("\"{sequence}\" has no main track"));
        };
        let below = tracks.split_off(main + 1);
        let mut items = tracks.pop().map(|main| main.items).unwrap_or_default();
        if let Some(first) = items.first_mut() {
            let gap = gap_of(&item) + gap_of(first.read()?);
            if gap > 0.0 {
                first.edit()?.gap = Some(gap);
            }
        }
        self.tracks[track].items.splice(index..=index, items);
        let mut at = track;
        for inside in tracks {
            at += usize::from(self.put_back(inside, start, at)?);
        }
        at += 1;
        for inside in below {
            at += usize::from(self.put_back(inside, start, at)?);
        }
        self.remove_sequence(sequence)
    }

    /// A track of a sequence goes back to the one it came from, else it comes in at `index`, and
    /// the answer is yes.
    fn put_back(
        &mut self,
        mut inside: DraftTrack,
        start: Frame,
        index: usize,
    ) -> Result<bool, Halt> {
        for item in &mut inside.items {
            let item = item.edit()?;
            item.start = Some(item.start.unwrap_or(0.0) + start);
        }
        let fields = inside.fields.edit()?;
        let home = fields.home.take().filter(|_| is_as_at_home(fields));
        let home = self
            .tracks
            .iter()
            .position(|track| home.as_deref() == Some(track.id()));
        let Some(home) = home else {
            self.tracks.insert(index, inside);
            return Ok(true);
        };
        let track = self.tracks[home].track()?;
        if track.locked != Some(true) && has_room(&track, &inside.track()?.items) {
            self.tracks[home].items.extend(inside.items);
            return Ok(false);
        }
        inside.fields.edit()?.mixer = track.mixer.clone();
        self.tracks.insert(index, inside);
        Ok(true)
    }

    /// Whether an item is the only one to play a sequence, and plays all of it: nothing is lost
    /// then without the sequence.
    fn plays_all_alone(&self, item: &Item, id: &str) -> Result<bool, Halt> {
        let Some(sequence) = self.sequences.iter().find(|sequence| sequence.id() == id) else {
            return Ok(false);
        };
        let uses = self.items().filter(|item| item.sequence() == Some(id));
        let length = project_duration(&sequence.finished_tracks()?);
        let plays_all = item.in_frame.unwrap_or(0.0) == 0.0 && item.duration == length;
        Ok(plays_all && uses.count() == 1)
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
