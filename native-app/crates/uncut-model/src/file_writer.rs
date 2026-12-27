use std::collections::HashMap;
use std::ops::Range;
use std::sync::Arc;

use serde_json::Value;
use uncut_compat::json::{Object, Writer};

use crate::fields::JsonField;
use crate::project::{FILE_INDENT, Item, Project, Track};

/// Writes one project again and again as it changes. The texts of items that stay are used again,
/// so an edit costs what it changes.
#[derive(Debug, Default)]
pub struct FileWriter {
    text: String,
    items: ItemsByAddress,
}

type ItemsByAddress = HashMap<usize, WrittenItem>;

#[derive(Debug)]
struct WrittenItem {
    /// Keeps its address from being given to another item.
    _item: Arc<Item>,
    place: Range<usize>,
}

impl FileWriter {
    /// The same as `Project::to_file_text`.
    pub fn text_of(&mut self, project: &Project) -> String {
        let mut text = String::with_capacity(self.text.len() + self.text.len() / 8);
        let mut items = HashMap::with_capacity(self.items.len());
        let fields = Project {
            tracks: Vec::new(),
            ..project.clone()
        };
        let mut writer = Writer::pretty(&mut text, FILE_INDENT);
        writer.object_with(&object(&fields), 0, |writer, key, value, depth| {
            if key != "tracks" {
                return writer.value(value, depth);
            }
            writer.list_of(&project.tracks, depth, |writer, track, depth| {
                self.write_track(writer, track, depth, &mut items);
            });
        });
        text.push('\n');
        self.text.clone_from(&text);
        self.items = items;
        text
    }

    fn write_track(
        &self,
        writer: &mut Writer,
        track: &Track,
        depth: usize,
        items: &mut ItemsByAddress,
    ) {
        let fields = object(&track.without_items());
        writer.object_with(&fields, depth, |writer, key, value, depth| {
            if key != "items" {
                return writer.value(value, depth);
            }
            writer.list_of(&track.items, depth, |writer, item, depth| {
                let (start, address) = (writer.len(), Arc::as_ptr(item).addr());
                match self.items.get(&address) {
                    Some(written) => writer.written(&self.text[written.place.clone()]),
                    None => writer.value(&item.to_value(), depth),
                }
                let written = WrittenItem {
                    _item: Arc::clone(item),
                    place: start..writer.len(),
                };
                items.insert(address, written);
            });
        });
    }
}

fn object(part: &impl JsonField) -> Object {
    match part.to_value() {
        Value::Object(object) => object,
        _ => Object::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::patch::projects::tests::versions;

    #[test]
    fn a_text_written_in_parts_is_the_whole_one() {
        let mut writer = FileWriter::default();
        let versions = versions();
        for project in versions.iter().chain(versions.iter().rev()) {
            assert_eq!(writer.text_of(project), project.to_file_text());
        }
    }

    #[test]
    fn only_items_that_changed_are_written_again() {
        let mut writer = FileWriter::default();
        let versions = versions();
        writer.text_of(&versions[0]);
        writer.text = writer.text.replace("\"start\"", "\"START\"");
        let text = writer.text_of(&versions[1]);
        assert_eq!(text.matches("\"START\"").count(), 6);
        assert_eq!(text.matches("\"start\"").count(), 1);
    }
}
