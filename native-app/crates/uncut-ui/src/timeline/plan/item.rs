//! Changes of the fields of an item, a track or the project.

use serde_json::Value;
use uncut_core::component::DRAWN_COMPONENTS;
use uncut_model::{
    Id, Item, JsonField, Object, Op, Project, Track, UpdateItem, UpdateProject, UpdateTrack,
};

use super::super::board::Board;
use super::{Plan, Planned, placed};

const LONGEST_NAME: usize = 100;

pub fn one(key: &str, value: impl Into<Value>) -> Object {
    Object::from_iter([(key.to_string(), value.into())])
}

pub(super) fn single(op: impl Into<Op>, summary: impl Into<String>) -> Plan {
    Plan {
        ops: vec![op.into()],
        summary: summary.into(),
        ..Plan::default()
    }
}

/// Only what is different from now. A null takes a field away.
fn changed(now: &Value, set: Object) -> Object {
    let wanted = set.into_iter();
    let differs = |(key, value): &(String, Value)| match now.get(key) {
        Some(now) => now != value,
        None => !value.is_null(),
    };
    wanted.filter(differs).collect()
}

pub fn set_item(board: &Board, id: &str, set: Object, summary: impl Into<String>) -> Planned {
    let item = &board.at(placed(board, id)?).item;
    let set = changed(&item.to_value(), set);
    if set.is_empty() {
        return Ok(Plan::default());
    }
    Ok(single(UpdateItem::new(id.to_string(), set), summary))
}

/// A track as edits of it find it.
pub fn track<'a>(board: &'a Board, id: &str) -> Result<&'a Track, String> {
    let mut lanes = board.lanes.iter();
    let lane = lanes.find(|lane| lane.track.id == id);
    lane.map(|lane| &*lane.track)
        .ok_or("That track isn't in the project any more.".to_string())
}

/// A property of a component. A null takes it away.
pub fn set_prop(board: &Board, id: &str, key: &str, value: Value) -> Planned {
    let clip = board.at(placed(board, id)?);
    let mut props = clip.item.props.clone().unwrap_or_default();
    match value {
        Value::Null => props.shift_remove(key),
        value => props.insert(key.to_string(), value),
    };
    set_item(
        board,
        id,
        one("props", props),
        format!("Change {}", clip.name),
    )
}

/// The entries of a list of a component, those of its manifest when it has none of its own.
pub fn entries_of(item: &Item, key: &str) -> Vec<Value> {
    let own = item.props.as_ref().and_then(|props| props.get(key));
    let manifest = || {
        let mut manifests = DRAWN_COMPONENTS.iter();
        manifests.find(|manifest| manifest["id"].as_str() == item.component.as_deref())
    };
    let entries = own.or_else(|| manifest()?["component"]["defaults"].get(key));
    entries
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default()
}

/// A list of a component with a change of its entries.
pub fn set_entries(
    board: &Board,
    id: &str,
    key: &str,
    change: impl FnOnce(&mut Vec<Value>),
) -> Planned {
    let item = &board.at(placed(board, id)?).item;
    let mut entries = entries_of(item, key);
    change(&mut entries);
    set_prop(board, id, key, entries.into())
}

/// A field of one entry of a list. A null takes it away.
pub fn set_entry(
    board: &Board,
    id: &str,
    (key, index, field): (&str, usize, &str),
    value: Value,
) -> Planned {
    set_entries(board, id, key, |entries| {
        let entry = entries.get_mut(index).and_then(Value::as_object_mut);
        if let Some(entry) = entry {
            match value {
                Value::Null => entry.shift_remove(field),
                value => entry.insert(field.to_string(), value),
            };
        }
    })
}

pub fn set_track(track: &Track, set: Object, summary: impl Into<String>) -> Plan {
    let mut now = track.to_value();
    if let Some(now) = now.as_object_mut() {
        now.shift_remove("items");
    }
    let set = changed(&now, set);
    if set.is_empty() {
        return Plan::default();
    }
    single(UpdateTrack::new(track.id.clone(), set), summary)
}

