//! What people read in place of the ids of items, media and tracks.

use std::borrow::Cow;
use std::collections::HashMap;

use gpui::SharedString;
use uncut_model::{Id, ItemType};

use crate::timeline::board::{Board, Clip};

const LONGEST: usize = 32;

/// How the core begins the label of a trim that takes linked items along. Their link's id follows.
const TRIM_OF_LINKED: &str = "Trim group ";

/// The names of all that the open project had since it was opened.
#[derive(Default)]
pub struct Names {
    known: HashMap<Id, SharedString>,
    links: HashMap<Id, String>,
}

impl Names {
    pub fn learn(&mut self, board: &Board) {
        let clips = || board.lanes.iter().flat_map(|lane| &lane.clips);
        let media = board.project.media.iter();
        self.known
            .extend(media.map(|media| (media.id.clone(), media.name.clone().into())));
        let tracks = board.project.tracks.iter();
        self.known
            .extend(tracks.map(|track| (track.id.clone(), track.name.clone().into())));
        self.known
            .extend(clips().map(|clip| (clip.item.id.clone(), clip.name.clone())));
        let mut linked: HashMap<&Id, Vec<&Clip>> = HashMap::new();
        for clip in clips() {
            if let Some(link) = &clip.item.group {
                linked.entry(link).or_default().push(clip);
            }
        }
        self.links.extend(
            linked
                .iter()
                .map(|(link, clips)| ((*link).clone(), name_of(clips))),
        );
    }

    /// The text with names where it has ids.
    pub fn read(&self, text: &str) -> String {
        if let Some(link) = text.strip_prefix(TRIM_OF_LINKED) {
            let name = self.links.get(link).map_or("linked items", String::as_str);
            return format!("Trim {name}");
        }
        self.replaced(&with_plain_fields(text), |_| true)
    }

    /// Like `read`, but an id that is also a word, as "title", stays what the writer meant by it.
    pub fn read_prose(&self, text: &str) -> String {
        self.replaced(text, |word| {
            word.contains(['-', '_']) || word.contains(|it: char| it.is_ascii_digit())
        })
    }

    fn replaced(&self, text: &str, is_id: impl Fn(&str) -> bool) -> String {
        let is_around = |letter: char| !letter.is_alphanumeric();
        let mut read = String::with_capacity(text.len());
        for part in text.split_inclusive(char::is_whitespace) {
            let word = part.trim_matches(is_around);
            match self.name(word).filter(|_| is_id(word)) {
                Some(name) if part.starts_with('(') && says_last(&read, &name) => {
                    let after = part.split_once(')').map_or("", |(_, after)| after);
                    read.truncate(read.trim_end().len());
                    read.push_str(after);
                }
                Some(name) => read.push_str(&part.replacen(word, &name, 1)),
                None => read.push_str(part),
            }
        }
        read
    }

    fn name(&self, word: &str) -> Option<String> {
        match self.known.get(word) {
            Some(name) => Some(short(name)),
            None => a_kind(word).map(str::to_string),
        }
    }
}

/// "Changed gainDb, fadeIn on clip-1" names fields of the file: "Changed volume, fade in on clip-1".
fn with_plain_fields(text: &str) -> Cow<'_, str> {
    let is_field = |word: &str| word.bytes().all(|letter| letter.is_ascii_alphabetic());
    let parts = text.strip_prefix("Changed ");
    let parts = parts.and_then(|rest| rest.split_once(" on "));
    match parts.filter(|(fields, _)| fields.split(", ").all(is_field)) {
        Some((fields, item)) => {
            let fields: Vec<_> = fields.split(", ").map(plain_field).collect();
            format!("Changed {} on {item}", fields.join(", ")).into()
        }
        None => text.into(),
    }
}

fn plain_field(field: &str) -> String {
    match field {
        "gainDb" => return "volume".to_string(),
        "gainKeys" => return "volume over time".to_string(),
        _ => {}
    }
    let mut plain = String::new();
    for letter in field.chars() {
        if letter.is_ascii_uppercase() {
            plain.push(' ');
        }
        plain.push(letter.to_ascii_lowercase());
    }
    plain
}

/// "Dawn (title-2)" has the name before the id already.
fn says_last(read: &str, name: &str) -> bool {
    let read = read.trim_end().trim_end_matches('"');
    read.ends_with(name.trim_end_matches('…'))
}

/// A clip with its sound goes by the name of the clip.
fn name_of(linked: &[&Clip]) -> String {
    let mut pictures = linked
        .iter()
        .filter(|clip| clip.item.item_type != ItemType::Audio);
    match (pictures.next(), pictures.next()) {
        (Some(only), None) => short(&only.name),
        _ => format!("{} items", linked.len()),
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
    use serde_json::json;

    use crate::timeline::board::tests::{board, sample};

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
            names.read("Changed mute, gainDb, fadeIn on clip-12"),
            "Changed mute, volume, fade in on a clip"
        );
        let twice = format!("Unlinked {name} (a): it is alone");
        assert_eq!(names.read(&twice), format!("Unlinked {name}: it is alone"));
        assert_eq!(
            names.read("Import clip-12.mp4 here"),
            "Import clip-12.mp4 here"
        );
    }

    #[test]
    fn a_refusal_names_files_and_tracks() {
        let text =
            |id: &str| json!({ "id": id, "type": "text", "start": 0, "duration": 50, "text": id });
        let mut names = Names::default();
        names.learn(&board(json!([
            { "id": "text-track-1", "kind": "text", "name": "Titles", "items": [text("dawn-1"), text("dusk-1")] },
        ])));
        assert_eq!(
            names.read_prose("(\"dawn-1\" is on track \"text-track-1\")."),
            "(\"dawn-1\" is on track \"Titles\")."
        );
    }

    #[test]
    fn a_word_of_the_agent_that_is_also_an_id_stays() {
        let title = |id: &str| json!({ "id": id, "type": "text", "start": 0, "duration": 50, "text": "Dawn" });
        let mut names = Names::default();
        names.learn(&board(json!([
            { "id": "one", "kind": "text", "name": "Text", "items": [title("title")] },
            { "id": "two", "kind": "text", "name": "Text", "items": [title("title-2")] },
        ])));
        assert_eq!(
            names.read_prose("The title is title-2."),
            "The title is Dawn."
        );
    }

    #[test]
    fn a_trim_of_linked_items_names_the_clip_or_counts_them() {
        let clip = |id: &str, link: &str| json!({ "id": id, "type": "clip", "media": "m", "in": 0, "duration": 50, "group": link });
        let sound = json!({ "id": "s", "type": "audio", "media": "m", "in": 0, "start": 0, "duration": 50, "group": "cut-a" });
        let mut names = Names::default();
        names.learn(&board(json!([
            { "id": "main", "kind": "video", "name": "Main", "role": "main", "items": [
                clip("a", "cut-a"), clip("b", "cut-b"), clip("c", "cut-b"),
            ]},
            { "id": "voice", "kind": "audio", "name": "Voice", "items": [sound] },
        ])));
        assert_eq!(names.read("Trim group cut-a"), "Trim m.mov");
        assert_eq!(names.read("Trim group cut-b"), "Trim 2 items");
        assert_eq!(names.read("Trim group cut-z"), "Trim linked items");
    }
}
