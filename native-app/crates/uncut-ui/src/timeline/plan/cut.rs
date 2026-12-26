//! Splitting, deleting and closing up.

use uncut_model::{DeleteItem, Id, ItemType, Op, SplitItem};

use super::super::board::{At, Board, Clip, LaneKind, locked_lane};
use super::shift::pull_left;
use super::{
    Plan, Planned, base_of, count, drop_transition, free_id, placed, set_gap, with_followers,
};

const FURTHER: &str = "That's too close to a transition to split there.";

fn is_inside(clip: &Clip, frame: f64) -> bool {
    clip.start < frame && frame < clip.end()
}

/// Splits the selected clips under the playhead. With nothing selected every track is split, and
/// with something selected elsewhere nothing is.
pub fn split(board: &Board, selected: &[Id], frame: f64) -> Planned {
    let frame = frame.floor();
    let chosen = selected.iter().filter_map(|id| board.find(id));
    let chosen: Vec<At> = chosen
        .filter(|at| board.at(*at).item.item_type != ItemType::Captions)
        .collect();
    if chosen.is_empty() {
        return split_all(board, frame);
    }
    let under = chosen.iter().copied();
    let under: Vec<At> = under.filter(|at| is_inside(board.at(*at), frame)).collect();
    if under.is_empty() {
        let what = if chosen.len() > 1 { "items" } else { "item" };
        return Err(format!(
            "Move the playhead over the selected {what} to split."
        ));
    }
    split_each(board, &under, frame)
}

/// Splits everything under the playhead but captions and what is locked.
pub fn split_all(board: &Board, frame: f64) -> Planned {
    let frame = frame.floor();
    let mut under = Vec::new();
    for (lane, row) in board.lanes.iter().enumerate() {
        let clip = row.clips.iter().position(|clip| is_inside(clip, frame));
        let Some(at) = clip.map(|clip| At { lane, clip }) else {
            continue;
        };
        let is_captions = board.at(at).item.item_type == ItemType::Captions;
        if !is_captions && board.lock_of(at).is_none() {
            under.push(at);
        }
    }
    if under.is_empty() {
        return Err("Put the playhead over an item to split it.".into());
    }
    split_each(board, &under, frame)
}

/// Splits one clip where the blade was pressed. On its edge there is nothing to cut.
pub fn blade(board: &Board, id: &str, frame: f64, solo: bool) -> Planned {
    let at = placed(board, id)?;
    let clip = board.at(at);
    if clip.item.item_type == ItemType::Captions {
        return Err("Captions follow the speech: cut the clip under them.".into());
    }
    match is_inside(clip, frame.round()) {
        true => split_one(board, at, frame.round(), solo, &mut Vec::new()),
        false => Ok(Plan::default()),
    }
}

fn split_each(board: &Board, under: &[At], frame: f64) -> Planned {
    let mut leaders: Vec<At> = Vec::new();
    for at in under {
        let mates = board.mates(board.at(*at).id());
        let follows = |leader: &At| mates.contains(&board.at(*leader).id());
        if !leaders.iter().any(follows) {
            leaders.push(*at);
        }
    }
    let mut plan = Plan::default();
    let mut taken = Vec::new();
    for at in &leaders {
        let one = split_one(board, *at, frame, false, &mut taken)?;
        plan.ops.extend(one.ops);
        plan.select.extend(one.select);
    }
    plan.summary = count(leaders.len(), "Split", &board.at(leaders[0]).name);
    Ok(plan)
}

fn split_one(board: &Board, at: At, frame: f64, solo: bool, taken: &mut Vec<Id>) -> Planned {
    if let Some(problem) = board.lock_of(at) {
        return Err(problem);
    }
    let clip = board.at(at);
    let mates = if solo {
        Vec::new()
    } else {
        board.mates(clip.id())
    };
    let mates = mates.into_iter().filter_map(|mate| board.find(mate));
    let mut stuck = mates.filter(|mate| board.lock_of(*mate).is_some());
    if let Some(mate) = stuck.find(|mate| is_inside(board.at(*mate), frame)) {
        return Err(locked_mate(board, mate));
    }
    let lane = &board.lanes[at.lane];
    if lane.is_main() {
        let next = lane.clips.get(at.clip + 1);
        let length = |clip: &Clip| {
            let transition = clip.item.transition_in.as_ref();
            transition.map_or(0.0, |transition| transition.duration)
        };
        let (before, after) = (frame - clip.start, clip.end() - frame);
        if before < 2.0 * length(clip) || after < 2.0 * next.map_or(0.0, length) {
            return Err(FURTHER.into());
        }
    }
    let new_id = free_id(board, base_of(clip.id()), taken);
    taken.push(new_id.clone());
    let mut op = SplitItem::new(clip.item.id.clone(), frame - clip.start, new_id.clone());
    op.solo = solo.then_some(true);
    Ok(Plan {
        ops: vec![op.into()],
        summary: count(1, "Split", &clip.name),
        select: vec![new_id],
        ..Plan::default()
    })
}

