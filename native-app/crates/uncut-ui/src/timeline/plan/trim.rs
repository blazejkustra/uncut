//! Dragging an edge. A clip of the main track keeps its start and what follows closes up; what
//! lies over the footage keeps its moment of it.

use uncut_model::{Item, ItemType, MediaKind, Op, TrimItem};

use super::super::board::{At, Board, Clip, ClipKind, Place};
use super::super::geometry::Edge;
use super::super::snap::Snap;
use super::{Plan, Planned, count, move_to_start, overlaps, place_of, placed, with_followers};

/// Moves an edge by some frames, positive to the right. The edge sticks first and is limited
/// second: by the media, the neighbours, and what the clip has to hold.
pub fn trim(board: &Board, id: &str, edge: Edge, frames: f64, snap: &Snap, solo: bool) -> Planned {
    let at = placed(board, id)?;
    let clip = board.at(at);
    let from = match edge {
        Edge::Start => clip.start,
        Edge::End => clip.end(),
    };
    let wanted = from + frames.round();
    let hit = snap.nearest(&[wanted]);
    let wanted = frames.round() + hit.map_or(0.0, |hit| hit.shift);
    let (least, most) = limits(board, at, edge);
    let moved = wanted.clamp(least.min(0.0), most.max(0.0));
    let places = moved_edge(board, at, edge, moved);
    let mut plan = Plan {
        summary: count(1, "Trim", &clip.name),
        snapped: hit.filter(|_| moved == wanted).map(|hit| hit.at),
        ..Plan::default()
    };
    if moved == 0.0 {
        plan.places = places;
        return Ok(plan);
    }
    let shorter = match edge {
        Edge::Start => moved,
        Edge::End => -moved,
    };
    let edge = match edge {
        Edge::Start => uncut_model::Edge::Start,
        Edge::End => uncut_model::Edge::End,
    };
    let mut op = TrimItem::new(clip.item.id.clone(), edge, shorter);
    op.solo = solo.then_some(true);
    plan.ops.push(op.into());
    plan.places = match solo {
        true => places,
        false => with_followers(board, places)?,
    };
    if board.lanes[at.lane].is_main() {
        let (ops, overlays) = overlays_after(board, at.lane, &plan.places);
        plan.ops.extend(ops);
        plan.places.extend(overlays);
    }
    Ok(plan)
}

/// How far an edge can go to the left and to the right.
fn limits(board: &Board, at: At, edge: Edge) -> (f64, f64) {
    let clip = board.at(at);
    let lane = &board.lanes[at.lane];
    let next = lane.clips.get(at.clip + 1);
    let next_on_main = next.filter(|_| lane.is_main());
    let shortest = shortest(clip, next_on_main, edge);
    let own_handle = transition_handle(clip);
    let next_handle = next_on_main.map_or(0.0, transition_handle);
    let is_video = clip
        .media
        .as_ref()
        .is_some_and(|media| media.kind == MediaKind::Video);
    let handle = |frames: f64| if is_video { frames } else { 0.0 };
    match edge {
        Edge::Start => {
            let mut least = f64::NEG_INFINITY;
            if clip.is_timed() {
                let before = clip.source_in - handle(own_handle);
                least = least.max((-before / clip.speed()).ceil());
            }
            if !lane.is_main() {
                let previous = at.clip.checked_sub(1).map(|index| &lane.clips[index]);
                let wall = previous.map_or(0.0, Clip::end);
                least = least.max(wall - clip.start);
            }
            (least, clip.duration - shortest)
        }
        Edge::End => {
            let mut most = f64::INFINITY;
            let is_held = clip.item.hold == Some(true) && next_handle == 0.0;
            let runs_on = clip.item.loops == Some(true) || is_held;
            if let Some(frames) = clip.media_frames().filter(|_| !runs_on) {
                let left = frames - clip.source_in - handle(next_handle);
                most = most.min((left / clip.speed() - clip.duration).floor());
            }
            if let Some(next) = next.filter(|_| !lane.is_main()) {
                most = most.min(next.start - clip.end());
            }
            (shortest - clip.duration, most)
        }
    }
}

