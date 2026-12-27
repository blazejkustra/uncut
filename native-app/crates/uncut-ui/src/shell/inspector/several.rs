//! What items of different kinds have in common. Each value goes to those of them that have it.

use gpui::App;
use uncut_model::{Id, ItemType};

use super::rows::{Items, note};
use super::section::Section;
use crate::timeline::board::Clip;
use crate::timeline::plan::sound_of;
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
        let rows = vec![pictures.value(Value::Opacity, cx), pictures.alignment()];
        sections.push(Section::new("Picture", rows));
    }
    if let Some(timed) = items.only(Clip::is_timed) {
        sections.push(timed.speed(cx));
    }
    if let Some(clips) = items.only(is_footage) {
        sections.push(clips.adjust(cx));
    }
    sections.extend(items.sounds().map(|sounds| sounds.volume(cx)));
    if sections.is_empty() {
        sections.push(note_alone());
    }
    let count = Section::new(
        format!("{} items", items.ids.len()),
        vec![note("A change goes to every item that has the value.")],
    );
    std::iter::once(count).chain(sections).collect()
}

fn note_alone() -> Section {
    Section::new(
        "Values",
        vec![note("These items have no values in common.")],
    )
}
