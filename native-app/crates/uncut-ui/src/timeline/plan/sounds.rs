//! Putting sounds of the library on the timeline.

use uncut_core::plan::{Added, LibrarySound, Snap};

use super::super::board::Board;
use super::{Drop, Plan, Planned};

/// Where a sound lands that starts at the playhead, on the first sound track with room for it.
pub fn add_sound(board: &Board, sound: &LibrarySound, playhead: f64) -> Planned {
    let added = board.desk().add_library_sound(sound, playhead)?;
    Ok(Plan::from(added.plan).selecting(vec![added.item]))
}

/// Where a dragged sound lands.
pub fn drop_sound(
    board: &Board,
    sound: &LibrarySound,
    start: f64,
    drop: Drop,
    snap: Option<&Snap>,
) -> Planned {
    let length = (sound.seconds * board.fps).floor();
    let start = start.round().max(0.0);
    let hit = snap.and_then(|snap| snap.nearest([start, start + length]));
    let frame = hit.map_or(start, |hit| (start + hit.shift).max(0.0));
    let lane = match drop {
        Drop::Lane(lane) => board.lanes.get(lane).map(|lane| lane.id()),
        Drop::Above | Drop::Below => None,
    };
    let Added { plan, item, start } = board.desk().drop_library_sound(sound, frame, lane)?;
    let snapped = hit.filter(|_| start == frame).map(|hit| hit.at);
    let landing = Plan::landing(board, plan)?;
    Ok(landing.stuck_to(snapped).selecting(vec![item]))
}

#[cfg(test)]
mod tests {
    use super::super::super::board::tests::sample;
    use super::super::tests::sent;
    use super::*;

    fn pop() -> LibrarySound {
        LibrarySound {
            library_id: "sfx:pop".into(),
            name: "Pop".into(),
            path: Some("media/pop.m4a".into()),
            seconds: 1.0,
            source: None,
            is_music: false,
        }
    }

    #[test]
    fn a_dropped_sound_lands_on_the_lane_under_it_with_its_media() {
        let board = sample();
        let music = board.lanes.iter().position(|lane| lane.id() == "music");
        let drop = Drop::Lane(music.unwrap());
        let plan = drop_sound(&board, &pop(), 40.4, drop, None).unwrap();
        let ops = sent(&plan);
        assert_eq!(ops[0]["media"]["path"], "media/pop.m4a");
        assert_eq!(ops[1]["track"], "music");
        assert_eq!(ops[1]["item"]["start"], 40.0);
        assert_eq!(ops[1]["item"]["duration"], 30.0);
        assert_eq!(plan.ghosts.len(), 1);
    }

    #[test]
    fn a_full_lane_leaves_a_sound_where_it_is_dropped() {
        let board = sample();
        let song = LibrarySound {
            seconds: 60.0,
            is_music: true,
            ..pop()
        };
        let music = board.lanes.iter().position(|lane| lane.id() == "music");
        let drop = Drop::Lane(music.unwrap());
        let full = drop_sound(&board, &song, 0.0, drop, None).unwrap();
        let full = Board::new(&full.made(&board).unwrap());
        let plan = drop_sound(&full, &pop(), 100.0, drop, None).unwrap();
        let ops = sent(&plan);
        let item = ops.as_array().unwrap().last().unwrap();
        assert_ne!(item["track"], "music");
        assert_eq!(item["item"]["start"], 100.0);
    }

    #[test]
    fn dropped_music_ends_with_the_video() {
        let board = sample();
        let song = LibrarySound {
            seconds: 60.0,
            is_music: true,
            ..pop()
        };
        let plan = drop_sound(&board, &song, 20.0, Drop::Below, None).unwrap();
        let ops = sent(&plan);
        let item = &ops.as_array().unwrap().last().unwrap()["item"];
        assert_eq!(item["duration"], 200.0);
        let past = drop_sound(&board, &song, 500.0, Drop::Below, None).unwrap();
        let ops = sent(&past);
        let item = &ops.as_array().unwrap().last().unwrap()["item"];
        assert_eq!(item["duration"], 1800.0);
    }
}
