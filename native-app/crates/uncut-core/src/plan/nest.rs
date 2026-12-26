use uncut_model::{Id, ItemType, NestItems, UnnestItem, sequence_length};

use super::desk::{Desk, Spot};
use super::{Plan, Planned};
use crate::arrange::{taken_ids, unique_id};

impl Desk {
    /// Puts neighbouring main items into a sequence of their own.
    pub fn nest(&self, items: &[Id]) -> Planned {
        let spots: Vec<_> = items.iter().filter_map(|id| self.find(id)).collect();
        if spots.is_empty() || !spots.iter().all(Spot::is_main) {
            return Err("Select items on V1 to nest them.".to_owned());
        }
        let mut spots = spots;
        spots.sort_by_key(|spot| spot.index);
        let items = spots.iter().map(|spot| spot.item.id.clone()).collect();
        let item = unique_id("nested", &mut taken_ids(self.project()));
        let op = NestItems {
            name: Some("Sequence".to_owned()),
            ..NestItems::new(items, format!("{item}-sequence"), item)
        };
        let ops = vec![op.into()];
        self.draft(&ops)?;
        Ok(Plan::new(ops, "Nest into a sequence"))
    }

    pub fn unnest(&self, item: &str) -> Planned {
        let spot = self.find(item);
        let spot = spot.filter(|spot| spot.item.item_type == ItemType::Sequence);
        let spot = spot.ok_or("Select a sequence item to unnest it.")?;
        if !self.can_unnest(&spot) {
            return Err(
                "Only a sequence played whole, once, with one track can be unnested.".to_owned(),
            );
        }
        let op = UnnestItem::new(item.to_owned());
        Ok(Plan::new(vec![op.into()], "Unnest"))
    }

    /// Whether nothing but the sequence itself would be lost.
    fn can_unnest(&self, spot: &Spot) -> bool {
        let project = self.project();
        let id = spot.item.sequence.as_deref();
        let Some(sequence) = id.and_then(|id| project.sequence(id)) else {
            return false;
        };
        let nested = project.sequences.iter().flatten();
        let nested = nested.flat_map(|sequence| &sequence.tracks);
        let tracks = project.tracks.iter().chain(nested);
        let items = tracks.flat_map(|track| &track.items);
        let uses = items.filter(|item| item.sequence.as_deref() == id).count();
        uses == 1
            && spot.item.in_frame.unwrap_or(0.0) == 0.0
            && spot.item.duration == sequence_length(sequence)
            && sequence.tracks.len() == 1
    }
}
