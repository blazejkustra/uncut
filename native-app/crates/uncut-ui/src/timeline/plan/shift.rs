//! Moving clips: along the main track, over free tracks, onto another or a new one.

use std::collections::HashMap;

use uncut_model::{AddTrack, Id, ItemType, MoveItem, Object, Op, TrackKind, timeline::fits_track};

use super::super::board::{At, Board, Clip, LaneKind, Place, locked_lane};
use super::super::snap::Snap;
use super::{
    Ghost, Plan, Planned, count, drop_transition, free_id, free_lane_name, home_kind,
    move_to_start, place_of, placed, set_gap, with_followers,
};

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
    snap: &Snap,
    solo: bool,
) -> Planned {
    let leader = ids.first().ok_or("Nothing to move.")?;
    let at = placed(board, leader)?;
    let mut plan = match is_one(board, ids) {
        true => move_one(board, at, frames, drop, snap, solo)?,
        false => move_many(board, ids, frames, drop, snap)?,
    };
    if solo {
        plan.ops.iter_mut().for_each(make_solo);
    } else {
        plan.places = with_followers(board, plan.places)?;
    }
    Ok(plan)
}

/// One clip, or one with exactly the items linked to it.
fn is_one(board: &Board, ids: &[Id]) -> bool {
    ids.len() == 1 || {
        let linked = board.with_mates(&ids[0]);
        linked.len() == ids.len() && ids.iter().all(|id| linked.contains(id))
    }
}

fn make_solo(op: &mut Op) {
    if let Op::MoveItem(op) = op {
        op.solo = Some(true);
    }
}

fn move_one(board: &Board, at: At, frames: f64, drop: Drop, snap: &Snap, solo: bool) -> Planned {
    let clip = board.at(at);
    if clip.item.item_type == ItemType::Captions && drop != Drop::Lane(at.lane) {
        return Err("Captions stay on their own track.".into());
    }
    let (start, snapped) = snapped_start(snap, clip.start + frames.round(), clip.duration);
    let lane = match drop {
        Drop::Lane(lane) => lane,
        side => {
            return onto_new_lane(
                board,
                at,
                new_lane_index(board, clip.item.item_type, side),
                start,
                snapped,
            );
        }
    };
    let target = &board.lanes[lane];
    if !fits_track(clip.item.item_type, &target.track) {
        return match new_lane_over(clip.item.item_type, lane, target.kind) {
            Some(index) => onto_new_lane(board, at, index, start, snapped),
            None => Err(format!(
                "A {} item can't go on the {} track.",
                clip.item.item_type, target.track.name
            )),
        };
    }
    if target.is_locked() {
        return Err(locked_lane(target));
    }
    if target.is_main() {
        let mut place = place_of(board, at);
        place.lane = lane;
        place.start = start;
        return land_on_main(board, lane, vec![place], snapped);
    }
    let leads = (!solo && lane == at.lane)
        .then(|| main_mate(board, clip))
        .flatten();
    if let Some(mate) = leads {
        let mut place = place_of(board, mate);
        place.start = (place.start + start - clip.start).max(0.0);
        return land_on_main(board, mate.lane, vec![place], snapped);
    }
    let landing = nearest_free(board, lane, clip.id(), start, clip.duration);
    let mut place = place_of(board, at);
    place.lane = lane;
    place.start = landing;
    let mut plan = Plan {
        summary: count(1, "Move", &clip.name),
        snapped: snapped.filter(|_| landing == start),
        places: vec![place],
        ..Plan::default()
    };
    if lane != at.lane || landing != clip.start {
        plan.ops.extend(transition_left_behind(board, at));
        let mut op = MoveItem::new(clip.item.id.clone());
        op.track = (lane != at.lane).then(|| target.track.id.clone());
        op.start = Some(landing);
        plan.ops.push(op.into());
    }
    Ok(plan)
}

