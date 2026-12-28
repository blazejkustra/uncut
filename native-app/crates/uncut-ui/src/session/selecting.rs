//! What is selected in the open project.

use gpui::Context;
use uncut_model::Id;

use super::Session;
use crate::timeline::board::{Board, Gap};
use crate::timeline::plan::Reach;

impl Session {
    /// Selects one item, with its group or those linked to it unless `solo`.
    pub fn select(&mut self, id: &str, how: Pick, solo: bool, cx: &mut Context<Self>) {
        let Some(board) = self.kept_board() else {
            return;
        };
        let group = board.desk().with_groups(&[id.to_string()]);
        let picked = match solo {
            true => vec![id.to_string()],
            false if group.len() > 1 => group,
            false => board.with_mates(id),
        };
        let was_alone = how != Pick::Only && self.is_alone();
        let was_in = self.selected.iter().any(|it| it == id);
        match how {
            Pick::Only => self.selected = picked,
            Pick::Toggle if was_in => self.selected.retain(|it| !picked.contains(it)),
            Pick::Toggle => self.add(picked),
            Pick::Range => {
                let range = range(&board, self.selected.first(), id, solo);
                self.add(range.unwrap_or(picked));
            }
        }
        self.alone = match solo || was_alone {
            true => self.selected.clone(),
            false => Vec::new(),
        };
        (self.gap, self.cut) = (None, None);
        cx.notify();
    }

    /// Whether what is linked to the selected items stays out of what is done to them.
    pub fn is_alone(&self) -> bool {
        !self.alone.is_empty() && self.alone == self.selected
    }

    /// What goes with the selected items when they're deleted. `linking`: Linked selection is on.
    pub fn reach(&self, linking: bool) -> Reach {
        match linking && !self.is_alone() {
            true => Reach::Linked,
            false => Reach::Alone,
        }
    }

    fn add(&mut self, ids: Vec<Id>) {
        let new = ids.into_iter().filter(|id| !self.selected.contains(id));
        let new: Vec<Id> = new.collect();
        self.selected.extend(new);
    }

    pub fn set_selection(&mut self, ids: Vec<Id>, cx: &mut Context<Self>) {
        if self.selected != ids || self.gap.is_some() || self.cut.is_some() {
            self.selected = ids;
            (self.gap, self.cut) = (None, None);
            cx.notify();
        }
    }

    pub fn set_gap(&mut self, gap: Option<Gap>, cx: &mut Context<Self>) {
        self.selected.clear();
        (self.gap, self.cut) = (gap, None);
        cx.notify();
    }

    pub fn set_cut(&mut self, cut: Option<Id>, cx: &mut Context<Self>) {
        self.selected.clear();
        (self.gap, self.cut) = (None, cut);
        cx.notify();
    }
}

#[derive(Clone, Copy, PartialEq)]
pub enum Pick {
    Only,
    Toggle,
    Range,
}

/// The items of one track from one to another.
fn range(board: &Board, from: Option<&Id>, to: &str, solo: bool) -> Option<Vec<Id>> {
    let (from, to) = (board.find(from?)?, board.find(to)?);
    if from.lane != to.lane {
        return None;
    }
    let (first, last) = (from.clip.min(to.clip), from.clip.max(to.clip));
    let clips = &board.lanes[from.lane].clips[first..=last];
    let mut ids: Vec<Id> = Vec::new();
    for clip in clips {
        let picked = match solo {
            true => vec![clip.id().to_string()],
            false => board.with_mates(clip.id()),
        };
        for id in picked {
            if !ids.contains(&id) {
                ids.push(id);
            }
        }
    }
    Some(ids)
}
