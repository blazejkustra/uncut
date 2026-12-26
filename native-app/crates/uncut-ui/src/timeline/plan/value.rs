//! Edits of one value of a sound or a track.

use uncut_core::plan::TrackSwitch;
use uncut_model::{Edge, Id, Item, TrackKind};

use super::super::board::Board;
use super::{Plan, Planned};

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
    board.desk().set_volume(&sound.id, db).map(Plan::from)
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Fade {
    In,
    Out,
}

/// Together the fades are never longer than the item.
pub fn set_fade(board: &Board, id: &str, fade: Fade, frames: f64) -> Planned {
    let edge = match fade {
        Fade::In => Edge::Start,
        Fade::Out => Edge::End,
    };
    board.desk().set_fade(id, edge, frames).map(Plan::from)
}

/// Turns a switch of a track over.
pub fn flip(board: &Board, track: &str, switch: TrackSwitch) -> Planned {
    board.desk().switch_track(track, switch).map(Plan::from)
}

/// Without letters the name stays.
pub fn rename_track(board: &Board, track: &str, name: &str) -> Plan {
    let plan = board.desk().rename_track(track, name);
    plan.map(Plan::from).unwrap_or_default()
}

pub fn delete_track(board: &Board, track: &Id) -> Planned {
    board.desk().delete_track(track).map(Plan::from)
}

/// Pictures and text go on top, sounds below everything.
pub fn add_track(board: &Board, kind: TrackKind) -> Plan {
    board.desk().add_track(kind, None).into()
}

#[cfg(test)]
mod tests {
    use super::super::super::board::tests::sample;
    use super::super::tests::sent;
    use super::*;

    #[test]
    fn the_main_track_stays() {
        let board = sample();
        let main = &board.lanes[board.main().unwrap()].track;
        assert!(delete_track(&board, &main.id).is_err());
    }

    #[test]
    fn a_new_sound_track_goes_to_the_bottom() {
        let board = sample();
        let plan = add_track(&board, TrackKind::Audio);
        let after = plan.preview(&board);
        assert_eq!(after.lanes.len(), board.lanes.len() + 1);
        assert_eq!(after.lanes.last().unwrap().track.kind, TrackKind::Audio);
    }

    #[test]
    fn a_switch_turns_on_and_leaves_nothing_behind() {
        let board = sample();
        let on = flip(&board, "titles", TrackSwitch::Locked).unwrap();
        assert_eq!(sent(&on)[0]["set"]["locked"], true);
        let locked = on.preview(&board);
        let off = flip(&locked, "titles", TrackSwitch::Locked).unwrap();
        assert!(sent(&off)[0]["set"]["locked"].is_null());
    }
}
