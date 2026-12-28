//! What `project_read` shows of a project: an outline, single items with every field, or all of it.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use serde_json::{Map, Value, json};
use uncut_compat::json::{is_truthy, number, stringify, to_text};
use uncut_compat::number::to_fixed;
use uncut_compat::text::utf16_len;
use uncut_core::captions::{Cards, TranslationState};
use uncut_core::plan::Desk;
use uncut_core::subtitles::cues_of;
use uncut_core::{Layout, sound};
use uncut_model::{Item, ItemType, JsonField, Project, sequence_length};

use super::credits;
use crate::js::head;
use crate::message::lines;

/// Lines of items for each track. The rest is a range away.
const MOST_LINES: usize = 40;
const LONGEST_TEXT: usize = 40;
pub const MOST_CARDS: usize = 40;

const NOTE: &str = "Outline. Item lines: id type start+duration, then in, media, text and flags, in frames. items [ids] gives every field: read an item that way before update_item. range lists the lines in those frames. detail \"items\" gives every field of every item (with range, of those); detail \"full\" gives project.json.";
const SECTIONS_NOTE: &str = "Redo the NOT OK sections. A LOCKED section's picture and sound must stay exactly as they are: change things around it only without shifting it (replace_range or update_item, never a ripple trim, delete or insert on Main before it).";
const LOCKS_NOTE: &str = "Only the user unlocks these. Edits that change or move them are refused: work around them, or ask the user to unlock one.";
const SEQUENCES_NOTE: &str =
    "Sequence items on Main play these. Change what's in one with edit_sequence.";

/// In frames, as asked.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Range {
    pub start: f64,
    pub end: f64,
}

/// What to show.
#[derive(Clone, Debug, Default)]
pub struct Asked {
    pub range: Option<Range>,
    /// Only these, with every field.
    pub items: Vec<String>,
    pub is_every_field: bool,
}

struct Outline<'a> {
    project: &'a Arc<Project>,
    json: Value,
    starts: HashMap<&'a str, f64>,
    items: HashMap<&'a str, &'a Item>,
}

/// `project.json` with the notes of reviewers behind their warning.
pub fn full(project: &Project, revision: i64) -> Value {
    let mut json = project.to_value();
    if let Some(project) = json.as_object_mut() {
        project.shift_remove("reviewNotes");
    }
    for lut in json
        .get_mut("luts")
        .and_then(Value::as_array_mut)
        .into_iter()
        .flatten()
    {
        let named = |key: &str| Some((key.to_string(), lut.get(key)?.clone()));
        *lut = ["id", "name", "size"]
            .into_iter()
            .filter_map(named)
            .collect();
    }
    let mut answer = json!({ "revision": revision, "project": json });
    put_text(&mut answer, "reviewNotes", lines::all_review_notes(project));
    answer
}

/// Where the last item ends, 0 without items.
pub fn end_of(project: &Project) -> f64 {
    let is_empty = project.tracks.iter().all(|track| track.items.is_empty());
    if is_empty {
        0.0
    } else {
        Layout::new(&project.tracks).duration
    }
}

/// With two decimals.
pub fn seconds(frames: f64, fps: f64) -> Value {
    number(to_fixed(frames / fps, 2).parse().unwrap_or_default())
}

pub fn summary(project: &Arc<Project>, revision: i64, asked: &Asked) -> Value {
    let outline = Outline::new(project);
    if !asked.items.is_empty() || asked.range.is_some() {
        return outline.part(revision, asked);
    }
    outline.whole(revision, asked.is_every_field)
}

impl<'a> Outline<'a> {
    fn new(project: &'a Arc<Project>) -> Self {
        let layout = Layout::new(&project.tracks);
        let mut starts = HashMap::new();
        let mut items = HashMap::new();
        for (index, track) in project.tracks.iter().enumerate() {
            for (item, start) in track.items.iter().zip(layout.starts(index)) {
                starts.insert(item.id.as_str(), *start);
                items.insert(item.id.as_str(), &**item);
            }
        }
        Self {
            json: project.to_value(),
            project,
            starts,
            items,
        }
    }

    fn fps(&self) -> f64 {
        self.project.canvas.fps
    }

    fn tracks(&self) -> impl Iterator<Item = &Value> {
        self.json["tracks"].as_array().into_iter().flatten()
    }

