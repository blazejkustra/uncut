//! Captions in the locked sections of a film: the frames there keep their cards, whatever happens to
//! the speech around them.

use std::sync::Arc;

use uncut_model::{Frame, Item, ItemType, Project, Section, SectionState, Track};

use super::{Card, CardWord, Cards};
use crate::edit::EditError;
use crate::nesting::flatten_sequences;

/// The cards that show in the frames [from, to), with nothing of the time outside of them. In every
/// language that is in the picture.
pub(crate) fn cards_within(project: &Project, item: &Item, from: Frame, to: Frame) -> Vec<Card> {
    let shown = Cards::shown(project, item).into_iter();
    let cards = shown.flat_map(|shown| shown.cards.0);
    let shown = cards.filter(|card| card.from < to && card.to > from);
    shown
        .map(|card| Card {
            from: card.from.max(from),
            to: card.to.min(to),
            words: card
                .words
                .into_iter()
                .map(|word| CardWord {
                    from: word.from.clamp(from, to),
                    to: word.to.clamp(from, to),
                    ..word
                })
                .collect(),
            ..card
        })
        .collect()
}

/// The project after an edit, with captions whose cards in locked sections hold the words they held
/// before. They get card breaks where the speech around a section would group its words anew.
pub(crate) fn with_kept_cards(
    before: &Arc<Project>,
    after: Arc<Project>,
) -> Result<Arc<Project>, EditError> {
    let stays = |section: &&Section| after.sections.iter().flatten().any(|now| now == *section);
    let sections = before.sections.iter().flatten().filter(stays);
    let locked: Vec<_> = sections
        .filter(|section| section.state == SectionState::Locked)
        .map(|section| (section.start, section.end))
        .collect();
    if locked.is_empty() || !has_captions(&after) {
        return Ok(after);
    }
    let films = (flatten_sequences(before)?, flatten_sequences(&after)?);
    let mut kept = Arc::clone(&after);
    for (lane, track) in after.tracks.iter().enumerate() {
        for (index, item) in track.items.iter().enumerate() {
            if is_open_captions(track, item)
                && let Some(item) = with_breaks(&films.0, &films.1, item, &locked)
            {
                let tracks = &mut Arc::make_mut(&mut kept).tracks;
                Arc::make_mut(&mut tracks[lane]).items[index] = Arc::new(item);
            }
        }
    }
    Ok(kept)
}

fn has_captions(project: &Project) -> bool {
    let mut items = project.tracks.iter().flat_map(|track| &track.items);
    items.any(|item| item.item_type == ItemType::Captions)
}

fn is_open_captions(track: &Track, item: &Item) -> bool {
    item.item_type == ItemType::Captions && track.locked != Some(true) && item.locked != Some(true)
}

/// The captions with the breaks they need after the edit, when they need any.
fn with_breaks(
    before: &Project,
    after: &Project,
    item: &Item,
    locked: &[(Frame, Frame)],
) -> Option<Item> {
    let is_shown = |card: &Card| {
        locked
            .iter()
            .any(|(from, to)| card.from < *to && card.to > *from)
    };
    let mut items = before
        .tracks
        .iter()
        .flat_map(|track| &track.items)
        .map(|item| &**item);
    let old = items.find(|old| old.id == item.id && old.words == item.words);
    let mut shown = Cards::new(before, old.unwrap_or(item)).0;
    shown.retain(is_shown);
    let mut kept = item.clone();
    loop {
        let missing = missing_breaks(&shown, Cards::new(after, &kept).as_slice());
        if missing.is_empty() {
            break;
        }
        let breaks = kept.breaks.get_or_insert_default();
        breaks.extend(missing);
        breaks.sort_by(f64::total_cmp);
        breaks.dedup();
    }
    (kept.breaks != item.breaks).then_some(kept)
}

/// The words that must begin a card so that the words of each shown card stay together, without
/// others.
fn missing_breaks(shown: &[Card], now: &[Card]) -> Vec<f64> {
    let words = now.iter().enumerate();
    let words: Vec<_> = words
        .flat_map(|(place, card)| card.words.iter().map(move |word| (place, word)))
        .collect();
    let is_inside_card = |at: usize| at > 0 && words[at].0 == words[at - 1].0;
    let mut missing = Vec::new();
    for card in shown {
        let stays = |word: &CardWord| {
            let mut own = card.words.iter();
            own.any(|own| own.index == word.index && own.from == word.from)
        };
        let belongs = |word: &CardWord| card.words.iter().any(|own| own.index == word.index);
        let known = (0..words.len()).filter(|at| stays(words[*at].1));
        for known in known {
            let before = words[..known].iter().rev();
            let first = known - before.take_while(|(_, word)| belongs(word)).count();
            let after = words[known..].iter();
            let end = known + after.take_while(|(_, word)| belongs(word)).count();
            let edges = [first, end].into_iter().filter(|at| *at < words.len());
            let edges = edges.filter(|at| is_inside_card(*at));
            missing.extend(edges.map(|at| words[at].1.index as f64));
        }
    }
    missing
}
