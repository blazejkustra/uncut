//! Moving clips: along the main track, over free tracks, onto another or a new one.

use uncut_core::plan::{Desk, Drag, Move, NewTrackPlace, Snap, Spot};
use uncut_model::Id;
use uncut_model::timeline::fits_track;

use super::super::board::Board;
use super::{Plan, Planned};

/// Where the pointer holds the dragged clip.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Drop {
    Lane(usize),
    /// Above the first lane or below the last.
    Above,
    Below,
}

/// Moves the clips by some frames, and the first of them to where the pointer is. `solo` leaves
/// linked items where they are.
pub fn move_clips(
    board: &Board,
    ids: &[Id],
    frames: f64,
    drop: Drop,
    snap: Option<&Snap>,
    solo: bool,
) -> Planned {
    let desk = board.desk();
    let leader = ids.first().ok_or("Nothing to move.")?;
    let spot = desk
        .find(leader)
        .ok_or("That item isn't in the project any more.")?;
    if ids.len() > 1 && !desk.is_link_selection(ids) {
        let lanes: Vec<Id> = board
            .lanes
            .iter()
            .map(|lane| lane.track.id.clone())
            .collect();
        let drag = Drag {
            frames,
            lanes_down: lanes_down(spot.lane, drop),
            lanes: &lanes,
        };
        let moved = desk.move_group(ids, &drag, snap)?;
        return Ok(Plan::landing(board, moved.plan)?.stuck_to(moved.snap_at));
    }
    let moved = move_one(desk, &spot, spot.start + frames, drop, snap)?;
    let plan = match solo {
        true => moved.plan.alone(leader),
        false => moved.plan,
    };
    Ok(Plan::landing(board, plan)?.stuck_to(moved.snap_at))
}

fn lanes_down(from: usize, drop: Drop) -> isize {
    match drop {
        Drop::Lane(lane) => lane as isize - from as isize,
        Drop::Above | Drop::Below => 0,
    }
}

/// Over a lane that can't take it the clip stays on its own.
fn move_one(
    desk: &Desk,
    spot: &Spot,
    start: f64,
    drop: Drop,
    snap: Option<&Snap>,
) -> Result<Move, String> {
    let id = &spot.item.id;
    let lane = match drop {
        Drop::Above => return desk.move_to_new_track(id, NewTrackPlace::Top, start, snap),
        Drop::Below => return desk.move_to_new_track(id, NewTrackPlace::Bottom, start, snap),
        Drop::Lane(lane) => lane,
    };
    let tracks = &desk.project().tracks;
    let over = tracks.get(lane).unwrap_or(spot.track);
    let is_other = over.id != spot.track.id;
    let between = desk.new_track_over(spot.item, &over.id);
    if let Some(index) = between.filter(|_| is_other) {
        return desk.move_to_new_track(id, NewTrackPlace::At(index), start, snap);
    }
    let takes = fits_track(spot.item.item_type, over) && over.locked != Some(true);
    let target = if takes { over } else { spot.track };
    desk.move_item(id, &target.id, start, snap)
}

#[cfg(test)]
mod tests {
    use super::super::super::board::tests::{board, sample};
    use super::super::tests::{lands, sent};
    use super::*;
    use serde_json::json;

    fn moved(board: &Board, id: &str, frames: f64, drop: Drop) -> Planned {
        move_clips(board, &[id.to_string()], frames, drop, None, false)
    }

    #[test]
    fn a_main_clip_dragged_right_leaves_a_gap_and_the_rest_stays() {
        let plan = moved(&sample(), "b", -10.0, Drop::Lane(1)).unwrap();
        assert_eq!(
            sent(&plan),
            json!([
                { "op": "set_transition", "item": "c", "transition": null },
                { "op": "update_item", "item": "b", "set": { "gap": 10 } },
                { "op": "update_item", "item": "c", "set": { "gap": 10 } },
            ])
        );
        assert_eq!(lands(&plan, "b"), (110.0, 60.0));
        assert_eq!(lands(&plan, "u"), (110.0, 60.0));
        assert!(
            plan.places
                .iter()
                .all(|place| place.id != "c" || place.start == 180.0)
        );
    }

    #[test]
    fn a_main_clip_past_its_neighbours_middle_changes_the_order() {
        let plan = moved(&sample(), "a", 120.0, Drop::Lane(1)).unwrap();
        let ops = sent(&plan);
        assert_eq!(
            ops[1],
            json!({ "op": "move_item", "item": "a", "index": 1 })
        );
        assert_eq!(lands(&plan, "a"), (180.0, 100.0));
        assert_eq!(lands(&plan, "c"), (280.0, 40.0));
        assert_eq!(lands(&plan, "s"), (180.0, 100.0));
    }

