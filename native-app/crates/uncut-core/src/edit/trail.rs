use uncut_model::Op;

use super::draft::DraftTrack;

/// Where an item is: its track, and its place there.
pub(super) type Place = (usize, usize);

/// Where the last item was moved away from. The next one of a row of moves, as when overlays follow
/// a cut, is found there without a search.
#[derive(Clone, Debug, Default)]
pub(super) struct Trail {
    last: Option<Place>,
    /// With new ids an edit may hold one twice for a while, and only a search finds the first.
    has_new_ids: bool,
}

impl Trail {
    pub fn before(&mut self, op: &Op) {
        self.has_new_ids |= brings_ids(op);
    }

    pub fn left(&mut self, place: Place) {
        self.last = Some(place);
    }

    pub fn next_place(&self, tracks: &[DraftTrack], id: &str) -> Option<Place> {
        let (track, index) = self.last.filter(|_| !self.has_new_ids)?;
        let item = tracks.get(track)?.items.get(index)?;
        (item.id() == id).then_some((track, index))
    }
}

fn brings_ids(op: &Op) -> bool {
    match op {
        Op::MoveItem(_)
        | Op::TrimItem(_)
        | Op::SlipItem(_)
        | Op::RollEdit(_)
        | Op::DeleteItem(_)
        | Op::SetTransition(_) => false,
        Op::UpdateItem(op) => op.set.contains_key("id"),
        _ => true,
    }
}
