//! How many items of each kind there are, in words.

use uncut_model::ItemType;

use super::board::{Board, Clip};
use crate::values::is_sound;

/// What a kind of item is called, alone and together.
fn noun(board: &Board, clip: &Clip) -> (&'static str, &'static str) {
    match clip.item.item_type {
        _ if is_sound(board, clip) => ("sound", "sounds"),
        ItemType::Text => ("text", "texts"),
        ItemType::Captions => ("captions", "captions"),
        ItemType::Graphic => ("graphic", "graphics"),
        ItemType::Component => ("element", "elements"),
        _ => ("clip", "clips"),
    }
}

/// "3 clips" and "1 text", in the order they come in.
pub fn counts<'a>(board: &Board, clips: impl Iterator<Item = &'a Clip>) -> Vec<String> {
    let mut counts: Vec<((&str, &str), usize)> = Vec::new();
    for clip in clips {
        let noun = noun(board, clip);
        match counts.iter_mut().find(|(known, _)| *known == noun) {
            Some((_, count)) => *count += 1,
            None => counts.push((noun, 1)),
        }
    }
    let words = counts.into_iter().map(|((one, many), count)| {
        let noun = if count == 1 { one } else { many };
        format!("{count} {noun}")
    });
    words.collect()
}