    #[test]
    fn a_clip_put_back_sends_nothing() {
        let plan = moved(&sample(), "b", 0.0, Drop::Lane(1)).unwrap();
        assert!(plan.ops.is_empty());
        let plan = moved(&sample(), "t", 0.4, Drop::Lane(0)).unwrap();
        assert!(plan.ops.is_empty());
    }

    #[test]
    fn a_free_clip_lands_on_the_nearest_free_spot() {
        let board = board(json!([
            { "id": "main", "kind": "video", "name": "Main", "role": "main", "items": [] },
            { "id": "s", "kind": "audio", "name": "Sound", "items": [
                { "id": "x", "type": "audio", "media": "m", "in": 0, "start": 0, "duration": 50 },
                { "id": "y", "type": "audio", "media": "m", "in": 0, "start": 100, "duration": 50 },
            ]},
        ]));
        let plan = moved(&board, "x", 80.0, Drop::Lane(1)).unwrap();
        assert_eq!(lands(&plan, "x"), (50.0, 50.0));
        assert_eq!(
            sent(&plan),
            json!([{ "op": "move_item", "item": "x", "start": 50 }])
        );
        let onto_music = moved(&sample(), "u", 20.0, Drop::Lane(3)).unwrap();
        assert_eq!(
            sent(&onto_music),
            json!([{ "op": "move_item", "item": "u", "track": "music", "start": 140 }])
        );
    }

    #[test]
    fn a_sound_dragged_in_its_lane_takes_its_clip_along() {
        let plan = moved(&sample(), "u", -10.0, Drop::Lane(2)).unwrap();
        assert_eq!(lands(&plan, "b"), (110.0, 60.0));
        assert_eq!(lands(&plan, "u"), (110.0, 60.0));
        let alone = move_clips(&sample(), &["u".into()], -10.0, Drop::Lane(2), None, true);
        assert_eq!(
            sent(&alone.unwrap()),
            json!([{ "op": "move_item", "item": "u", "start": 110, "solo": true }])
        );
    }

    #[test]
    fn a_picture_over_a_text_track_gets_a_track_under_it() {
        let plan = moved(&sample(), "c", 0.0, Drop::Lane(0)).unwrap();
        assert_eq!(plan.ghosts[0].lane, 1);
        let ops = sent(&plan);
        assert_eq!(ops[0]["track"]["name"], "Video");
        assert_eq!(ops[1]["track"], ops[0]["track"]["id"]);
        let below = moved(&sample(), "c", 0.0, Drop::Below).unwrap();
        assert_eq!(below.ghosts[0].lane, 2);
        let sound = moved(&sample(), "s", 0.0, Drop::Below).unwrap();
        assert_eq!(sound.ghosts[0].lane, 4);
    }

    #[test]
    fn a_clip_stays_on_its_track_over_one_it_does_not_fit() {
        let plan = moved(&sample(), "a", 0.0, Drop::Lane(2)).unwrap();
        assert!(plan.ops.is_empty());
    }

    #[test]
    fn edges_stick_and_say_where() {
        let board = sample();
        let targets = board.desk().snap_targets(300.0, &["t".into()].into(), None);
        let snap = Snap {
            targets,
            threshold: super::super::pull(2.0),
        };
        let plan = move_clips(
            &board,
            &["t".into()],
            88.0,
            Drop::Lane(0),
            Some(&snap),
            false,
        )
        .unwrap();
        assert_eq!(plan.snapped, Some(100.0));
        assert_eq!(lands(&plan, "t"), (100.0, 50.0));
    }

    #[test]
    fn several_clips_keep_their_distances() {
        let ids = ["b".to_string(), "t".to_string()];
        let plan = move_clips(&sample(), &ids, 5.0, Drop::Lane(0), None, false).unwrap();
        assert_eq!(lands(&plan, "b").0, 125.0);
        assert_eq!(lands(&plan, "u").0, 125.0);
        assert_eq!(lands(&plan, "c").0, 185.0);
        assert_eq!(lands(&plan, "t").0, 15.0);
        let far_left = move_clips(&sample(), &ids, -500.0, Drop::Lane(0), None, false);
        assert_eq!(lands(&far_left.unwrap(), "t").0, 0.0);
    }
}
