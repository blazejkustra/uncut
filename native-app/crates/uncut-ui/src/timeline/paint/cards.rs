//! The cards of captions on their lane, with what they say.

use std::collections::HashMap;
use std::sync::Arc;

use gpui::{App, Bounds, ContentMask, SharedString, Window, fill, point, px, size};
use uncut_core::captions::{Cards, shown_languages};
use uncut_model::{Id, Project};

use super::{Look, Scene, short_label};
use crate::theme;
use crate::timeline::board::{Board, ClipKind};

/// Cards narrower than this say nothing. Where most of the speech is in such, the captions show
/// their name.
const LEAST: f64 = 26.0;
const INSET: f32 = 4.0;

/// One card, in frames from the start of its captions.
#[derive(Clone, Debug, PartialEq)]
pub struct Block {
    pub from: f64,
    pub to: f64,
    pub text: SharedString,
}

pub type Blocks = HashMap<Id, Arc<Vec<Block>>>;

/// The captions, and where they start.
pub fn captions_of(board: &Board) -> Vec<(Id, f64)> {
    let captions = board
        .clips()
        .filter(|(_, clip)| clip.kind == ClipKind::Captions);
    let starts = captions.map(|(_, clip)| (clip.item.id.clone(), clip.start));
    starts.collect()
}

pub fn blocks(project: &Project, captions: &[(Id, f64)]) -> Blocks {
    let items = || project.tracks.iter().flat_map(|track| &track.items);
    let blocks = captions.iter().filter_map(|(id, start)| {
        let item = items().find(|item| item.id == *id)?;
        let cards = Cards::in_language(project, item, shown_languages(item)[0]);
        let block = |card: &uncut_core::captions::Card| Block {
            from: card.from - start,
            to: card.to - start,
            text: card.line_texts().join(" ").into(),
        };
        let blocks: Vec<Block> = cards.as_slice().iter().map(block).collect();
        Some((id.clone(), Arc::new(blocks)))
    });
    blocks.collect()
}

/// The card at a place in its captions.
pub fn block_at(blocks: &[Block], local: f64) -> Option<&Block> {
    blocks
        .iter()
        .find(|block| block.from <= local && local < block.to)
}

fn says_something(blocks: &[Block], per_frame: f64) -> bool {
    let length = |block: &Block| block.to - block.from;
    let all: f64 = blocks.iter().map(length).sum();
    let wide = blocks.iter().map(length);
    let wide: f64 = wide.filter(|length| length * per_frame >= LEAST).sum();
    !blocks.is_empty() && wide * 2.0 >= all
}

impl Look<'_> {
    /// Returns whether the cards stand in for the name.
    pub(super) fn paint_cards(&self, scene: &Scene, window: &mut Window, cx: &mut App) -> bool {
        let Some(blocks) = scene.blocks.get(self.clip.id()) else {
            return false;
        };
        let per_frame = scene.scale.per_frame;
        if !says_something(blocks, per_frame) {
            return false;
        }
        let (_, ink, _) = super::colours(ClipKind::Captions);
        let ink = match self.is_selected {
            true => theme::WHITE,
            false => theme::faded(ink, self.alpha),
        };
        let place = |frame: f64| self.bounds.left() + px((frame * per_frame) as f32);
        let first = blocks.partition_point(|block| place(block.to) < self.visible.left());
        let height = self.bounds.size.height - px(2.0 * INSET);
        let mask = ContentMask {
            bounds: self.visible,
        };
        window.with_content_mask(Some(mask), |window| {
            for block in &blocks[first..] {
                let left = place(block.from);
                if left > self.visible.right() {
                    break;
                }
                let width = (place(block.to) - left - px(2.0)).max(px(1.0));
                let card = Bounds::new(
                    point(left, self.bounds.top() + px(INSET)),
                    size(width, height),
                );
                let ground = theme::faded(0xffffff, 0.09 * self.alpha);
                window.paint_quad(fill(card, ground).corner_radii(px(3.0)));
                let room = width - px(10.0);
                if room > px(10.0) {
                    let at = point(left + px(5.0), card.center().y - px(7.0));
                    short_label(&block.text, at, room, ink, window, cx);
                }
            }
        });
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn block(from: f64, to: f64) -> Block {
        Block {
            from,
            to,
            text: "word".into(),
        }
    }

    #[test]
    fn a_card_is_found_where_it_shows() {
        let blocks = [block(0.0, 20.0), block(30.0, 50.0)];
        assert_eq!(block_at(&blocks, 19.0), Some(&blocks[0]));
        assert_eq!(block_at(&blocks, 20.0), None);
        assert_eq!(block_at(&blocks, 30.0), Some(&blocks[1]));
    }

    #[test]
    fn crowded_cards_leave_the_name() {
        let blocks = [block(0.0, 20.0), block(30.0, 50.0)];
        assert!(says_something(&blocks, 2.0));
        assert!(!says_something(&blocks, 1.0));
        assert!(!says_something(&[], 9.0));
    }
}
