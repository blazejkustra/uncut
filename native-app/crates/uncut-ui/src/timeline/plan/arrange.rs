//! Putting media on the timeline. With one press pictures go to the end of the main track and
//! sounds on the first free sound track at the playhead; a drag puts them where it lets go.

use uncut_core::plan::{Added, DefaultLengths, Snap, placed_length};
use uncut_model::Media;

use super::super::board::Board;
use super::{Drop, Plan, Planned};

fn lengths(photo: f64) -> DefaultLengths {
    DefaultLengths {
        still: photo,
        ..DefaultLengths::default()
    }
}

/// `photo` is how long a photo becomes, in seconds.
pub fn add_media(board: &Board, media: &Media, photo: f64, playhead: f64) -> Planned {
    let added = board
        .desk()
        .add_media(&media.id, playhead, None, lengths(photo))?;
    Ok(Plan::from(added.plan).selecting(vec![added.item]))
}

/// Puts a dragged media where it is let go, on the lane under it when that takes it.
pub fn drop_media(
    board: &Board,
    media: &Media,
    photo: f64,
    start: f64,
    drop: Drop,
    snap: Option<&Snap>,
) -> Planned {
    let length = placed_length(media, board.fps, photo).unwrap_or(0.0);
    let start = start.round().max(0.0);
    let hit = snap.and_then(|snap| snap.nearest([start, start + length]));
    let frame = hit.map_or(start, |hit| (start + hit.shift).max(0.0));
    let lane = match drop {
        Drop::Lane(lane) => board.lanes.get(lane).map(|lane| lane.id()),
        Drop::Above | Drop::Below => None,
    };
    let Added { plan, item, start } =
        board
            .desk()
            .drop_media(&media.id, frame, lane, None, lengths(photo))?;
    let snapped = hit.filter(|_| start == frame).map(|hit| hit.at);
    let landing = Plan::landing(board, plan)?;
    Ok(landing.stuck_to(snapped).selecting(vec![item]))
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
        add_media(&board, &media, 4.0, playhead)
    }

    #[test]
    fn a_picture_goes_to_the_end_of_the_main_track() {
        let plan = added("video", 90, 5.0).unwrap();
        assert_eq!(
            sent(&plan),
            json!([{ "op": "insert_item", "track": "main",
                "item": { "id": "clip-1", "type": "clip", "media": "n", "in": 0, "duration": 90 } }])
        );
        assert_eq!(plan.select, ["clip-1"]);
        let still = added("image", 0, 5.0).unwrap();
        assert_eq!(sent(&still)[0]["item"]["duration"], 120);
    }

    #[test]
    fn a_video_with_sound_brings_it_linked_onto_a_sound_track() {
        let (board, media) = with_media_of(json!({ "frames": 90, "hasAudio": true }), "video");
        let plans = [
            add_media(&board, &media, 4.0, 5.0),
            drop_media(&board, &media, 4.0, 300.0, Drop::Lane(1), None),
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
        drop_media(&board, &media, 4.0, start, drop, None)
    }

    #[test]
    fn a_picture_dropped_on_the_main_track_shows_where_it_and_the_rest_land() {
        let plan = dropped("video", 105.0, Drop::Lane(1)).unwrap();
        assert_eq!(plan.ghosts.len(), 1);
        assert_eq!((plan.ghosts[0].lane, plan.ghosts[0].is_new), (1, false));
        let (board, _) = with_media("video", 30);
        let made = Board::new(&plan.made(&board).unwrap());
        for place in &plan.places {
            assert_eq!(made.clip(&place.id).unwrap().start, place.start);
        }
        assert_eq!(made.clip("clip-1").unwrap().start, plan.ghosts[0].start);
    }

    #[test]
    fn a_drop_goes_to_a_free_place_or_a_new_track() {
        let plan = dropped("audio", 90.0, Drop::Lane(2)).unwrap();
        assert_eq!(sent(&plan)[0]["item"]["start"], 180);
        let plan = dropped("video", 5.0, Drop::Lane(0)).unwrap();
        assert!(plan.ghosts[0].is_new);
    }

    #[test]
    fn a_media_without_a_length_is_refused() {
        assert!(added("video", 0, 0.0).is_err());
    }
}
