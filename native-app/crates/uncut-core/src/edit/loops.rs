use std::collections::HashSet;

use uncut_model::{Frame, Id, Item};

use super::draft::Part;

const LOOP: &str = "loop";

/// The pieces that splits made of an item, in one edit or in the edits that undoing a turn makes
/// again. They repeat their move at one pace, that of the shortest piece, as in the TypeScript app: a
/// cut after the first one still changes all of them.
#[derive(Clone, Debug, Default)]
pub(super) struct SharedLoops(Vec<Pieces>);

#[derive(Clone, Debug)]
struct Pieces {
    items: HashSet<Id>,
    duration: Frame,
}

impl SharedLoops {
    /// After a split, of the item that was cut and the new one.
    pub fn split(&mut self, item: &Item, new: &Item) {
        let Some(duration) = loop_duration(item) else {
            return;
        };
        let new = new.id.clone();
        match self
            .0
            .iter_mut()
            .find(|pieces| pieces.items.contains(&item.id))
        {
            Some(pieces) => {
                pieces.items.insert(new);
                pieces.duration = pieces.duration.min(duration);
            }
            None => self.0.push(Pieces {
                items: HashSet::from([item.id.clone(), new]),
                duration,
            }),
        }
    }

    /// The item goes, or gets another animation.
    pub fn leave(&mut self, id: &str) {
        for pieces in &mut self.0 {
            pieces.items.remove(id);
        }
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Gives a piece the pace of its group.
    pub fn settle(&self, part: &mut Part<Item>) {
        let pieces = self
            .0
            .iter()
            .find(|pieces| pieces.items.contains(part.id()));
        if let Some(pieces) = pieces
            && let Ok(item) = part.edit()
            && let Some(slots) = &mut item.animation
            && let Some(module) = slots.get_mut(LOOP)
        {
            module.duration = pieces.duration;
        }
    }
}

fn loop_duration(item: &Item) -> Option<Frame> {
    let module = item.animation.as_ref()?.get(LOOP)?;
    Some(module.duration)
}
