//! Putting media on the timeline with one press: pictures at the end of the main track, sounds on
//! the first free sound track at the playhead.

use serde_json::Value;
use uncut_model::{InsertItem, Media, MediaKind, Object, TrackKind};

use super::super::board::{Board, Lane, LaneKind};
use super::shift::{new_track, track_op};
use super::{Plan, Planned, free_id};

const STILL_SECONDS: f64 = 5.0;

pub fn add_media(board: &Board, media: &Media, playhead: f64) -> Planned {
    let length = length_of(board, media).ok_or_else(|| {
        let name = &media.name;
        format!("{name} has no known length, so it can't go on the timeline.")
    })?;
    match media.kind {
        MediaKind::Audio => add_sound(board, media, length, playhead.floor()),
        _ => add_picture(board, media, length),
    }
}

fn length_of(board: &Board, media: &Media) -> Option<f64> {
    if media.kind == MediaKind::Image {
        return Some((STILL_SECONDS * board.fps).round().max(1.0));
    }
    let frames = media.probe.as_ref()?.frames?;
    (frames >= 1.0).then(|| frames.floor())
}

fn item_of(id: &str, kind: &str, media: &Media, length: f64) -> Object {
    let mut item = Object::from_iter([
        ("id".to_string(), Value::from(id)),
        ("type".to_string(), kind.into()),
        ("media".to_string(), media.id.clone().into()),
        ("duration".to_string(), Value::from(length as u64)),
    ]);
    if media.kind != MediaKind::Image {
        item.insert("in".to_string(), Value::from(0));
    }
    item
}

fn add_picture(board: &Board, media: &Media, length: f64) -> Planned {
    let main = board.main().map(|main| &board.lanes[main]);
    let main = main.ok_or("This project has no main track.")?;
    if main.is_locked() {
        return Err(super::super::board::locked_lane(main));
    }
    let id = free_id(board, "clip", &[]);
    let mut op = InsertItem::new(main.track.id.clone(), item_of(&id, "clip", media, length));
    op.index = Some(main.clips.len() as f64);
    Ok(Plan {
        ops: vec![op.into()],
        summary: format!("Add {}", media.name),
        select: vec![id],
        ..Plan::default()
    })
}

fn add_sound(board: &Board, media: &Media, length: f64, start: f64) -> Planned {
    let id = free_id(board, "audio", &[]);
    let mut item = item_of(&id, "audio", media, length);
    item.insert("start".to_string(), Value::from(start as u64));
    let any_solo = board.lanes.iter().any(Lane::is_solo);
    let is_heard = |lane: &&Lane| {
        let is_open = lane.kind == LaneKind::Sound && !lane.is_locked();
        is_open && !lane.is_muted() && (!any_solo || lane.is_solo())
    };
    let mut lanes = board.lanes.iter().filter(is_heard);
    let free = lanes.find(|lane| lane.is_free(start, length, &[]));
    let mut ops = Vec::new();
    let track = match free {
        Some(lane) => lane.track.id.clone(),
        None => {
            let ((id, fields), _) = new_track(board, TrackKind::Audio, &[]);
            ops.push(track_op(fields, board.lanes.len()));
            id
        }
    };
    ops.push(InsertItem::new(track, item).into());
    Ok(Plan {
        ops,
        summary: format!("Add {}", media.name),
        select: vec![id],
        ..Plan::default()
    })
}

#[cfg(test)]
mod tests {
    use super::super::super::board::tests::sample;
    use super::super::tests::sent;
    use super::*;
    use serde_json::json;
    use uncut_model::JsonField;

    fn media(kind: &str, frames: u64) -> Media {
        let media = json!({ "id": "n", "kind": kind, "name": "New", "path": "n", "probe": { "frames": frames } });
        Media::from_value(media).unwrap()
    }

    #[test]
    fn a_picture_goes_to_the_end_of_the_main_track() {
        let plan = add_media(&sample(), &media("video", 90), 5.0).unwrap();
        assert_eq!(
            sent(&plan),
            json!([{ "op": "insert_item", "track": "main", "index": 3,
                "item": { "id": "clip-1", "type": "clip", "media": "n", "duration": 90, "in": 0 } }])
        );
        let still = add_media(&sample(), &media("image", 0), 5.0).unwrap();
        assert_eq!(sent(&still)[0]["item"]["duration"], 150);
    }

    #[test]
    fn a_sound_goes_where_the_playhead_is_on_a_free_track() {
        let plan = add_media(&sample(), &media("audio", 90), 5.7).unwrap();
        assert_eq!(sent(&plan)[0]["track"], "music");
        assert_eq!(sent(&plan)[0]["item"]["start"], 5);
    }

    #[test]
    fn a_media_without_a_length_is_refused() {
        assert!(add_media(&sample(), &media("video", 0), 0.0).is_err());
    }
}