fn locked_mate(board: &Board, mate: At) -> String {
    let lane = &board.lanes[mate.lane];
    let what = match lane.kind {
        LaneKind::Sound => "linked sound",
        _ => "linked clip",
    };
    match lane.is_locked() {
        true => format!(
            "Its {what} is on the {} track, which is locked. Unlock it to cut the clip.",
            lane.track.name
        ),
        false => format!("Its {what} is locked. Unlock it to cut the clip."),
    }
}

/// Deletes clips and leaves their space, on the main track too.
pub fn delete(board: &Board, ids: &[Id]) -> Planned {
    let gone = all_placed(board, ids)?;
    let mut plan = deletion(board, &gone, "Delete");
    if let Some(main) = board.main() {
        let mut end = 0.0;
        for clip in &board.lanes[main].clips {
            if is_gone(board, &gone, clip) {
                continue;
            }
            let gap = clip.start - end;
            if gap != clip.item.gap.unwrap_or(0.0) {
                plan.ops.push(set_gap(clip.id(), gap));
            }
            end = clip.end();
        }
    }
    Ok(plan)
}

/// Deletes clips and closes the space they took. A gap that was before one stays.
pub fn ripple_delete(board: &Board, ids: &[Id]) -> Planned {
    let gone = all_placed(board, ids)?;
    let mut plan = deletion(board, &gone, "Ripple delete");
    for (index, lane) in board.lanes.iter().enumerate() {
        if lane.is_main() {
            plan.ops
                .extend(carried_gaps(board, lane.clips.iter(), &gone));
            continue;
        }
        let removed = gone.iter().filter(|at| at.lane == index);
        let removed: Vec<&Clip> = removed.map(|at| board.at(*at)).collect();
        for clip in lane.clips.iter().filter(|it| !is_gone(board, &gone, it)) {
            let before = removed.iter().filter(|it| it.end() <= clip.start);
            let frames: f64 = before.map(|it| it.duration).sum();
            if frames == 0.0 {
                continue;
            }
            if clip.is_locked() {
                return Err("A locked item after it can't move to close the gap.".into());
            }
            plan.ops.extend(pull_left(&[clip], index, frames).0);
        }
    }
    Ok(plan)
}

fn all_placed(board: &Board, ids: &[Id]) -> Result<Vec<At>, String> {
    if ids.is_empty() {
        return Err("Select an item to delete it.".into());
    }
    ids.iter().map(|id| placed(board, id)).collect()
}

fn is_gone(board: &Board, gone: &[At], clip: &Clip) -> bool {
    gone.iter().any(|at| board.at(*at).id() == clip.id())
}

fn deletion(board: &Board, gone: &[At], verb: &str) -> Plan {
    let after = gone.iter().filter_map(|at| {
        let lane = &board.lanes[at.lane];
        lane.clips.get(at.clip + 1).filter(|_| lane.is_main())
    });
    let after = after.filter(|clip| !is_gone(board, gone, clip));
    let mut ops: Vec<Op> = after.filter_map(drop_transition).collect();
    ops.extend(gone.iter().map(|at| {
        let id = board.at(*at).item.id.clone();
        DeleteItem::new(id).into()
    }));
    Plan {
        ops,
        summary: count(gone.len(), verb, &board.at(gone[0]).name),
        ..Plan::default()
    }
}

fn carried_gaps<'a>(board: &Board, clips: impl Iterator<Item = &'a Clip>, gone: &[At]) -> Vec<Op> {
    let mut carried = 0.0;
    let mut ops = Vec::new();
    for clip in clips {
        let gap = clip.item.gap.unwrap_or(0.0);
        if is_gone(board, gone, clip) {
            carried += gap;
            continue;
        }
        if carried > 0.0 {
            ops.push(set_gap(clip.id(), gap + carried));
        }
        carried = 0.0;
    }
    ops
}

/// Moves everything after a gap left by its length, linked items with it.
pub fn close_gap(board: &Board, track: &str, next: &str) -> Planned {
    let gap = board.gap_before(track, next);
    let gap = gap.ok_or("There's no gap there to close.")?;
    let index = board
        .find(next)
        .ok_or("There's no gap there to close.")?
        .lane;
    let lane = &board.lanes[index];
    if lane.is_locked() {
        return Err(locked_lane(lane));
    }
    let frames = gap.to - gap.from;
    let later = lane.clips.iter().filter(|clip| clip.start >= gap.to);
    let later: Vec<&Clip> = later.collect();
    if later.iter().any(|clip| clip.is_locked()) {
        return Err("A locked item after the gap can't move to close it.".into());
    }
    let (ops, places) = pull_left(&later, index, frames);
    Ok(Plan {
        ops: match lane.is_main() {
            true => vec![set_gap(next, 0.0)],
            false => ops,
        },
        places: with_followers(board, places)?,
        summary: "Close the gap".into(),
        ..Plan::default()
    })
}

