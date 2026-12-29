use std::collections::HashMap;
use std::sync::Arc;

use serde_json::Value;
use uncut_model::{ItemType, JsonField, Object, Op, Problem, Project, Track};

/// Keys an item can have and its type may ignore.
#[derive(Clone, Copy)]
enum Keys {
    Box,
    Volume,
}

impl Keys {
    const ALL: [Self; 2] = [Self::Box, Self::Volume];

    fn field(self) -> &'static str {
        match self {
            Self::Box => "keys",
            Self::Volume => "gainKeys",
        }
    }

    /// What to do instead on a type that ignores them.
    fn instead(self, item_type: ItemType) -> Option<&'static str> {
        use ItemType::{Audio, Captions, Graphic, Text};
        match (self, item_type) {
            (Self::Box, Graphic) => Some(
                "a graphic draws itself: animate it in its own HTML (render(t)), move its parts with graphic_elements (x, y, scale, opacity per element), or fade it with animation in/out or transform.opacity",
            ),
            (Self::Box, Audio) => {
                Some("a sound has no picture: gainKeys change its volume over time")
            }
            (Self::Box, Captions) => {
                Some("captions follow their speech and have no box to move: style places them")
            }
            (Self::Volume, Graphic) => Some("a graphic has no sound"),
            (Self::Volume, Text) => Some("a text has no sound"),
            (Self::Volume, Captions) => {
                Some("captions have no sound: gainKeys go on the clip or sound they caption")
            }
            _ => None,
        }
    }

    fn are_in(self, fields: &Object) -> bool {
        let keys = fields.get(self.field()).and_then(Value::as_array);
        keys.is_some_and(|keys| !keys.is_empty())
    }
}

/// An item as it was before the edit.
#[derive(Clone, Copy, Default)]
struct Known {
    item_type: Option<ItemType>,
    has_box_keys: bool,
    has_volume_keys: bool,
}

impl Known {
    fn has(self, keys: Keys) -> bool {
        match keys {
            Keys::Box => self.has_box_keys,
            Keys::Volume => self.has_volume_keys,
        }
    }

    fn inserted(item: &Object) -> Self {
        let item_type = item.get("type").and_then(Value::as_str);
        Self {
            item_type: item_type.and_then(ItemType::parse),
            has_box_keys: Keys::Box.are_in(item),
            has_volume_keys: Keys::Volume.are_in(item),
        }
    }

    /// The problem when these fields give the item keys that it ignores and never had.
    fn problem_with(self, id: &str, fields: &Object, path: &str) -> Option<Problem> {
        let item_type = self.item_type?;
        Keys::ALL.into_iter().find_map(|keys| {
            let instead = keys.instead(item_type)?;
            if !keys.are_in(fields) || self.has(keys) {
                return None;
            }
            let field = keys.field();
            let message =
                format!("\"{id}\" is a {item_type} item, which ignores {field}: {instead}.");
            Some(Problem::new(
                "inert-field",
                format!("{path}/{field}"),
                message,
            ))
        })
    }
}

/// What is wrong with ops that give an item keys its type ignores. An agent believes then that it
/// animated something, so its edit is refused.
pub fn inert_field_problem(project: &Project, ops: &[Op]) -> Option<Problem> {
    problem_in(project, &project.tracks, ops, "/ops")
}

fn problem_in(project: &Project, tracks: &[Arc<Track>], ops: &[Op], path: &str) -> Option<Problem> {
    let mut items = known_items(tracks);
    ops.iter().enumerate().find_map(|(index, op)| {
        let path = format!("{path}/{index}");
        match op {
            Op::InsertItem(op) => {
                let id = op.item.get("id").and_then(Value::as_str)?;
                let inserted = Known::inserted(&op.item);
                let before = items.insert(id.to_owned(), inserted).unwrap_or_default();
                let known = Known {
                    item_type: inserted.item_type,
                    ..before
                };
                known.problem_with(id, &op.item, &format!("{path}/item"))
            }
            Op::UpdateItem(op) => {
                let known = items.get(&op.item)?;
                known.problem_with(&op.item, &op.set, &format!("{path}/set"))
            }
            Op::EditSequence(op) => {
                let sequence = project.sequence(&op.sequence);
                let tracks = sequence.map_or(&[][..], |sequence| &sequence.tracks);
                problem_in(project, tracks, &op.ops, &format!("{path}/ops"))
            }
            _ => None,
        }
    })
}

fn known_items(tracks: &[Arc<Track>]) -> HashMap<String, Known> {
    let items = tracks.iter().flat_map(|track| &track.items);
    let known = items.map(|item| {
        let known = Known {
            item_type: Some(item.item_type),
            has_box_keys: item.keys.as_ref().is_some_and(|keys| !keys.is_empty()),
            has_volume_keys: item.gain_keys.as_ref().is_some_and(|keys| !keys.is_empty()),
        };
        (item.id.clone(), known)
    });
    known.collect()
}

/// Lines for an agent about the places and sizes that its ops give to graphics, which always fill the
/// canvas. What an item had before is no news: a transform is sent whole.
pub fn ignored_places(project: &Project, ops: &[Op]) -> Vec<String> {
    ignored_in(project, &project.tracks, ops)
}

fn ignored_in(project: &Project, tracks: &[Arc<Track>], ops: &[Op]) -> Vec<String> {
    let mut graphics = graphics_in(tracks);
    let mut lines = Vec::new();
    for op in ops {
        match op {
            Op::InsertItem(op) => {
                let field = |name| op.item.get(name).and_then(Value::as_str);
                if let (Some("graphic"), Some(id)) = (field("type"), field("id")) {
                    lines.extend(ignored_place(id, &op.item, &Object::new()));
                    graphics.insert(id.to_owned(), Object::new());
                }
            }
            Op::UpdateItem(op) => {
                let before = graphics.get(&*op.item);
                lines.extend(before.and_then(|before| ignored_place(&op.item, &op.set, before)));
            }
            Op::EditSequence(op) => {
                let sequence = project.sequence(&op.sequence);
                let tracks = sequence.map_or(&[][..], |sequence| &sequence.tracks);
                lines.extend(ignored_in(project, tracks, &op.ops));
            }
            _ => {}
        }
    }
    lines
}

/// The transforms of the graphics.
fn graphics_in(tracks: &[Arc<Track>]) -> HashMap<String, Object> {
    let items = tracks.iter().flat_map(|track| &track.items);
    let graphics = items.filter(|item| item.item_type == ItemType::Graphic);
    let transforms = graphics.map(|item| {
        let transform = item.transform.as_ref().map(JsonField::to_value);
        let transform = transform.and_then(|it| it.as_object().cloned());
        (item.id.to_string(), transform.unwrap_or_default())
    });
    transforms.collect()
}

fn ignored_place(id: &str, fields: &Object, before: &Object) -> Option<String> {
    let transform = fields.get("transform")?.as_object()?;
    let new = transform.iter().filter(|(name, value)| {
        *name != "opacity" && !value.is_null() && before.get(name.as_str()) != Some(value)
    });
    let names: Vec<&str> = new.map(|(name, _)| name.as_str()).collect();
    (!names.is_empty()).then(|| {
        let names = names.join(", ");
        format!(
            "\"{id}\" is a graphic item, which fills the canvas: transform {names} has no effect on it. Move or scale its parts with graphic_elements (x, y, scale per element), or change its script."
        )
    })
}
