//! What items of different kinds have in common. Each value goes to those of them that have it.

use gpui::{AnyElement, App};
use uncut_model::{Id, ItemType};

use super::rows::{Items, fact, note};
use super::section::Section;
use super::vision::{placed, warning};
use crate::assets::Icon;
use crate::menus::add_chips;
use crate::parts::Button;
use crate::shell::item_chip;
use crate::theme;
use crate::timeline::board::{Board, Clip};
use crate::timeline::plan::{has_place, sound_of};
use crate::values::{Value, is_sound};

impl<'a> Items<'a> {
    /// Those of the items that fit, led by the first of them.
    pub fn only(&self, fits: impl Fn(&Clip) -> bool) -> Option<Items<'a>> {
        let clips = self.ids.iter().filter_map(|id| self.board.clip(id));
        let ids: Vec<Id> = clips
            .filter(|clip| fits(clip))
            .map(|clip| clip.item.id.clone())
            .collect();
        let lead = self.board.clip(ids.first()?)?;
        Some(Items::new(self.models, self.board, ids, lead))
    }

    pub fn placed(&self) -> Option<Items<'a>> {
        self.only(|clip| has_place(&clip.item))
    }

    /// The sounds among them, and those of their clips.
    fn sounds(&self) -> Option<Items<'a>> {
        let mut ids: Vec<Id> = Vec::new();
        for id in &self.ids {
            let sound = sound_of(self.board, id).map(|sound| sound.id.clone());
            ids.extend(sound.filter(|id| !ids.contains(id)));
        }
        let lead = self.board.clip(ids.first()?)?;
        Some(Items::new(self.models, self.board, ids, lead))
    }
}

pub fn sections(items: &Items, cx: &App) -> Vec<Section> {
    let is_seen = |clip: &Clip| !is_sound(items.board, clip);
    let is_footage = |clip: &Clip| is_seen(clip) && clip.item.item_type == ItemType::Clip;
    let mut sections = Vec::new();
    if let Some(pictures) = items.only(is_seen) {
        let mut rows = vec![pictures.value(Value::Opacity, cx)];
        rows.extend(pictures.placed().map(|placed| placed.alignment()));
        sections.push(Section::new("Picture", rows));
    }
    if let Some(timed) = items.only(Clip::is_timed) {
        sections.push(timed.speed(cx));
    }
    if let Some(clips) = items.only(is_footage) {
        sections.push(clips.adjust(cx));
        sections.push(clips.effects(cx));
    }
    sections.extend(items.sounds().map(|sounds| sounds.volume(cx)));
    if sections.is_empty() {
        sections.push(note_alone());
    }
    sections
}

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

impl Items<'_> {
    /// "3 clips, 1 text, 1 locked".
    fn counts(&self) -> String {
        let clips = || self.ids.iter().filter_map(|id| self.board.clip(id));
        let mut counts: Vec<((&str, &str), usize)> = Vec::new();
        for clip in clips() {
            let noun = noun(self.board, clip);
            match counts.iter_mut().find(|(known, _)| *known == noun) {
                Some((_, count)) => *count += 1,
                None => counts.push((noun, 1)),
            }
        }
        let places = self.ids.iter().filter_map(|id| self.board.find(id));
        let locked = places.filter(|at| self.board.lock_of(*at).is_some());
        let locked = Some((("locked", "locked"), locked.count())).filter(|(_, count)| *count > 0);
        let words = counts
            .into_iter()
            .chain(locked)
            .map(|((one, many), count)| {
                let noun = if count == 1 { one } else { many };
                format!("{count} {noun}")
            });
        words.collect::<Vec<_>>().join(", ")
    }

    /// How many of what are selected, with what is done with all of them.
    pub fn count(&self, cx: &App) -> Section {
        let clips = self.ids.iter().filter_map(|id| self.board.clip(id));
        let chips: Vec<_> = clips.map(|clip| item_chip(clip, self.board.fps)).collect();
        let models = self.models.clone();
        let add = Button::quiet("items to chat", "Add to chat")
            .with_icon(Icon::Mention)
            .named(format!("Add these {} items to the chat", chips.len()))
            .size(theme::SMALL)
            .height(theme::DENSE)
            .on_press(move |_, _, cx| add_chips(chips.clone(), &models, cx));
        let mut rows = vec![
            fact("Selected", self.counts()),
            note("A change goes to every item that has the value."),
        ];
        let seen = self.models.seen.read(cx);
        match seen.asked(self.lead.id()) {
            Some(told) => rows.extend(self.under_way(&told)),
            None => rows.extend(self.behind_person()),
        }
        rows.extend(seen.note(self.lead.id()).map(warning));
        Section::new(format!("{} items", self.ids.len()), rows).beside(add)
    }

    /// Texts go behind whoever is in the clip under them, all with one edit.
    pub fn behind_person(&self) -> Vec<AnyElement> {
        let clips = self.ids.iter().filter_map(|id| self.board.clip(id));
        let mut kinds = clips.map(|clip| clip.item.item_type);
        if !kinds.all(|kind| kind == ItemType::Text) {
            return Vec::new();
        }
        let why = self.board.desk().put_texts_behind(&self.ids).err();
        let first = self.lead.id().to_owned();
        let others = self.ids.iter().filter(|id| **id != first).cloned();
        let texts: Vec<Id> = [first.clone()].into_iter().chain(others).collect();
        let seen = self.models.seen.clone();
        let button = Button::secondary("behind-subject", "Put behind the person")
            .disabled(self.locked.clone().or(why))
            .on_press(move |_, _, cx| {
                seen.update(cx, |seen, cx| seen.put_behind(texts.clone(), cx));
            });
        vec![placed(button)]
    }
}

fn note_alone() -> Section {
    Section::new(
        "Values",
        vec![note("These items have no values in common.")],
    )
}
