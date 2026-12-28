//! Putting media on the timeline. With one press pictures go to the end of the main track, and
//! sounds and what was generated to the playhead; a drag puts them where it lets go.

use uncut_core::arrange::taken_ids;
use uncut_core::plan::{
    self as core, Added, DefaultLengths, MediaPart, PlaceAt, Snap, inserted_clips, only_sound_note,
    place_media, placed_length, with_sound_pairs,
};
use uncut_model::{Media, MediaKind};

use super::super::board::{Board, LaneKind};
use super::{Drop, Plan, Planned};

fn lengths(photo: f64) -> DefaultLengths {
    DefaultLengths {
        still: photo,
        ..DefaultLengths::default()
    }
}

pub fn is_generated(media: &Media) -> bool {
    let source = media.source.as_ref();
    source.is_some_and(|source| source.module.starts_with("generate."))
}

/// Where one press puts a media, for the names of what does it.
pub fn place_of_added(media: &Media) -> &'static str {
    match media.kind == MediaKind::Audio || is_generated(media) {
        true => "at the playhead",
        false => "to the end of the main track",
    }
}

/// `photo` is how long a photo becomes, in seconds.
pub fn add_media(
    board: &Board,
    media: &Media,
    part: Option<MediaPart>,
    photo: f64,
    playhead: f64,
) -> Planned {
    let desk = board.desk();
    let added = match part.is_none() && is_generated(media) {
        true => desk.add_at_playhead(&media.id, playhead, lengths(photo))?,
        false => desk.add_media(&media.id, playhead, part, lengths(photo))?,
    };
    Ok(Plan::from(added.plan).selecting(vec![added.item]))
}

/// Puts a dragged media where it is let go, on the lane under it when that takes it.
pub fn drop_media(
    board: &Board,
    media: &Media,
    part: Option<MediaPart>,
    photo: f64,
    start: f64,
    drop: Drop,
    snap: Option<&Snap>,
) -> Planned {
    let whole = placed_length(media, board.fps, photo).unwrap_or(0.0);
    let length = part.map_or(whole, |part| part.frames);
    let start = start.round().max(0.0);
    let hit = snap.and_then(|snap| snap.nearest([start, start + length]));
    let frame = hit.map_or(start, |hit| (start + hit.shift).max(0.0));
    let lane = media_lane(board, drop);
    let Added { plan, item, start } =
        board
            .desk()
            .drop_media(&media.id, frame, lane, part, lengths(photo))?;
    let note = only_sound_note(&[media], &plan.ops);
    let snapped = hit.filter(|_| start == frame).map(|hit| hit.at);
    let landing = Plan::landing(board, plan)?;
    let landing = landing.stuck_to(snapped).selecting(vec![item]);
    Ok(landing.moving_the_rest().noting(note))
}

/// Puts several media one after another, from a frame on.
pub fn drop_several(
    board: &Board,
    media: &[&Media],
    photo: f64,
    frame: f64,
    drop: Drop,
) -> Planned {
    let project = board.desk().project();
    let at = PlaceAt {
        track: media_lane(board, drop),
        image_seconds: photo,
        ..PlaceAt::frame(frame)
    };
    let ops = place_media(project, media, at, &mut taken_ids(project))?.ops;
    let clips = inserted_clips(&ops);
    let note = only_sound_note(media, &ops);
    let summary = match media {
        [only] => format!("Add {} to the timeline", only.name),
        several => format!("Add {} files to the timeline", several.len()),
    };
    let ops = with_sound_pairs(project, ops, &clips);
    let plan = Plan::from(core::Plan { ops, summary });
    Ok(plan.selecting(clips).moving_the_rest().noting(note))
}