/// The places of clips that stay, for tests of what an edit must not move.
#[cfg(test)]
fn still(board: &Board, id: &str) -> crate::timeline::board::Place {
    super::place_of(board, board.find(id).unwrap())
}

#[cfg(test)]
mod tests {
    use super::super::super::board::tests::{board, sample};
    use super::super::tests::{lands, sent};
    use super::*;
    use serde_json::json;

    #[test]
    fn a_split_cuts_the_selection_and_its_sound_goes_with_it() {
        let plan = split(&sample(), &["a".into(), "s".into()], 40.7).unwrap();
        assert_eq!(
            sent(&plan),
            json!([{ "op": "split_item", "item": "a", "at": 40, "newId": "a-1" }])
        );
        assert_eq!(plan.select, ["a-1"]);
    }

    #[test]
    fn with_nothing_selected_every_track_is_split() {
        let plan = split(&sample(), &[], 40.0).unwrap();
        let items: Vec<_> = sent(&plan)
            .as_array()
            .unwrap()
            .iter()
            .map(|op| op["item"].clone())
            .collect();
        assert_eq!(items, ["t", "a"]);
    }

    #[test]
    fn a_split_says_why_it_cannot() {
        let away = split(&sample(), &["a".into()], 150.0).unwrap_err();
        assert_eq!(away, "Move the playhead over the selected item to split.");
        assert_eq!(split(&sample(), &["c".into()], 185.0).unwrap_err(), FURTHER);
        assert_eq!(split(&sample(), &["b".into()], 170.0).unwrap_err(), FURTHER);
        let nothing = split(&sample(), &[], 110.0).unwrap_err();
        assert_eq!(nothing, "Put the playhead over an item to split it.");
        assert!(blade(&sample(), "a", 0.0, false).unwrap().ops.is_empty());
    }

    #[test]
    fn a_locked_sound_stops_the_split_of_its_clip() {
        let board = board(json!([
            { "id": "main", "kind": "video", "name": "Main", "role": "main", "items": [
                { "id": "a", "type": "clip", "media": "m", "in": 0, "duration": 50, "link": "l" },
            ]},
            { "id": "voice", "kind": "audio", "name": "Voice", "locked": true, "items": [
                { "id": "s", "type": "audio", "media": "m", "in": 0, "start": 0, "duration": 50, "link": "l" },
            ]},
        ]));
        let problem = split(&board, &["a".into()], 20.0).unwrap_err();
        assert!(problem.starts_with("Its linked sound is on the Voice track"));
        assert_eq!(split(&board, &[], 20.0).unwrap_err(), problem);
        assert_eq!(blade(&board, "a", 20.0, true).unwrap().ops.len(), 1);
    }

    #[test]
    fn deleting_leaves_the_space() {
        let plan = delete(&sample(), &["b".into()]).unwrap();
        assert_eq!(
            sent(&plan),
            json!([
                { "op": "set_transition", "item": "c", "transition": null },
                { "op": "delete_item", "item": "b" },
                { "op": "update_item", "item": "c", "set": { "gap": 80 } },
            ])
        );
        assert_eq!(still(&sample(), "c").start, 180.0);
    }

    #[test]
    fn a_ripple_delete_closes_the_space_and_keeps_the_gap_before_it() {
        let plan = ripple_delete(&sample(), &["b".into()]).unwrap();
        assert_eq!(
            sent(&plan)[2],
            json!({ "op": "update_item", "item": "c", "set": { "gap": 20 } })
        );
        let sound = ripple_delete(&sample(), &["s".into()]).unwrap();
        assert_eq!(
            sent(&sound)[1],
            json!({ "op": "move_item", "item": "u", "start": 20 })
        );
        assert!(delete(&sample(), &[]).is_err());
    }

    #[test]
    fn closing_a_gap_takes_linked_sounds_along() {
        let plan = close_gap(&sample(), "main", "b").unwrap();
        assert_eq!(
            sent(&plan),
            json!([{ "op": "update_item", "item": "b", "set": { "gap": null } }])
        );
        assert_eq!(lands(&plan, "c").0, 160.0);
        assert_eq!(lands(&plan, "u").0, 100.0);
        assert!(close_gap(&sample(), "main", "c").is_err());
    }
}