/// A sound linked to a clip of the main track moves by moving that clip.
fn main_mate(board: &Board, clip: &Clip) -> Option<At> {
    let mates = board.mates(clip.id());
    let mut mates = mates.into_iter().filter_map(|mate| board.find(mate));
    mates.find(|at| board.lanes[at.lane].is_main() && board.lock_of(*at).is_none())
}

pub(super) fn snapped_start(snap: &Snap, start: f64, duration: f64) -> (f64, Option<f64>) {
    let start = start.max(0.0);
    match snap.nearest(&[start, start + duration]) {
        Some(hit) => ((start + hit.shift).max(0.0).round(), Some(hit.at)),
        None => (start, None),
    }
}

/// The clip after one that leaves the main track loses the transition from it.
fn transition_left_behind(board: &Board, at: At) -> Option<Op> {
    let lane = &board.lanes[at.lane];
    let next = lane.clips.get(at.clip + 1).filter(|_| lane.is_main())?;
    drop_transition(next)
}

pub(super) fn nearest_free(
    board: &Board,
    lane: usize,
    except: &str,
    start: f64,
    duration: f64,
) -> f64 {
    let lane = &board.lanes[lane];
    let fits = |start: &f64| *start >= 0.0 && lane.is_free(*start, duration, &[except]);
    if fits(&start) {
        return start;
    }
    let others = lane.clips.iter().filter(|clip| clip.id() != except);
    let beside = others.flat_map(|clip| [clip.start - duration, clip.end()]);
    let spots = std::iter::once(0.0).chain(beside).filter(fits);
    let nearest = spots.min_by(|a, b| (a - start).abs().total_cmp(&(b - start).abs()));
    nearest.unwrap_or(start)
}

/// A picture held over a text track goes under it, a text over a picture above it.
pub(super) fn new_lane_over(item: ItemType, lane: usize, over: LaneKind) -> Option<usize> {
    let kind = home_kind(item);
    let stays = item == ItemType::Captions || kind == TrackKind::Audio || over == LaneKind::Sound;
    match kind {
        _ if stays => None,
        TrackKind::Text => Some(lane),
        _ => Some(lane + 1),
    }
}

pub(super) fn new_lane_index(board: &Board, item: ItemType, side: Drop) -> usize {
    let is_sound = |lane: usize| board.lanes[lane].kind == LaneKind::Sound;
    let first_sound = (0..board.lanes.len()).find(|lane| is_sound(*lane));
    let first_sound = first_sound.unwrap_or(board.lanes.len());
    let sound = home_kind(item) == TrackKind::Audio;
    match (sound, side) {
        (true, Drop::Above) | (false, Drop::Below) => first_sound,
        (true, _) => board.lanes.len(),
        (false, _) => 0,
    }
}

fn onto_new_lane(board: &Board, at: At, index: usize, start: f64, snapped: Option<f64>) -> Planned {
    let clip = board.at(at);
    let kind = home_kind(clip.item.item_type);
    let (track, name) = new_track(board, kind, &[]);
    let mut op = MoveItem::new(clip.item.id.clone());
    op.track = Some(track.0.clone());
    op.start = Some(start);
    let mut ops = vec![track_op(track.1, index)];
    ops.extend(transition_left_behind(board, at));
    ops.push(op.into());
    Ok(Plan {
        ops,
        summary: format!("Move {} to {name}", clip.name),
        snapped,
        places: Vec::new(),
        ghosts: vec![Ghost {
            lane: index,
            is_new: true,
            start,
            duration: clip.duration,
            name: clip.name.to_string(),
        }],
        select: Vec::new(),
    })
}

