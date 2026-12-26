//! Edits of one value: of an item, a sound or a track.

use serde_json::Value;
use uncut_model::{
    DeleteTrack, Item, JsonField, Mixer, Op, Track, TrackKind, Transform, UpdateItem, UpdateTrack,
};

use super::super::board::Board;
use super::shift::{new_track, track_op};
use super::{Plan, Planned, placed};

type Object = serde_json::Map<String, Value>;

fn one(key: &str, value: Value) -> Object {
    Object::from_iter([(key.to_string(), value)])
}

fn plan(op: impl Into<Op>, summary: impl Into<String>, select: &[&str]) -> Plan {
    Plan {
        ops: vec![op.into()],
        summary: summary.into(),
        select: select.iter().map(|id| id.to_string()).collect(),
        ..Plan::default()
    }
}

/// Changes how an item lies in the picture.
pub fn set_transform(
    board: &Board,
    id: &str,
    summary: &str,
    change: impl FnOnce(&mut Transform),
) -> Planned {
    let clip = board.at(placed(board, id)?);
    let mut transform = clip.item.transform.clone().unwrap_or_else(Transform::new);
    change(&mut transform);
    let op = UpdateItem::new(id.to_string(), one("transform", transform.to_value()));
    Ok(plan(
        op,
        format!("{summary}: {}", clip.name),
        &board_selection(board, id),
    ))
}

fn board_selection<'a>(board: &'a Board, id: &'a str) -> Vec<&'a str> {
    std::iter::once(id).chain(board.mates(id)).collect()
}

/// Where the sound of an item is: itself, or the sound linked to it.
pub fn sound_of<'a>(board: &'a Board, id: &'a str) -> Option<&'a Item> {
    let has_sound = |id: &str| {
        let lane = board.lane_of(id)?;
        let clip = board.clip(id)?;
        (lane.track.kind == TrackKind::Audio).then_some(&*clip.item)
    };
    let own = || board.clip(id).map(|clip| &*clip.item);
    has_sound(id)
        .or_else(|| board.mates(id).into_iter().find_map(has_sound))
        .or_else(own)
}

pub fn set_volume(board: &Board, id: &str, db: f64) -> Planned {
    let sound = sound_of(board, id).ok_or("That item isn't in the project any more.")?;
    placed(board, &sound.id)?;
    let op = UpdateItem::new(sound.id.clone(), one("gainDb", db.into()));
    Ok(plan(op, "Volume", &board_selection(board, id)))
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Fade {
    In,
    Out,
}

/// Together the fades are never longer than the item.
pub fn set_fade(board: &Board, id: &str, fade: Fade, frames: f64) -> Planned {
    let item = &board.at(placed(board, id)?).item;
    let (key, other) = match fade {
        Fade::In => ("fadeIn", item.fade_out),
        Fade::Out => ("fadeOut", item.fade_in),
    };
    let most = item.duration - other.unwrap_or(0.0);
    let frames = frames.round().clamp(0.0, most.max(0.0));
    let op = UpdateItem::new(id.to_string(), one(key, frames.into()));
    Ok(plan(op, "Fade", &board_selection(board, id)))
}

#[derive(Clone, Copy, PartialEq)]
pub enum Switch {
    Lock,
    Hide,
    Mute,
    Solo,
}

pub fn is_on(track: &Track, switch: Switch) -> bool {
    let mixer = track.mixer.as_ref();
    let state = match switch {
        Switch::Lock => track.locked,
        Switch::Hide => track.hidden,
        Switch::Mute => mixer.and_then(|mixer| mixer.mute),
        Switch::Solo => mixer.and_then(|mixer| mixer.solo),
    };
    state == Some(true)
}

pub fn flip(track: &Track, switch: Switch) -> Plan {
    let next = !is_on(track, switch);
    let mixed = |change: fn(&mut Mixer, bool)| {
        let mut mixer = track.mixer.clone().unwrap_or_else(Mixer::new);
        change(&mut mixer, next);
        one("mixer", mixer.to_value())
    };
    let (set, does, undoes) = match switch {
        Switch::Lock => (one("locked", next.into()), "Lock", "Unlock"),
        Switch::Hide => (one("hidden", next.into()), "Hide", "Show"),
        Switch::Mute => (mixed(|mixer, on| mixer.mute = Some(on)), "Mute", "Unmute"),
        Switch::Solo => (
            mixed(|mixer, on| mixer.solo = Some(on)),
            "Solo",
            "End solo of",
        ),
    };
    let verb = if next { does } else { undoes };
    let op = UpdateTrack::new(track.id.clone(), set);
    plan(op, format!("{verb} {}", track.name), &[])
}

pub fn rename_track(track: &Track, name: &str) -> Plan {
    let op = UpdateTrack::new(track.id.clone(), one("name", name.into()));
    plan(op, format!("Rename {}", track.name), &[])
}

pub fn delete_track(track: &Track) -> Planned {
    if track.is_main() {
        return Err("The main track stays.".into());
    }
    let op = DeleteTrack::new(track.id.clone());
    Ok(plan(op, format!("Delete {}", track.name), &[]))
}

/// Pictures and text go on top, sounds below everything.
pub fn add_track(board: &Board, kind: TrackKind) -> Plan {
    let ((_, fields), name) = new_track(board, kind, &[]);
    let index = match kind {
        TrackKind::Audio => board.lanes.len(),
        _ => 0,
    };
    plan(track_op(fields, index), format!("Add {name}"), &[])
}

#[cfg(test)]
mod tests {
    use super::super::super::board::tests::sample;
    use super::super::tests::sent;
    use super::*;

    #[test]
    fn a_transform_keeps_its_other_values() {
        let board = sample();
        let id = board.lanes[board.main().unwrap()].clips[0].id().to_string();
        let plan = set_transform(&board, &id, "Scale", |it| it.scale = Some(1.5)).unwrap();
        assert_eq!(sent(&plan)[0]["set"]["transform"]["scale"], 1.5);
    }

    #[test]
    fn the_main_track_stays() {
        let board = sample();
        let main = &board.lanes[board.main().unwrap()].track;
        assert!(delete_track(main).is_err());
    }

    #[test]
    fn a_new_sound_track_goes_to_the_bottom() {
        let board = sample();
        let plan = add_track(&board, TrackKind::Audio);
        assert_eq!(sent(&plan)[0]["index"], board.lanes.len());
        assert_eq!(sent(&plan)[0]["track"]["kind"], "audio");
    }

    #[test]
    fn a_switch_turns_on_and_off() {
        let board = sample();
        let mut track = (*board.lanes[0].track).clone();
        assert_eq!(
            sent(&flip(&track, Switch::Mute))[0]["set"]["mixer"]["mute"],
            true
        );
        track.locked = Some(true);
        assert_eq!(sent(&flip(&track, Switch::Lock))[0]["set"]["locked"], false);
    }
}
