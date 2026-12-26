//! Putting media on the timeline. With one press pictures go to the end of the main track and
//! sounds on the first free sound track at the playhead; a drag puts them where it lets go.

use serde_json::Value;
use uncut_model::{
    Id, InsertItem, ItemType, Media, MediaKind, Object, Op, TrackKind, timeline::fits_track,
};

use super::super::board::{Board, Lane, LaneKind, Place, locked_lane};
use super::super::snap::Snap;
use super::shift::{
    Drop, nearest_free, new_lane_index, new_lane_over, new_track, snapped_start, track_op,
};
use super::{Ghost, Plan, Planned, drop_transition, free_id, set_gap, with_followers};

/// `photo` is how long a photo becomes, in seconds.
pub fn add_media(board: &Board, media: &Media, photo: f64, playhead: f64) -> Planned {
    let length = length_of(board, media, photo).ok_or_else(|| {
        let name = &media.name;
        format!("{name} has no known length, so it can't go on the timeline.")
    })?;
    match media.kind {
        MediaKind::Audio => add_sound(board, media, length, playhead.floor()),
        _ => add_picture(board, media, length),
    }
}

fn length_of(board: &Board, media: &Media, photo: f64) -> Option<f64> {
    if media.kind == MediaKind::Image {
        return Some((photo * board.fps).round().max(1.0));
    }
    let frames = media.probe.as_ref()?.frames?;
    (frames >= 1.0).then(|| frames.floor())
}

/// Puts a media where the pointer holds it: from a frame on, on a lane or on a new one.
pub fn drop_media(
    board: &Board,
    media: &Media,
    photo: f64,
    start: f64,
    drop: Drop,
    snap: &Snap,
) -> Planned {
    let length = length_of(board, media, photo).ok_or_else(|| {
        let name = &media.name;
        format!("{name} has no known length, so it can't go on the timeline.")
    })?;
    let (item_type, base) = match media.kind {
        MediaKind::Audio => (ItemType::Audio, "audio"),
        _ => (ItemType::Clip, "clip"),
    };
    let id = free_id(board, base, &[]);
    let (start, snapped) = snapped_start(snap, start.round(), length);
    let new = NewItem {
        item: item_of(&id, item_type.as_str(), media, length),
        id,
        length,
        name: media.name.clone(),
    };
    let lane = match drop {
        Drop::Lane(lane) => lane,
        side => {
            let index = new_lane_index(board, item_type, side);
            return Ok(new.on_new_lane(board, index, start, snapped));
        }
    };
    let target = &board.lanes[lane];
    if !fits_track(item_type, &target.track) {
        let index = new_lane_over(item_type, lane, target.kind);
        let index = index.ok_or_else(|| match item_type {
            ItemType::Audio => "Sounds go on the sound tracks.".to_string(),
            _ => format!("Pictures can't go on the {} track.", target.track.name),
        })?;
        return Ok(new.on_new_lane(board, index, start, snapped));
    }
    if target.is_locked() {
        return Err(locked_lane(target));
    }
    match target.is_main() {
        true => new.into_main(board, lane, start, snapped),
        false => Ok(new.on_lane(board, lane, start, snapped)),
    }
}

struct NewItem {
    id: Id,
    item: Object,
    length: f64,
    name: String,
}

impl NewItem {
    fn plan(self, lane: usize, is_new: bool, start: f64, ops: Vec<Op>) -> Plan {
        Plan {
            ops,
            summary: format!("Add {}", self.name),
            ghosts: vec![Ghost {
                lane,
                is_new,
                start,
                duration: self.length,
                name: self.name,
            }],
            select: vec![self.id],
            ..Plan::default()
        }
    }

    fn insert(&mut self, track: &str, field: &str, at: f64) -> InsertItem {
        if at > 0.0 || field == "start" {
            self.item.insert(field.to_string(), Value::from(at as u64));
        }
        InsertItem::new(track.to_string(), std::mem::take(&mut self.item))
    }

    fn on_new_lane(
        mut self,
        board: &Board,
        index: usize,
        start: f64,
        snapped: Option<f64>,
    ) -> Plan {
        let kind = match self.item.get("type").and_then(Value::as_str) {
            Some("audio") => TrackKind::Audio,
            _ => TrackKind::Video,
        };
        let ((track, fields), _) = new_track(board, kind, &[]);
        let ops = vec![
            track_op(fields, index),
            self.insert(&track, "start", start).into(),
        ];
        Plan {
            snapped,
            ..self.plan(index, true, start, ops)
        }
    }

