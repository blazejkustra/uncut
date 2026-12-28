use std::collections::{BTreeMap, BTreeSet};

use serde_json::Value;
use uncut_compat::json;
use uncut_compat::number::to_text;
use uncut_compat::text::{first_units, is_white_space, trim, utf16_len};
use uncut_model::{CaptionEdit, CaptionMode, Frame, Item, Object, Project};

use super::cover::{covers_film, film_end, from_the_start, reaches_ends};
use super::lines::{checked_lines, with_lines};
use super::make::{own_lines, to_list};
use super::styles::same_json;
use super::{Cards, mode_name, on_captions};
use crate::plan::fields::Fields;
use crate::plan::{Desk, Plan, Planned};
use crate::transcript::word_ids;

/// Another text for a word.
#[derive(Clone, Debug, PartialEq)]
pub struct WordFix {
    pub index: f64,
    /// Empty hides the word, None goes back to what the transcript says.
    pub text: Option<String>,
}

/// Whether a card starts at a word whatever its length says.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CardBreak {
    pub index: f64,
    pub on: bool,
}

/// A change to captions.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CaptionsEdit {
    pub words: Vec<WordFix>,
    pub breaks: Vec<CardBreak>,
    /// line, word or single.
    pub mode: Option<String>,
    /// How words become cards, as in a project. A null goes back to the default.
    pub lines: Option<Object>,
    pub hide_fillers: Option<bool>,
    /// Over the whole main track again.
    pub cover: bool,
}

/// A card in words, for the agent and the inspector.
#[derive(Clone, Debug, PartialEq)]
pub struct ListedCard {
    pub from: Frame,
    pub to: Frame,
    /// `w0–w5`.
    pub words: String,
    /// Its lines with " / " between them.
    pub text: String,
}

/// The fields to set and what the history says about them.
struct Changes<'a> {
    item: &'a Item,
    set: Fields,
    labels: Vec<String>,
}

impl Desk {
    /// Changes captions: other texts for words, where cards start, how the words show.
    pub fn edit_captions(&self, item: &str, edit: &CaptionsEdit) -> Planned {
        let mut changes = Changes {
            item: on_captions(self, item)?,
            set: Fields::new(),
            labels: Vec::new(),
        };
        changes.fix_words(&edit.words)?;
        changes.move_breaks(&edit.breaks)?;
        changes.change_mode(edit.mode.as_deref())?;
        changes.change_lines(edit.lines.as_ref())?;
        changes.hide_fillers(edit.hide_fillers);
        if edit.cover {
            self.check_alone(item)?;
            changes.cover(self.project());
        }
        Ok(changes.into_plan(item))
    }

    fn check_alone(&self, item: &str) -> Result<(), String> {
        let is_alone = self
            .find(item)
            .is_some_and(|spot| spot.track.items.len() == 1);
        if is_alone {
            return Ok(());
        }
        Err("Other captions on its track are in the way. Remake the captions to join them, or delete the others.".to_owned())
    }

    /// Whether captions show over the whole main track.
    pub fn captions_cover_main(&self, item: &Item) -> bool {
        reaches_ends(self.project(), item)
    }
}

