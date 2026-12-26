//! What people read in place of the ids of items.

use std::collections::HashMap;

use gpui::SharedString;
use uncut_model::Id;

use crate::timeline::board::Board;

const LONGEST: usize = 32;

/// The names of all items that the open project had since it was opened.
#[derive(Default)]
pub struct Names(HashMap<Id, SharedString>);

impl Names {
    pub fn learn(&mut self, board: &Board) {
        let clips = board.lanes.iter().flat_map(|lane| &lane.clips);
        self.0
            .extend(clips.map(|clip| (clip.item.id.clone(), clip.name.clone())));
    }

    /// The text with names where it has ids.
    pub fn read(&self, text: &str) -> String {
        let is_around = |letter: char| !letter.is_alphanumeric();
        let mut read = String::with_capacity(text.len());
        for part in text.split_inclusive(char::is_whitespace) {
            let word = part.trim_matches(is_around);
            match self.name(word) {
                Some(name) => read.push_str(&part.replacen(word, &name, 1)),
                None => read.push_str(part),
            }
        }
        read
    }

    fn name(&self, word: &str) -> Option<String> {
        match self.0.get(word) {
            Some(name) => Some(short(name)),
            None => a_kind(word).map(str::to_string),
        }
    }
}

fn short(name: &str) -> String {
    match name.char_indices().nth(LONGEST) {
        Some((end, _)) => format!("{}…", name[..end].trim_end()),
        None => name.to_string(),
    }
}

/// For an item that was gone before the project was opened, by the way ids are made.
fn a_kind(word: &str) -> Option<&'static str> {
    let (kind, number) = word.split_once('-')?;
    if number.is_empty() || !number.bytes().all(|digit| digit.is_ascii_digit()) {
        return None;
    }
    match kind {
        "clip" => Some("a clip"),
        "audio" | "sound" => Some("a sound"),
        "text" => Some("a text"),
        "graphic" => Some("a graphic"),
        "captions" => Some("captions"),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::timeline::board::tests::sample;

    #[test]
    fn a_label_has_names_in_place_of_ids() {
        let board = sample();
        let mut names = Names::default();
        names.learn(&board);
        let name = &board.clip("a").unwrap().name;
        assert_eq!(names.read("Trim a"), format!("Trim {name}"));
        assert_eq!(names.read("Split \"a\"."), format!("Split \"{name}\"."));
        assert_eq!(names.read("Split clip-12"), "Split a clip");
        assert_eq!(
            names.read("Import clip-12.mp4 here"),
            "Import clip-12.mp4 here"
        );
    }

    #[test]
    fn a_long_name_is_cut() {
        let long = "x".repeat(40);
        assert_eq!(short(&long).chars().count(), LONGEST + 1);
    }
}