/// One frame, or what the clip's fades, animations, transitions and keys need.
fn shortest(clip: &Clip, next: Option<&Clip>, edge: Edge) -> f64 {
    let item = &clip.item;
    let own = transition_length(item);
    let into = next.map_or(0.0, |next| transition_length(&next.item));
    let fades = item.fade_in.unwrap_or(0.0) + item.fade_out.unwrap_or(0.0);
    let animations = item.animation.iter().flat_map(|slots| slots.values());
    let animations = animations.map(|animation| animation.duration);
    let floor = [1.0, 2.0 * own, 2.0 * into, fades];
    let mut least = floor.into_iter().chain(animations).fold(0.0, f64::max);
    if edge == Edge::End {
        let is_drawn = matches!(clip.kind, ClipKind::Text | ClipKind::Graphic);
        let is_still = clip
            .media
            .as_ref()
            .is_some_and(|media| media.kind == MediaKind::Image);
        let moves = item.keys.iter().flatten().map(|key| key.frame);
        let moves = moves.filter(|_| !is_drawn && !is_still);
        let volumes = item.gain_keys.iter().flatten().map(|key| key.frame);
        least = moves.chain(volumes).fold(least, f64::max);
    }
    least
}

fn transition_length(item: &Item) -> f64 {
    let transition = item.transition_in.as_ref();
    transition.map_or(0.0, |transition| transition.duration)
}

/// The media a transition needs beyond the cut. A dip shows one clip at a time and needs none.
fn transition_handle(clip: &Clip) -> f64 {
    let transition = clip.item.transition_in.as_ref();
    let overlapping = transition.filter(|it| uncut_model::transition::overlaps(&it.module));
    overlapping.map_or(0.0, |transition| (transition.duration / 2.0).ceil())
}

fn moved_edge(board: &Board, at: At, edge: Edge, moved: f64) -> Vec<Place> {
    let clip = board.at(at);
    let lane = &board.lanes[at.lane];
    let mut place = place_of(board, at);
    match edge {
        Edge::End => place.duration += moved,
        Edge::Start => {
            place.duration -= moved;
            if clip.is_timed() {
                place.source_in = (place.source_in + moved * clip.speed()).max(0.0);
            }
            if !lane.is_main() {
                place.start += moved;
            }
        }
    }
    let longer = place.duration - clip.duration;
    let mut places = vec![place];
    if lane.is_main() && longer != 0.0 {
        let later = (at.clip + 1..lane.clips.len()).map(|clip| At { clip, ..at });
        places.extend(later.map(|at| {
            let mut place = place_of(board, at);
            place.start += longer;
            place
        }));
    }
    places
}

/// Where items over the footage go when the main track changes under them. Nothing moves when
/// they wouldn't fit.
fn overlays_after(board: &Board, main: usize, places: &[Place]) -> (Vec<Op>, Vec<Place>) {
    let mut ops = Vec::new();
    let mut moved = Vec::new();
    for (index, lane) in board.lanes.iter().enumerate() {
        if index == main || lane.is_locked() {
            continue;
        }
        for (clip, it) in lane.clips.iter().enumerate() {
            let is_bound = it.item.item_type == ItemType::Captions
                || it.is_locked()
                || places.iter().any(|place| place.id == it.item.id)
                || !board.mates(it.id()).is_empty();
            let start = footage_after(board, main, places, it.start).max(0.0);
            if !is_bound && start != it.start {
                ops.push(move_to_start(it.id(), start));
                let mut place = place_of(board, At { lane: index, clip });
                place.start = start;
                moved.push(place);
            }
        }
    }
    let all: Vec<Place> = places.iter().chain(&moved).cloned().collect();
    let fits = moved.iter().all(|place| !overlaps(board, &all, place));
    match fits {
        true => (ops, moved),
        false => (Vec::new(), Vec::new()),
    }
}