    fn start(&self, item: &Value) -> f64 {
        self.starts.get(id_of(item)).copied().unwrap_or_default()
    }

    fn end(&self, item: &Value) -> f64 {
        self.start(item) + item["duration"].as_f64().unwrap_or_default()
    }

    fn part(&self, revision: i64, asked: &Asked) -> Value {
        let only: HashSet<_> = asked.items.iter().map(String::as_str).collect();
        let is_every_field = !only.is_empty() || asked.is_every_field;
        let is_picked = |item: &&Value| match (only.is_empty(), asked.range) {
            (false, _) => only.contains(id_of(item)),
            (true, Some(range)) => self.start(item) < range.end && self.end(item) > range.start,
            (true, None) => true,
        };
        let tracks = self.tracks().filter_map(|track| {
            let items: Vec<_> = items_of(track).filter(is_picked).collect();
            if items.is_empty() {
                return None;
            }
            let mut shown = head_of(track);
            match is_every_field {
                true => shown["items"] = self.with_every_field(&items, asked.range),
                false => self.add_lines(&mut shown, items),
            }
            Some(shown)
        });
        let end = end_of(self.project);
        let mut answer = json!({
            "revision": revision,
            "duration": number(end),
            "seconds": seconds(end, self.fps()),
            "tracks": tracks.collect::<Vec<_>>(),
        });
        let mut seen = HashSet::new();
        let missing = asked.items.iter().map(String::as_str);
        let missing: Vec<_> = missing
            .filter(|id| seen.insert(*id) && !self.items.contains_key(*id))
            .collect();
        let missing = match missing.is_empty() {
            true => String::new(),
            false => format!("; not found: {}", missing.join(", ")),
        };
        answer["itemsNote"] = match (only.is_empty(), is_every_field) {
            (false, _) => format!("Only the items asked for{missing}.").into(),
            (true, true) => "Only the items in the range.".into(),
            (true, false) => NOTE.into(),
        };
        answer
    }

    fn whole(&self, revision: i64, is_every_field: bool) -> Value {
        let tracks = self.tracks().map(|track| {
            let mut shown = head_of(track);
            if let Some(mixer) = track.get("mixer") {
                shown["mixer"] = mixer.clone();
            }
            let items: Vec<_> = items_of(track).collect();
            match is_every_field {
                true => shown["items"] = self.with_every_field(&items, None),
                false => self.add_lines(&mut shown, items),
            }
            shown
        });
        let media = self.json["media"].as_array().into_iter().flatten();
        let media: Vec<_> = match is_every_field {
            true => media.map(|media| self.whole_media(media)).collect(),
            false => media.map(|media| self.media_line(media).into()).collect(),
        };
        let end = end_of(self.project);
        let mut answer = json!({
            "revision": revision,
            "name": self.json["name"],
            "canvas": self.json["canvas"],
            "duration": number(end),
            "seconds": seconds(end, self.fps()),
            "media": media,
            "tracks": tracks.collect::<Vec<_>>(),
        });
        if !is_every_field {
            answer["itemsNote"] = NOTE.into();
        }
        self.add_notes(&mut answer);
        answer
    }

    /// Enough of an item to find it, cut it, move it and put things beside it.
    fn item_line(&self, item: &Value) -> String {
        let field = |key: &str| item.get(key).filter(|value| is_truthy(value)).map(to_text);
        let named = |key: &str| field(key).map(|value| format!("{key} {value}"));
        let flag = |key: &str| field(key).map(|_| key.to_string());
        let text_of = |key: &str| item[key].as_str().map(str::to_string);
        let text = item["text"]
            .as_str()
            .map(|text| stringify(&short(text).into()));
        let transition = &item["transitionIn"];
        let transition = Some(&transition["module"])
            .filter(|module| is_truthy(module))
            .map(|module| {
                let length = transition.get("duration").map(to_text).unwrap_or_default();
                format!("transition {} {length}", to_text(module))
                    .trim()
                    .to_string()
            });
        let words = || format!("{} words", item["words"].as_array().map_or(0, Vec::len));
        let parts = [
            Some(id_of(item).to_string()),
            text_of("type"),
            Some(format!(
                "{}+{}",
                to_text(&number(self.start(item))),
                to_text(&item["duration"])
            )),
            item.get("in").map(|frame| format!("in {}", to_text(frame))),
            text_of("media"),
            text,
            text_of("component"),
            text_of("src"),
            named("gap"),
            transition,
            named("link").or_else(|| named("linkedTo")),
            named("sequence"),
            flag("locked"),
            flag("mute"),
            (item["type"] == "captions").then(words),
        ];
        let parts = parts.into_iter().flatten().filter(|part| !part.is_empty());
        parts.collect::<Vec<_>>().join(" ")
    }