/// Where the first of some files from elsewhere starts when they are let go.
pub fn start_of_files(
    board: &Board,
    kind: MediaKind,
    start: f64,
    drop: Drop,
    snap: Option<&Snap>,
) -> Planned {
    let start = start.round().max(0.0);
    let hit = snap.and_then(|snap| snap.nearest([start]));
    let frame = hit.map_or(start, |hit| hit.at);
    let desk = board.desk();
    let start = desk.start_of_files(kind, frame, media_lane(board, drop))?;
    Ok(Plan::default().stuck_to(Some(start)))
}

/// The lane under the pointer, when it can hold media.
pub fn media_lane(board: &Board, drop: Drop) -> Option<&str> {
    let Drop::Lane(lane) = drop else { return None };
    let lane = board.lanes.get(lane)?;
    (lane.kind != LaneKind::Text).then(|| lane.id())
}

#[cfg(test)]
mod tests {
    use super::super::super::board::tests::sample;
    use super::super::tests::sent;
    use super::*;
    use serde_json::json;
    use std::sync::Arc;
    use uncut_core::Timeline;
    use uncut_model::JsonField;

    /// The sample with one more media, "n", in its library.
    fn with_media(kind: &str, frames: u64) -> (Board, Media) {
        with_media_of(json!({ "frames": frames }), kind)
    }

    fn with_media_of(probe: serde_json::Value, kind: &str) -> (Board, Media) {
        let media = json!({ "id": "n", "kind": kind, "name": "New", "path": "n", "probe": probe });
        let media = Media::from_value(media).unwrap();
        let mut project = (*sample().project).clone();
        project.media.push(Arc::new(media.clone()));
        (Board::new(&Timeline::new(&Arc::new(project))), media)
    }

    fn added(kind: &str, frames: u64, playhead: f64) -> Planned {
        let (board, media) = with_media(kind, frames);
        add_media(&board, &media, None, 4.0, playhead)
    }

    #[test]
    fn a_video_with_sound_brings_it_linked_onto_a_sound_track() {
        let (board, media) = with_media_of(json!({ "frames": 90, "hasAudio": true }), "video");
        let plans = [
            add_media(&board, &media, None, 4.0, 5.0),
            drop_media(&board, &media, None, 4.0, 300.0, Drop::Lane(1), None),
        ];
        for plan in plans {
            let made = Board::new(&plan.unwrap().made(&board).unwrap());
            let picture = made.clip("clip-1").unwrap();
            let mates = made.mates("clip-1");
            assert_eq!(mates.len(), 1);
            let sound = made.clip(mates[0]).unwrap();
            assert_eq!(sound.item.item_type, uncut_model::ItemType::Audio);
            assert_eq!(
                (sound.start, sound.duration),
                (picture.start, picture.duration)
            );
        }
    }

    #[test]
    fn a_sound_goes_where_the_playhead_is_on_a_free_track() {
        let plan = added("audio", 90, 5.7).unwrap();
        assert_eq!(sent(&plan)[0]["track"], "music");
        assert_eq!(sent(&plan)[0]["item"]["start"], 5);
    }

    fn dropped(kind: &str, start: f64, drop: Drop) -> Planned {
        let (board, media) = with_media(kind, 30);
        drop_media(&board, &media, None, 4.0, start, drop, None)
    }

    #[test]
    fn a_drop_keeps_its_time_and_goes_to_a_free_track_or_a_new_one() {
        let plan = dropped("audio", 90.0, Drop::Lane(2)).unwrap();
        assert_eq!(sent(&plan)[0]["track"], "music");
        assert_eq!(sent(&plan)[0]["item"]["start"], 90);
        let files = start_of_files(&sample(), MediaKind::Audio, 90.0, Drop::Lane(2), None);
        assert_eq!(files.unwrap().snapped, Some(90.0));
        let plan = dropped("video", 5.0, Drop::Lane(0)).unwrap();
        assert!(plan.ghosts[0].is_new);
    }

    #[test]
    fn a_media_without_a_length_is_refused() {
        assert!(added("video", 0, 0.0).is_err());
    }
}