/// A new track's id and fields, and its name.
pub(super) fn new_track(board: &Board, kind: TrackKind, taken: &[Id]) -> ((Id, Object), String) {
    let (base, name) = match kind {
        TrackKind::Audio => ("audio-track", "Audio"),
        TrackKind::Text => ("text-track", "Text"),
        TrackKind::Video => ("video-track", "Video"),
    };
    let id = free_id(board, base, taken);
    let name = free_lane_name(board, name);
    let fields = Object::from_iter([
        ("id".to_string(), id.clone().into()),
        ("kind".to_string(), kind.as_str().into()),
        ("name".to_string(), name.clone().into()),
    ]);
    ((id, fields), name)
}

pub(super) fn track_op(track: Object, index: usize) -> Op {
    let mut op = AddTrack::new(track);
    op.index = Some(index as f64);
    op.into()
}

/// A clip of the main track, now or after the edit.
#[derive(Clone)]
struct Beat {
    id: Id,
    duration: f64,
    wanted: f64,
    /// Where it stands now, unless it comes from another track.
    index: Option<usize>,
    moves: bool,
    middle: f64,
}

/// Puts clips onto the main track at frames. The others stay where they are unless one lands on
/// them: then they are pushed later. The order is by middles, and clips that lie next to each
/// other and move together count as one.
fn land_on_main(board: &Board, lane: usize, moved: Vec<Place>, snapped: Option<f64>) -> Planned {
    let clips = &board.lanes[lane].clips;
    let wanted: HashMap<&str, &Place> = moved.iter().map(|it| (it.id.as_str(), it)).collect();
    let mut order = main_order(clips, &moved, &wanted, lane, board);
    order.sort_by(|a, b| a.middle.total_cmp(&b.middle));

    let mut ops = Vec::new();
    let mut places = Vec::new();
    let mut end = 0.0;
    let mut now: Vec<Id> = clips.iter().map(|clip| clip.item.id.clone()).collect();
    let (mut moves, mut gaps) = (Vec::new(), Vec::new());
    for (index, beat) in order.iter().enumerate() {
        let start = f64::max(end, beat.wanted);
        let has_moved = beat.moves && take_place(&mut now, &beat.id, index);
        if has_moved {
            let mut op = MoveItem::new(beat.id.clone());
            op.track = beat
                .index
                .is_none()
                .then(|| board.lanes[lane].track.id.clone());
            op.index = Some(index as f64);
            moves.push(op.into());
        }
        let clip = board.clip(&beat.id).ok_or("That item is gone.")?;
        let had = match has_moved {
            true => 0.0,
            false => clip.item.gap.unwrap_or(0.0),
        };
        if start - end != had {
            gaps.push(set_gap(&beat.id, start - end));
        }
        let before = index.checked_sub(1).map(|before| order[before].id.as_str());
        let had_before = beat
            .index
            .and_then(|at| at.checked_sub(1))
            .map(|at| clips[at].id());
        if start > end || before != had_before {
            ops.extend(drop_transition(clip));
        }
        if start != clip.start || beat.index != Some(index) || beat.moves {
            places.push(Place {
                id: beat.id.clone(),
                lane,
                start,
                duration: beat.duration,
                source_in: clip.source_in,
            });
        }
        end = start + beat.duration;
    }
    ops.extend(leaving(board, &moved, lane));
    let is_still = moves.is_empty() && gaps.is_empty();
    if is_still {
        ops.clear();
    }
    ops.extend(moves);
    ops.extend(gaps);
    let landed = |place: &Place| {
        places
            .iter()
            .any(|it| it.id == place.id && it.start == place.start)
    };
    let name = board.clip(&moved[0].id).map(|clip| clip.name.clone());
    Ok(Plan {
        ops,
        summary: count(moved.len(), "Move", &name.unwrap_or_default()),
        snapped: snapped.filter(|_| landed(&moved[0])),
        places,
        ..Plan::default()
    })
}

fn leaving(board: &Board, moved: &[Place], lane: usize) -> Vec<Op> {
    let from = moved.iter().filter_map(|place| board.find(&place.id));
    from.filter(|at| at.lane != lane)
        .filter_map(|at| transition_left_behind(board, at))
        .collect()
}