    /// Items by their start, with where to read on when there are too many.
    fn add_lines(&self, track: &mut Value, mut items: Vec<&Value>) {
        let last_end = |items: &[&Value]| {
            number(
                items
                    .iter()
                    .map(|item| self.end(item))
                    .fold(f64::NEG_INFINITY, f64::max),
            )
        };
        track["count"] = items.len().into();
        if !items.is_empty() {
            track["end"] = last_end(&items);
        }
        items.sort_by(|a, b| self.start(a).total_cmp(&self.start(b)));
        let rest = items.split_off(items.len().min(MOST_LINES));
        track["items"] = items
            .iter()
            .map(|item| Value::from(self.item_line(item)))
            .collect();
        if let Some(first) = rest.first() {
            track["more"] = format!(
                "{} more items: range {{start {}, end {}}} lists them.",
                rest.len(),
                to_text(&number(self.start(first))),
                to_text(&last_end(&rest))
            )
            .into();
        }
    }

    fn with_every_field(&self, items: &[&Value], range: Option<Range>) -> Value {
        items
            .iter()
            .map(|item| self.whole_item(item, range))
            .collect()
    }

    fn whole_item(&self, item: &Value, range: Option<Range>) -> Value {
        let mut shown = Value::clone(item);
        let start = number(self.start(item));
        let typed = self.items.get(id_of(item));
        if let Some(captions) = typed.filter(|item| item.item_type == ItemType::Captions) {
            let count = item["words"].as_array().map_or(0, Vec::len);
            if let Some(fields) = shown.as_object_mut() {
                fields.shift_remove("words");
                fields.shift_remove("translations");
            }
            shown["start"] = start;
            shown["words"] = count.into();
            self.add_translations(&mut shown, captions);
            self.add_cards(&mut shown, captions, range);
            return shown;
        }
        shown["start"] = start;
        let media = item["media"].as_str();
        let media = media.and_then(|id| self.project.media.iter().find(|media| media.id == id));
        if let Some(media) = media.filter(|media| !media.name.is_empty()) {
            shown["mediaName"] = media.name.as_str().into();
        }
        shown
    }

    /// How far each language is. captions_translate gives the texts.
    fn add_translations(&self, shown: &mut Value, captions: &Item) {
        let Some(translations) = &captions.translations else {
            return;
        };
        let desk = Desk::new(Arc::clone(self.project));
        let counted = translations.iter().map(|translation| {
            let cards = desk.translation_cards(&captions.id, &translation.language);
            let cards = cards.unwrap_or_default();
            let count = |state| cards.iter().filter(|card| card.state == state).count();
            json!({
                "language": translation.language,
                "cards": count(TranslationState::Done),
                "changed": count(TranslationState::Changed),
                "missing": count(TranslationState::Missing),
            })
        });
        shown["translations"] = counted.collect();
    }

    fn add_cards(&self, shown: &mut Value, captions: &Item, range: Option<Range>) {
        let is_in =
            |from: f64, to: f64| range.is_none_or(|range| from < range.end && to > range.start);
        let cards = Cards::new(self.project, captions).list();
        let cards: Vec<_> = cards
            .iter()
            .filter(|card| is_in(card.from, card.to))
            .collect();
        shown["cards"] = cards
            .iter()
            .take(MOST_CARDS)
            .map(|card| card.to_value())
            .collect();
        if cards.len() > MOST_CARDS {
            let more = cards.len() - MOST_CARDS;
            shown["moreCards"] = format!("{more} more cards: pass range to see them.").into();
        }
    }