impl Changes<'_> {
    fn words(&self) -> &[uncut_model::CaptionWord] {
        self.item.words.as_deref().unwrap_or_default()
    }

    /// The text of a word in the transcript.
    fn heard(&self, index: f64) -> &str {
        trim(&self.words()[index as usize].text)
    }

    fn has_word(&self, index: f64) -> bool {
        index.fract() == 0.0 && index >= 0.0 && index < self.words().len() as f64
    }

    fn change(&mut self, change: impl FnOnce(Fields) -> Fields, label: String) {
        self.set = change(std::mem::take(&mut self.set));
        self.labels.push(label);
    }

    fn fix_words(&mut self, fixes: &[WordFix]) -> Planned<()> {
        let own = self.item.edits.as_deref().unwrap_or_default();
        let mut texts: BTreeMap<usize, String> = own
            .iter()
            .map(|edit| (edit.word as usize, edit.text.clone()))
            .collect();
        for fix in fixes {
            if !self.has_word(fix.index) {
                let count = self.words().len();
                return Err(format!(
                    "There's no word {} in these captions (they have {count}: w0 to w{}).",
                    to_text(fix.index),
                    count.saturating_sub(1),
                ));
            }
            match self.new_text(fix) {
                Some(text) => texts.insert(fix.index as usize, text),
                None => texts.remove(&(fix.index as usize)),
            };
        }
        let edits: Vec<_> = texts
            .into_iter()
            .map(|(word, text)| CaptionEdit::new(word as f64, text))
            .collect();
        let edits = to_list(&edits);
        if fixes.is_empty() || same_json(&edits, &to_list(own)) {
            return Ok(());
        }
        let label = self.fix_label(fixes);
        self.change(|set| set.list_or_null("edits", edits), label);
        Ok(())
    }

    /// None when it says what the transcript does.
    fn new_text(&self, fix: &WordFix) -> Option<String> {
        let text = on_one_line(fix.text.as_deref()?);
        (text != self.heard(fix.index)).then_some(text)
    }

    fn fix_label(&self, fixes: &[WordFix]) -> String {
        let restores = |fix: &WordFix| self.new_text(fix).is_none();
        let [fix] = fixes else {
            let verb = if fixes.iter().all(restores) {
                "Restore"
            } else {
                "Fix"
            };
            return format!("{verb} {} caption words", fixes.len());
        };
        let heard = quote(self.heard(fix.index));
        match fix.text.as_deref().map(trim) {
            Some("") => format!("Hide caption word {heard}"),
            Some(text) if !restores(fix) => format!("Fix caption word {}", quote(text)),
            _ => format!("Restore caption word {heard}"),
        }
    }

    fn move_breaks(&mut self, breaks: &[CardBreak]) -> Planned<()> {
        let own = self.item.breaks.as_deref().unwrap_or_default();
        let mut starts: BTreeSet<usize> = own.iter().map(|index| *index as usize).collect();
        for card in breaks {
            if !self.has_word(card.index) {
                let index = to_text(card.index);
                return Err(format!("There's no word {index} in these captions."));
            }
            if card.on {
                starts.insert(card.index as usize);
            } else {
                starts.remove(&(card.index as usize));
            }
        }
        let starts: Vec<_> = starts.into_iter().map(|index| index as f64).collect();
        if breaks.is_empty() || starts == own {
            return Ok(());
        }
        let label = match breaks {
            [CardBreak { on: true, .. }] => "Start a caption card",
            [_] => "Join caption cards",
            _ => "Change caption cards",
        };
        let starts = to_list(&starts);
        self.change(|set| set.list_or_null("breaks", starts), label.to_owned());
        Ok(())
    }

    fn change_mode(&mut self, mode: Option<&str>) -> Planned<()> {
        let Some(mode) = mode else {
            return Ok(());
        };
        let mode = super::check_mode(mode)?;
        if mode != self.item.mode.unwrap_or(CaptionMode::Line) {
            let label = format!("Captions {}", mode_name(mode).to_lowercase());
            self.change(|set| set.text("mode", &mode.to_string()), label);
        }
        Ok(())
    }

    fn change_lines(&mut self, lines: Option<&Object>) -> Planned<()> {
        let Some(lines) = lines else {
            return Ok(());
        };
        let changes = checked_lines(&Value::Object(lines.clone()), true)?;
        let own = own_lines(self.item);
        let lines = Value::Object(with_lines(own.clone(), changes));
        if !same_json(&lines, &Value::Object(own)) {
            let is_empty = lines.as_object().is_none_or(Object::is_empty);
            let lines = if is_empty { Value::Null } else { lines };
            let label = "Change caption lines".to_owned();
            self.change(|set| set.value("lines", lines), label);
        }
        Ok(())
    }

    fn hide_fillers(&mut self, hide: Option<bool>) {
        let own = self.item.hide_fillers == Some(true);
        match hide.filter(|hide| *hide != own) {
            Some(true) => self.change(
                |set| set.flag("hideFillers", true),
                "Hide fillers in captions".to_owned(),
            ),
            Some(false) => self.change(
                |set| set.null("hideFillers"),
                "Show fillers in captions".to_owned(),
            ),
            None => {}
        }
    }

    fn cover(&mut self, project: &Project) {
        if covers_film(project, self.item) {
            return;
        }
        let duration = film_end(project, self.item.any_track == Some(true));
        let cover = |set: Fields| {
            from_the_start(set, &[self.item])
                .number("duration", duration)
                .flag("coversMain", true)
        };
        self.change(cover, "Fit captions to the edit".to_owned());
    }

    fn into_plan(mut self, item: &str) -> Plan {
        match self.labels.len() {
            0 => Plan::default(),
            1 => Plan::new(vec![self.set.update(item)], self.labels.remove(0)),
            _ => Plan::new(vec![self.set.update(item)], "Edit captions"),
        }
    }
}

fn quote(text: &str) -> String {
    if utf16_len(text) > 30 {
        format!("\"{}…\"", first_units(text, 29))
    } else {
        format!("\"{text}\"")
    }
}

/// The text with every run of white space as one space, and none around it.
pub(crate) fn on_one_line(text: &str) -> String {
    let words = text.split(is_white_space).filter(|word| !word.is_empty());
    words.collect::<Vec<_>>().join(" ")
}

impl Cards {
    /// The cards as text, with the ids of their words.
    pub fn list(&self) -> Vec<ListedCard> {
        let cards = self.as_slice().iter();
        cards
            .map(|card| {
                let index_of = |word: Option<&super::CardWord>| word.map_or(0, |word| word.index);
                ListedCard {
                    from: card.from,
                    to: card.to,
                    words: word_ids(index_of(card.words.first()), index_of(card.words.last())),
                    text: card.line_texts().join(" / "),
                }
            })
            .collect()
    }

    /// The frames from the first card to the end of the last.
    pub fn extent(&self) -> Option<(Frame, Frame)> {
        let cards = self.as_slice();
        Some((cards.first()?.from, cards.last()?.to))
    }
}

impl ListedCard {
    pub fn to_value(&self) -> Value {
        Fields::new()
            .value("from", json::number(self.from))
            .value("to", json::number(self.to))
            .text("words", &self.words)
            .text("text", &self.text)
            .into_value()
    }
}