fn main_order(
    clips: &[Clip],
    moved: &[Place],
    wanted: &HashMap<&str, &Place>,
    lane: usize,
    board: &Board,
) -> Vec<Beat> {
    let beat = |(index, clip): (usize, &Clip)| {
        let place = wanted.get(clip.id());
        let start = place.map_or(clip.start, |place| place.start);
        Beat {
            id: clip.item.id.clone(),
            duration: clip.duration,
            wanted: start,
            index: Some(index),
            moves: place.is_some(),
            middle: start + clip.duration / 2.0,
        }
    };
    let mut order: Vec<Beat> = clips.iter().enumerate().map(beat).collect();
    share_middles(&mut order);
    let strangers = moved.iter().filter(|place| {
        let from = board.find(&place.id);
        from.is_some_and(|at| at.lane != lane)
    });
    order.extend(strangers.map(|place| Beat {
        id: place.id.clone(),
        duration: place.duration,
        wanted: place.start,
        index: None,
        moves: true,
        middle: place.start + place.duration / 2.0,
    }));
    order
}

/// Neighbours that move together get the middle of their whole stretch.
fn share_middles(order: &mut [Beat]) {
    for run in order.chunk_by_mut(|a, b| a.moves && b.moves) {
        if let (true, Some(first), Some(last)) = (run[0].moves, run.first(), run.last()) {
            let middle = (first.wanted + last.wanted + last.duration) / 2.0;
            run.iter_mut().for_each(|beat| beat.middle = middle);
        }
    }
}

/// Moves an id to its new index in the order the edit has so far. False when it is there already.
fn take_place(now: &mut Vec<Id>, id: &Id, index: usize) -> bool {
    let from = now.iter().position(|other| other == id);
    if from == Some(index) {
        return false;
    }
    if let Some(from) = from {
        now.remove(from);
    }
    now.insert(index.min(now.len()), id.clone());
    true
}

fn move_many(board: &Board, ids: &[Id], frames: f64, drop: Drop, snap: &Snap) -> Planned {
    let mut chosen = Vec::new();
    for id in ids {
        let at = placed(board, id)?;
        if board.at(at).item.item_type != ItemType::Captions {
            chosen.push(at);
        }
    }
    let leader = *chosen.first().ok_or("Nothing to move.")?;
    let first = chosen.iter().map(|at| board.at(*at).start);
    let first = first.fold(f64::INFINITY, f64::min);
    let mut shift = frames.round().max(-first);
    let edges: Vec<f64> = chosen
        .iter()
        .map(|at| board.at(*at))
        .flat_map(|clip| [clip.start + shift, clip.end() + shift])
        .collect();
    let hit = snap.nearest(&edges);
    if let Some(hit) = hit {
        shift = (shift + hit.shift).round().max(-first);
    }
    let (main, free): (Vec<At>, Vec<At>) =
        chosen.iter().partition(|at| board.lanes[at.lane].is_main());
    let lanes = match (main.is_empty(), drop) {
        (true, Drop::Lane(lane)) => lane as isize - leader.lane as isize,
        _ => 0,
    };
    let mut plan = Plan::default();
    if let Some(lane) = main.first().map(|at| at.lane) {
        let moved = main.iter().map(|at| shifted(board, *at, shift, 0));
        plan = land_on_main(board, lane, moved.collect::<Result<_, _>>()?, None)?;
    }
    let goes_along = |at: &At| {
        let mates = board.mates(board.at(*at).id());
        main.iter()
            .any(|main| mates.contains(&board.at(*main).id()))
    };
    let free: Vec<At> = free.into_iter().filter(|at| !goes_along(at)).collect();
    let moving: Vec<&str> = chosen.iter().map(|at| board.at(*at).id()).collect();
    for at in free {
        let place = shifted(board, at, shift, lanes)?;
        let target = &board.lanes[place.lane];
        if !target.is_free(place.start, place.duration, &moving) {
            let name = &target.track.name;
            return Err(format!("Something on the {name} track is in the way."));
        }
        if place.lane != at.lane || shift != 0.0 {
            let mut op = MoveItem::new(place.id.clone());
            op.track = (place.lane != at.lane).then(|| target.track.id.clone());
            op.start = Some(place.start);
            plan.ops.push(op.into());
        }
        plan.places.push(place);
    }
    plan.summary = count(chosen.len(), "Move", &board.at(leader).name);
    plan.snapped = hit.map(|hit| hit.at);
    Ok(plan)
}

