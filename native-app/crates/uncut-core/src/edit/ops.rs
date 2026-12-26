use serde_json::Value;
use uncut_compat::json;
use uncut_model::{Item, ItemType, Object, Op, ResolveReviewNotes, UpdateMedia, UpdateProject};

use super::draft::{Draft, Halt, Part, merge_into, refuse, refuse_unsafe_keys};
use super::stage::Stage;

const MEDIA_KEYS: [&str; 4] = ["path", "name", "probe", "source"];

const MOTION_BLUR: &str = "motionBlur";

impl Draft {
    pub fn apply(&mut self, op: &Op) -> Result<(), Halt> {
        match op {
            Op::NestItems(op) => self.nest(op),
            Op::UnnestItem(op) => self.unnest(&op.item),
            Op::EditSequence(op) => self.edit_sequence(op),
            Op::DeleteSequence(op) => self.delete_sequence(&op.sequence),
            Op::AddMedia(op) => {
                self.media.push(Part::new(op.media.clone()));
                Ok(())
            }
            Op::UpdateMedia(op) => self.update_media(op),
            Op::DeleteMedia(op) => self.delete_media(&op.media),
            Op::UpdateProject(op) => self.update_project(op),
            Op::ResolveReviewNotes(op) => self.resolve_review_notes(op),
            _ => self.stage()?.apply(op),
        }
    }

    pub fn stage(&mut self) -> Result<Stage<'_>, Halt> {
        Ok(Stage {
            fps: self.fields.read()?.canvas.fps,
            tracks: &mut self.tracks,
            media: &self.media,
            loops: &mut self.loops,
            trail: &mut self.trail,
        })
    }

    /// Every item of the project and its sequences.
    pub fn items(&self) -> impl Iterator<Item = &Part<Item>> {
        let nested = self.sequences.iter().flat_map(|sequence| &sequence.tracks);
        let tracks = self.tracks.iter().chain(nested);
        tracks.flat_map(|track| &track.items)
    }

    fn update_media(&mut self, op: &UpdateMedia) -> Result<(), Halt> {
        let media = self.media.iter_mut().find(|media| media.id() == op.media);
        let Some(media) = media else {
            return refuse(format!("No media \"{}\"", op.media));
        };
        let mut keys = op.set.keys();
        if let Some(key) = keys.find(|key| !MEDIA_KEYS.contains(&key.as_str())) {
            return refuse(format!("update_media can't set \"{key}\""));
        }
        let path = op.set.get("path");
        if path.is_some_and(|path| path.as_str().is_none_or(str::is_empty)) {
            return refuse("update_media: path must be a non-empty string".to_owned());
        }
        media.merge(&op.set)
    }

    fn delete_media(&mut self, id: &str) -> Result<(), Halt> {
        if !self.media.iter().any(|media| media.id() == id) {
            return refuse(format!("No media \"{id}\""));
        }
        for item in self.items() {
            if uses_media(item.read()?, id) {
                let user = item.id();
                return refuse(format!("Media \"{id}\" is still used by \"{user}\""));
            }
        }
        self.media.retain(|media| media.id() != id);
        Ok(())
    }

    /// Motion blur is set field by field, everything else as a whole.
    fn update_project(&mut self, op: &UpdateProject) -> Result<(), Halt> {
        let mut set = op.set.clone();
        if let Some(Value::Object(changes)) = op.set.get(MOTION_BLUR) {
            refuse_unsafe_keys(changes)?;
            let mut blur = match self.fields.object().get(MOTION_BLUR) {
                Some(Value::Object(blur)) => blur.clone(),
                _ => Object::new(),
            };
            merge_into(&mut blur, changes);
            let blur = if blur.is_empty() {
                Value::Null
            } else {
                Value::Object(blur)
            };
            set.insert(MOTION_BLUR.to_owned(), blur);
        }
        self.fields.merge(&set)
    }

    fn resolve_review_notes(&mut self, op: &ResolveReviewNotes) -> Result<(), Halt> {
        let mut project = self.fields.object();
        let notes = project.get("reviewNotes").and_then(Value::as_array);
        let mut notes = notes.cloned().unwrap_or_default();
        let id_of = |note: &Value| note.get("id").and_then(Value::as_str).map(str::to_owned);
        let ids: Vec<_> = notes.iter().map(id_of).collect();
        let is_missing = |id: &&String| !ids.iter().flatten().any(|known| known == *id);
        if let Some(missing) = op.notes.iter().find(is_missing) {
            return refuse(format!("No review note \"{missing}\""));
        }
        for note in notes.iter_mut().filter_map(Value::as_object_mut) {
            let id = note.get("id").and_then(Value::as_str);
            if !id.is_some_and(|id| op.notes.iter().any(|chosen| chosen == id)) {
                continue;
            }
            note.shift_remove("resolved");
            if op.resolved != Some(false) {
                note.insert("resolved".to_owned(), Value::Bool(true));
            }
        }
        json::insert(&mut project, "reviewNotes", Value::Array(notes));
        self.fields = Part::new(project);
        Ok(())
    }
}

/// Whether an item plays a media, captions it, or shows it in an element.
pub(crate) fn uses_media(item: &Item, id: &str) -> bool {
    let is_captioned = item.item_type == ItemType::Captions && item.source.as_deref() == Some(id);
    let mut props = item.props.iter();
    is_captioned || item.media.as_deref() == Some(id) || props.any(|props| refers_to(props, id))
}

/// Whether there is a `{ media: id }` somewhere in the props of an element.
fn refers_to(props: &Object, id: &str) -> bool {
    let is_reference = props.len() == 1 && props.get("media").and_then(Value::as_str) == Some(id);
    is_reference || props.values().any(|value| holds_reference(value, id))
}

fn holds_reference(value: &Value, id: &str) -> bool {
    match value {
        Value::Object(object) => refers_to(object, id),
        Value::Array(list) => list.iter().any(|value| holds_reference(value, id)),
        _ => false,
    }
}