/// Where a frame's footage plays after the change.
fn footage_after(board: &Board, main: usize, places: &[Place], frame: f64) -> f64 {
    let clips = &board.lanes[main].clips;
    let now = |clip: &Clip| places.iter().find(|place| place.id == clip.item.id);
    match clips.iter().find(|clip| clip.holds(frame)) {
        Some(clip) => now(clip).map_or(frame, |place| {
            let cut_away = (place.source_in - clip.source_in) / clip.speed();
            let local = (frame - clip.start - cut_away).round();
            place.start + local.clamp(0.0, (place.duration - 1.0).max(0.0))
        }),
        None => clips
            .last()
            .filter(|last| frame >= last.end())
            .and_then(|last| Some(frame + now(last)?.start + now(last)?.duration - last.end()))
            .unwrap_or(frame),
    }
}

#[cfg(test)]
mod tests {
    use super::super::super::board::tests::sample;
    use super::super::tests::{lands, sent};
    use super::*;
    use serde_json::json;

    fn trimmed(id: &str, edge: Edge, frames: f64) -> Plan {
        trim(&sample(), id, edge, frames, &Snap::off(), false).unwrap()
    }

    #[test]
    fn the_main_track_closes_up_behind_a_shorter_clip() {
        let plan = trimmed("a", Edge::End, -30.0);
        assert_eq!(
            sent(&plan),
            json!([{ "op": "trim_item", "item": "a", "edge": "end", "frames": 30 }])
        );
        assert_eq!(lands(&plan, "a"), (0.0, 70.0));
        assert_eq!(lands(&plan, "b"), (90.0, 60.0));
        assert_eq!(lands(&plan, "s"), (0.0, 70.0));
        assert_eq!(lands(&plan, "u"), (90.0, 60.0));
    }

    #[test]
    fn a_trim_from_the_left_keeps_the_start_and_eats_into_the_media() {
        let plan = trimmed("a", Edge::Start, 20.0);
        let a = &plan.places[0];
        assert_eq!((a.start, a.duration, a.source_in), (0.0, 80.0, 50.0));
        assert_eq!(lands(&plan, "t"), (0.0, 50.0));
        assert_eq!(
            sent(&plan)[1],
            json!({ "op": "move_item", "item": "t", "start": 0 })
        );
    }

    #[test]
    fn the_media_ends_the_drag() {
        assert_eq!(trimmed("a", Edge::Start, -90.0).places[0].source_in, 0.0);
        assert_eq!(trimmed("a", Edge::End, 900.0).places[0].duration, 270.0);
        let one_frame = trimmed("a", Edge::End, -900.0);
        assert_eq!(one_frame.places[0].duration, 1.0);
    }

    #[test]
    fn a_transition_keeps_the_media_and_length_it_needs() {
        let left = trimmed("c", Edge::Start, -50.0);
        assert!(left.ops.is_empty());
        let shorter = trimmed("c", Edge::Start, 39.0);
        assert_eq!(shorter.places[0].duration, 20.0);
        let before = trimmed("b", Edge::End, -59.0);
        assert_eq!(before.places[0].duration, 20.0);
    }

    #[test]
    fn a_free_clip_stops_at_its_neighbour() {
        let board = sample();
        let plan = trim(&board, "s", Edge::End, 60.0, &Snap::off(), true).unwrap();
        assert_eq!(lands(&plan, "s"), (0.0, 120.0));
        let text = trimmed("t", Edge::Start, -50.0);
        assert_eq!(lands(&text, "t"), (0.0, 60.0));
    }

    #[test]
    fn an_edge_sticks_to_the_playhead() {
        let board = sample();
        let snap = Snap::new(&board, 84.0, &["a", "s"], 2.0);
        let plan = trim(&board, "a", Edge::End, -14.0, &snap, false).unwrap();
        assert_eq!((plan.snapped, plan.places[0].duration), (Some(84.0), 84.0));
    }

    #[test]
    fn what_lies_over_later_footage_stays_over_it() {
        let plan = trimmed("a", Edge::End, 10.0);
        assert_eq!(plan.ops.len(), 1);
        let mut board = sample();
        let text = &mut board.lanes[0].clips[0];
        text.start = 130.0;
        let plan = trim(&board, "a", Edge::End, 10.0, &Snap::off(), false).unwrap();
        assert_eq!(lands(&plan, "t").0, 140.0);
    }
}
