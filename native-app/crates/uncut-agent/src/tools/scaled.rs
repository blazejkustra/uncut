//! The scale of a clip takes its box along, unless the agent says that it zooms inside of it.

use std::sync::Arc;

use serde_json::Value;
use uncut_core::scaling::scaled_with_its_box;
use uncut_model::{Item, JsonField as _, Project, Track};

/// Says so in the clips that these ops put in or change.
pub fn scale_with_boxes(project: &Project, ops: &mut [Value]) {
    scale_on(project, &project.tracks, ops);
}

fn scale_on(project: &Project, tracks: &[Arc<Track>], ops: &mut [Value]) {
    for op in ops {
        match op["op"].as_str() {
            Some("insert_item") => scale_new(project, &mut op["item"]),
            Some("add_track") => {
                let items = op.pointer_mut("/track/items").and_then(Value::as_array_mut);
                items
                    .into_iter()
                    .flatten()
                    .for_each(|item| scale_new(project, item));
            }
            Some("update_item") => scale_changed(project, tracks, op),
            Some("edit_sequence") => {
                let mut sequences = project.sequences.iter().flatten();
                let sequence = sequences.find(|it| op["sequence"] == *it.id);
                if let (Some(sequence), Some(ops)) =
                    (sequence, op.get_mut("ops").and_then(Value::as_array_mut))
                {
                    scale_on(project, &sequence.tracks, ops);
                }
            }
            _ => {}
        }
    }
}

fn scale_new(project: &Project, item: &mut Value) {
    if let Some(transform) = scaled(project, None, item) {
        item["transform"] = transform;
    }
}

fn scale_changed(project: &Project, tracks: &[Arc<Track>], op: &mut Value) {
    let mut items = tracks.iter().flat_map(|track| &track.items);
    let own = items.find(|item| op["item"] == *item.id);
    let (Some(own), Some(set)) = (own, op["set"].as_object_mut()) else {
        return;
    };
    if !set.contains_key("transform") && !set.contains_key("keys") {
        return;
    }
    let mut after = own.to_value();
    for (key, value) in set.iter() {
        after[key] = value.clone();
    }
    if let Some(fields) = after.as_object_mut() {
        fields.retain(|_, value| !value.is_null());
    }
    if let Some(transform) = scaled(project, Some(own), &after) {
        set.insert("transform".into(), transform);
    }
}

fn scaled(project: &Project, before: Option<&Item>, after: &Value) -> Option<Value> {
    let after = Item::from_value(after.clone()).ok()?;
    let media = after.media.as_ref();
    let media = media.and_then(|id| project.media.iter().find(|it| it.id == *id));
    let transform = scaled_with_its_box(&project.canvas, media.map(|it| &**it), before, &after)?;
    Some(transform.to_value())
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn a_zoom_takes_the_box_along_unless_it_is_told_not_to() {
        let project = json!({
            "format": "uncut/0", "name": "Zooms",
            "canvas": { "width": 1920, "height": 1080, "fps": 30 },
            "media": [],
            "tracks": [{ "id": "V1", "name": "V1", "kind": "video", "main": true, "items": [
                { "id": "a", "type": "clip", "duration": 60 },
            ] }],
        });
        let project = Project::from_value(project).unwrap();
        let mut ops = [
            json!({ "op": "update_item", "item": "a", "set": { "keys": [
                { "frame": 0, "scale": 1, "x": 0 }, { "frame": 59, "scale": 2, "x": 400 },
            ] } }),
            json!({ "op": "update_item", "item": "a", "set": { "transform": {
                "scale": 2, "scaleBox": false,
            } } }),
            json!({ "op": "insert_item", "track": "V1", "item": {
                "id": "b", "type": "clip", "duration": 60, "transform": { "scale": 1.5 },
            } }),
            json!({ "op": "update_item", "item": "a", "set": { "name": "A" } }),
        ];
        scale_with_boxes(&project, &mut ops);
        assert_eq!(ops[0]["set"]["transform"], json!({ "scaleBox": true }));
        assert_eq!(ops[1]["set"]["transform"]["scaleBox"], false);
        assert_eq!(
            ops[2]["item"]["transform"],
            json!({ "scale": 1.5, "scaleBox": true })
        );
        assert_eq!(ops[3]["set"], json!({ "name": "A" }));
    }
}