fn shifted(board: &Board, at: At, frames: f64, lanes: isize) -> Result<Place, String> {
    let mut place = place_of(board, at);
    place.start = (place.start + frames).max(0.0);
    let lane = at.lane.checked_add_signed(lanes);
    let lane = lane.filter(|lane| *lane < board.lanes.len());
    place.lane = lane.ok_or("There's no track there for all of them.")?;
    let (clip, target) = (board.at(at), &board.lanes[place.lane]);
    let onto_main = target.is_main() && place.lane != at.lane;
    if onto_main || !fits_track(clip.item.item_type, &target.track) {
        let name = &target.track.name;
        return Err(format!(
            "A {} item can't go on the {name} track.",
            clip.item.item_type
        ));
    }
    match target.is_locked() {
        true => Err(locked_lane(target)),
        false => Ok(place),
    }
}

/// Moves of later clips on a free track, all by the same frames to the left.
pub(super) fn pull_left(clips: &[&Clip], lane: usize, frames: f64) -> (Vec<Op>, Vec<Place>) {
    let place = |clip: &&Clip| Place {
        id: clip.item.id.clone(),
        lane,
        start: clip.start - frames,
        duration: clip.duration,
        source_in: clip.source_in,
    };
    let places: Vec<Place> = clips.iter().map(place).collect();
    let ops = places
        .iter()
        .map(|place| move_to_start(&place.id, place.start));
    (ops.collect(), places)
}

#[cfg(test)]
mod tests {
    use super::super::super::board::tests::{board, sample};
    use super::super::tests::{lands, sent};
    use super::*;
    use serde_json::json;

    fn moved(board: &Board, id: &str, frames: f64, drop: Drop) -> Planned {
        move_clips(board, &[id.to_string()], frames, drop, &Snap::off(), false)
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
        let alone = move_clips(
            &sample(),
            &["u".into()],
            -10.0,
            Drop::Lane(2),
            &Snap::off(),
            true,
        );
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
    fn a_clip_cannot_go_where_it_does_not_fit() {
        let problem = moved(&sample(), "a", 0.0, Drop::Lane(2)).unwrap_err();
        assert_eq!(problem, "A clip item can't go on the Voice track.");
    }

    #[test]
    fn edges_stick_and_say_where() {
        let board = sample();
        let snap = Snap::new(&board, 300.0, &["t"], 2.0);
        let plan = move_clips(&board, &["t".into()], 88.0, Drop::Lane(0), &snap, false).unwrap();
        assert_eq!(plan.snapped, Some(100.0));
        assert_eq!(lands(&plan, "t"), (100.0, 50.0));
    }

    #[test]
    fn several_clips_keep_their_distances() {
        let ids = ["b".to_string(), "t".to_string()];
        let plan = move_clips(&sample(), &ids, 5.0, Drop::Lane(0), &Snap::off(), false).unwrap();
        assert_eq!(lands(&plan, "b").0, 125.0);
        assert_eq!(lands(&plan, "u").0, 125.0);
        assert_eq!(lands(&plan, "c").0, 185.0);
        assert_eq!(lands(&plan, "t").0, 15.0);
        let far_left = move_clips(&sample(), &ids, -500.0, Drop::Lane(0), &Snap::off(), false);
        assert_eq!(lands(&far_left.unwrap(), "t").0, 0.0);
    }
}