    fn media_line(&self, media: &Value) -> String {
        let probe = &media["probe"];
        let truthy = |key: &str| Some(&probe[key]).filter(|value| is_truthy(value));
        let frames = truthy("frames").map(|frames| {
            let length = seconds(frames.as_f64().unwrap_or_default(), self.fps());
            format!("{}f {}s", to_text(frames), to_text(&length))
        });
        let size = truthy("width").zip(truthy("height"));
        let parts = [
            Some(id_of(media).to_string()),
            media["kind"].as_str().map(str::to_string),
            Some(stringify(&media["name"])),
            frames,
            size.map(|(width, height)| format!("{}x{}", to_text(width), to_text(height))),
            truthy("hasAudio").map(|_| "sound".to_string()),
            hdr(media),
        ];
        let parts = parts.into_iter().flatten().filter(|part| !part.is_empty());
        parts.collect::<Vec<_>>().join(" ")
    }

    fn whole_media(&self, media: &Value) -> Value {
        let mut shown = with_fields(media, &["id", "kind", "name", "probe"]);
        put_text(&mut shown, "hdr", hdr(media).unwrap_or_default());
        let frames = &media["probe"]["frames"];
        if is_truthy(frames) {
            shown["seconds"] = seconds(frames.as_f64().unwrap_or_default(), self.fps());
        }
        shown
    }

    fn add_notes(&self, answer: &mut Value) {
        let project = self.project;
        if let Some(master) = self.json.get("master") {
            answer["master"] = master.clone();
        }
        let sections = lines::sections(project);
        if !sections.is_empty() {
            answer["sections"] = sections.into();
            answer["sectionsNote"] = SECTIONS_NOTE.into();
        }
        let locks = lines::locks(project);
        if !locks.is_empty() {
            answer["locked"] = locks.into();
            answer["lockedNote"] = LOCKS_NOTE.into();
        }
        let sequences = sequences(project);
        if !sequences.is_empty() {
            answer["sequences"] = sequences.into();
            answer["sequencesNote"] = SEQUENCES_NOTE.into();
        }
        put_text(answer, "reviewNotes", lines::review_notes(project));
        put_text(
            answer,
            "mixNote",
            sound::mix_note(project).unwrap_or_default(),
        );
        let cues = cues_of(&Desk::new(Arc::clone(project))).len();
        if cues > 0 {
            let cues = if cues == 1 {
                "1 subtitle cue".to_string()
            } else {
                format!("{cues} subtitle cues")
            };
            answer["subtitles"] = format!("{cues} (captions cards and Subtitles tracks): subtitles_export writes them as .srt or .vtt.").into();
        }
        if let Some(credits) = credits::summary(&self.json) {
            answer["credits"] = credits;
        }
    }
}

fn id_of(value: &Value) -> &str {
    value["id"].as_str().unwrap_or_default()
}

fn items_of(track: &Value) -> impl Iterator<Item = &Value> {
    track["items"].as_array().into_iter().flatten()
}

fn short(text: &str) -> String {
    match utf16_len(text) > LONGEST_TEXT {
        true => head(text, LONGEST_TEXT - 3) + "...",
        false => text.to_string(),
    }
}

fn put_text(to: &mut Value, key: &str, text: String) {
    if !text.is_empty() {
        to[key] = text.into();
    }
}

fn with_fields(of: &Value, keys: &[&str]) -> Value {
    let fields = keys
        .iter()
        .filter_map(|key| Some((key.to_string(), of.get(key)?.clone())));
    Value::Object(fields.collect::<Map<_, _>>())
}

fn head_of(track: &Value) -> Value {
    let mut shown = with_fields(track, &["id", "kind"]);
    for key in ["role", "name", "hidden", "locked"] {
        if let Some(value) = track.get(key).filter(|value| is_truthy(value)) {
            shown[key] = value.clone();
        }
    }
    shown
}

pub(super) fn hdr(media: &Value) -> Option<String> {
    let kind = match media["probe"]["colour"]["transfer"].as_str()? {
        "arib-std-b67" => "HLG",
        "smpte2084" => "PQ",
        _ => return None,
    };
    Some(format!("HDR ({kind})"))
}

fn sequences(project: &Project) -> String {
    let lines = project.sequences.iter().flatten().map(|sequence| {
        let items = sequence.tracks.iter().flat_map(|track| &track.items);
        let items: Vec<_> = items.map(|item| item.id.as_str()).collect();
        format!(
            "{} \"{}\": {} frames, {} tracks, items {}",
            sequence.id,
            sequence.name,
            to_text(&number(sequence_length(sequence))),
            sequence.tracks.len(),
            items.join(", ")
        )
    });
    lines.collect::<Vec<_>>().join("\n")
}