    fn on_lane(mut self, board: &Board, lane: usize, wanted: f64, snapped: Option<f64>) -> Plan {
        let start = nearest_free(board, lane, "", wanted, self.length);
        let track = board.lanes[lane].track.id.clone();
        let ops = vec![self.insert(&track, "start", start).into()];
        Plan {
            snapped: snapped.filter(|_| start == wanted),
            ..self.plan(lane, false, start, ops)
        }
    }

    /// Clips later on the main track stay where they are as long as there is room, else they are
    /// pushed. What is held over the first half of a clip goes before it.
    fn into_main(
        mut self,
        board: &Board,
        lane: usize,
        wanted: f64,
        snapped: Option<f64>,
    ) -> Planned {
        let row = &board.lanes[lane];
        let index = row
            .clips
            .partition_point(|clip| clip.start + clip.duration / 2.0 < wanted);
        let before = index.checked_sub(1).map_or(0.0, |at| row.clips[at].end());
        let start = f64::max(before, wanted);
        let mut op = self.insert(&row.track.id, "gap", start - before);
        op.index = Some(index as f64);
        let mut ops: Vec<Op> = Vec::new();
        ops.extend(row.clips.get(index).and_then(drop_transition));
        ops.push(op.into());
        let mut end = start + self.length;
        let mut places = Vec::new();
        for clip in &row.clips[index..] {
            let now = f64::max(end, clip.start);
            if now - end != clip.item.gap.unwrap_or(0.0) {
                ops.push(set_gap(clip.id(), now - end));
            }
            if now != clip.start {
                places.push(Place {
                    id: clip.item.id.clone(),
                    lane,
                    start: now,
                    duration: clip.duration,
                    source_in: clip.source_in,
                });
            }
            end = now + clip.duration;
        }
        Ok(Plan {
            places: with_followers(board, places)?,
            snapped: snapped.filter(|_| start == wanted),
            ..self.plan(lane, false, start, ops)
        })
    }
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
        return Err(locked_lane(main));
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
        let plan = add_media(&sample(), &media("video", 90), 4.0, 5.0).unwrap();
        assert_eq!(
            sent(&plan),
            json!([{ "op": "insert_item", "track": "main", "index": 3,
                "item": { "id": "clip-1", "type": "clip", "media": "n", "duration": 90, "in": 0 } }])
        );
        let still = add_media(&sample(), &media("image", 0), 4.0, 5.0).unwrap();
        assert_eq!(sent(&still)[0]["item"]["duration"], 120);
    }

    #[test]
    fn a_sound_goes_where_the_playhead_is_on_a_free_track() {
        let plan = add_media(&sample(), &media("audio", 90), 4.0, 5.7).unwrap();
        assert_eq!(sent(&plan)[0]["track"], "music");
        assert_eq!(sent(&plan)[0]["item"]["start"], 5);
    }

    fn dropped(kind: &str, start: f64, drop: Drop) -> Planned {
        drop_media(&sample(), &media(kind, 30), 4.0, start, drop, &Snap::off())
    }

    #[test]
    fn a_picture_dropped_on_the_main_track_pushes_what_it_lands_on() {
        let plan = dropped("video", 105.0, Drop::Lane(1)).unwrap();
        assert_eq!(
            sent(&plan),
            json!([
                { "op": "insert_item", "track": "main", "index": 1,
                  "item": { "id": "clip-1", "type": "clip", "media": "n", "duration": 30, "in": 0, "gap": 5 } },
                { "op": "update_item", "item": "b", "set": { "gap": null } },
            ])
        );
        assert_eq!(plan.ghosts[0].start, 105.0);
        let sound = plan.places.iter().find(|place| place.id == "u").unwrap();
        assert_eq!(sound.start, 135.0);
    }

    #[test]
    fn a_drop_goes_to_a_free_place_or_a_new_track() {
        let plan = dropped("audio", 90.0, Drop::Lane(2)).unwrap();
        assert_eq!(sent(&plan)[0]["item"]["start"], 180);
        let plan = dropped("video", 5.0, Drop::Lane(0)).unwrap();
        assert_eq!((plan.ghosts[0].lane, plan.ghosts[0].is_new), (1, true));
        assert_eq!(
            dropped("audio", 5.0, Drop::Lane(1)).unwrap_err(),
            "Sounds go on the sound tracks."
        );
    }

    #[test]
    fn a_media_without_a_length_is_refused() {
        assert!(add_media(&sample(), &media("video", 0), 4.0, 0.0).is_err());
    }
}