pub fn set_project(project: &Project, set: Object, summary: impl Into<String>) -> Plan {
    let master = project.master.as_ref().map(JsonField::to_value);
    let blur = project.motion_blur.as_ref().map(JsonField::to_value);
    let fields = [
        ("name", Some(project.name.clone().into())),
        ("canvas", Some(project.canvas.to_value())),
        ("master", master),
        ("motionBlur", blur),
    ];
    let now = fields
        .into_iter()
        .filter_map(|(key, value)| Some((key.to_string(), value?)));
    let now = now.collect();
    let set = changed(&Value::Object(now), set);
    if set.is_empty() {
        return Plan::default();
    }
    single(UpdateProject::new(set), summary)
}

pub fn rename_project(board: &Board, name: &str) -> Planned {
    let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
    if name.is_empty() {
        return Err("A project needs a name.".into());
    }
    let name: String = name.chars().take(LONGEST_NAME).collect();
    Ok(set_project(
        &board.project,
        one("name", name),
        "Rename the project",
    ))
}

/// The transition from the item before, with its module and its length, or none. The core keeps the
/// length to what the clips have.
pub fn set_transition(board: &Board, id: &str, transition: Option<(&str, f64)>) -> Planned {
    let desk = board.desk();
    let plan = match transition {
        Some((module, length)) => return transition_of(board, id, module, Some(length)),
        None => desk.remove_transition(id),
    };
    plan.map(Plan::from)
}

/// A transition on the cut before a clip, which says so when it got fewer frames than asked for.
pub fn transition_of(board: &Board, id: &str, module: &str, length: Option<f64>) -> Planned {
    let desk = board.desk();
    let plan = desk.set_transition(id, module, length)?;
    let note = length.and_then(|length| desk.shortened_note(id, module, length));
    Ok(Plan::from(plan).noting(note))
}

/// One edit of several items, each planned on what the ones before leave. Items it can't be done
/// to stay as they are; when that is all of them, the first one's reason is the answer.
pub fn for_all(board: &Board, ids: &[Id], plan: impl Fn(&Board, &str) -> Planned) -> Planned {
    if let [id] = ids {
        return plan(board, id);
    }
    let mut whole = Plan::default();
    let mut changed = 0;
    let mut problem = None;
    let mut now = None;
    for id in ids {
        let one = match plan(now.as_ref().unwrap_or(board), id) {
            Ok(one) => one,
            Err(why) => {
                problem.get_or_insert(why);
                continue;
            }
        };
        if one.ops.is_empty() {
            continue;
        }
        changed += 1;
        whole.moves_footage |= one.moves_footage;
        whole.note = whole.note.or(one.note);
        whole.ops.extend(one.ops);
        if whole.summary.is_empty() {
            whole.summary = one.summary;
        }
        now = whole.made(board).map(|timeline| Board::new(&timeline));
    }
    if changed > 1 {
        whole.summary = format!("{} and {} more", whole.summary, changed - 1);
    }
    match problem.filter(|_| changed == 0) {
        Some(problem) => Err(problem),
        None => Ok(whole),
    }
}

#[cfg(test)]
mod tests {
    use super::super::super::board::tests::sample;
    use super::super::tests::sent;
    use super::*;
    use serde_json::json;

    #[test]
    fn what_stays_the_same_is_no_edit() {
        let board = sample();
        let clip = &board.lanes[board.main().unwrap()].clips[0];
        let same = one("duration", clip.item.to_value()["duration"].clone());
        assert!(
            set_item(&board, clip.id(), same, "")
                .unwrap()
                .ops
                .is_empty()
        );
        let nothing = one("fadeIn", Value::Null);
        assert!(
            set_item(&board, clip.id(), nothing, "")
                .unwrap()
                .ops
                .is_empty()
        );
        let plan = set_item(&board, clip.id(), one("fadeIn", 12), "Fade").unwrap();
        assert_eq!(sent(&plan)[0]["set"], json!({ "fadeIn": 12 }));
    }

    #[test]
    fn several_items_change_in_one_edit() {
        let board = sample();
        let clips = &board.lanes[board.main().unwrap()].clips;
        let ids: Vec<Id> = clips.iter().take(2).map(|it| it.item.id.clone()).collect();
        let fade = |board: &Board, id: &str| set_item(board, id, one("fadeIn", 12), "Fade");
        let plan = for_all(&board, &ids, fade).unwrap();
        assert_eq!(plan.ops.len(), 2);
        assert_eq!(plan.summary, "Fade and 1 more");
    }
}
