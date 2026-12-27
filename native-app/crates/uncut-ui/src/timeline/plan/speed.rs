//! How fast an item plays. It keeps playing the same stretch of its media, so its length changes.

use uncut_core::plan::{Ramp, Retime, SPEED_PRESETS};
use uncut_model::{Id, Item, SpeedKey};

use super::super::board::Board;
use super::{Plan, Planned, for_all, sound_of};

pub const SPEEDS: [f64; SPEED_PRESETS.len()] = SPEED_PRESETS;

pub fn is_ramped(item: &Item) -> bool {
    item.speed_curve().is_some()
}

fn retimed(board: &Board, id: &str, retime: Retime) -> Plan {
    Plan::from(retime.plan).moving_footage(board, id)
}

pub fn set_speed(board: &Board, id: &str, speed: f64) -> Planned {
    let retime = board.desk().set_speed(id, speed, None)?;
    Ok(retimed(board, id, retime))
}

/// By the id of a preset. None goes back to one speed.
pub fn set_ramp(board: &Board, id: &str, preset: Option<&str>) -> Planned {
    match preset {
        Some(preset) => ramped(board, id, Ramp::Preset(preset)),
        None => Ok(retimed(board, id, board.desk().set_ramp(id, Ramp::None)?)),
    }
}

fn ramped(board: &Board, id: &str, ramp: Ramp) -> Planned {
    let desk = board.desk();
    let retime = desk.apart(id, |desk| desk.set_ramp(id, ramp))?;
    let note = "The sound is unlinked and keeps its speed";
    Ok(retimed(board, id, retime).noting(desk.is_linked(id), note))
}

/// Keys of its own.
pub(super) fn set_speed_keys(board: &Board, id: &str, keys: &[SpeedKey]) -> Planned {
    ramped(board, id, Ramp::Keys(keys))
}

pub fn set_reverse(board: &Board, id: &str, is_reversed: bool) -> Planned {
    let desk = board.desk();
    let retime = desk.apart(id, |desk| desk.set_reverse(id, is_reversed))?;
    let note = "The sound is unlinked and plays forwards";
    Ok(Plan::from(retime.plan).noting(desk.is_linked(id), note))
}

/// Of the clip and of the sound that is linked to it, which is the one that is heard.
pub fn set_keeps_pitch(board: &Board, id: &str, keeps: bool) -> Planned {
    let sound = sound_of(board, id).map(|sound| sound.id.clone());
    let ids: Vec<Id> = std::iter::once(id.into())
        .chain(sound.filter(|it| *it != *id))
        .collect();
    let plan = for_all(board, &ids, |board, id| keep_pitch(board, id, keeps))?;
    let summary = if keeps {
        "Keep pitch"
    } else {
        "Pitch follows speed"
    };
    Ok(Plan {
        summary: summary.to_string(),
        ..plan
    })
}

fn keep_pitch(board: &Board, id: &str, keeps: bool) -> Planned {
    let clip = board
        .clip(id)
        .ok_or("That item isn't in the project any more.")?;
    let retime = board.desk().set_speed(id, clip.speed(), Some(keeps))?;
    Ok(retime.plan.into())
}

#[cfg(test)]
mod tests {
    use super::super::super::board::Clip;
    use super::super::super::board::tests::{board, one_clip, sample};
    use super::super::tests::sent;
    use super::*;
    use uncut_core::plan::{RAMP_PRESETS, RampPreset};

    fn a_video(board: &Board) -> &Clip {
        let mut clips = board.lanes[board.main().unwrap()].clips.iter();
        clips.find(|clip| clip.media_frames().is_some()).unwrap()
    }

    #[test]
    fn twice_as_fast_is_half_as_long() {
        let board = sample();
        let clip = a_video(&board);
        let plan = set_speed(&board, clip.id(), 2.0).unwrap();
        let set = &sent(&plan)[0]["set"];
        assert_eq!(set["speed"], 2);
        assert_eq!(
            set["duration"].as_f64(),
            Some((clip.duration / 2.0).round())
        );
    }

    #[test]
    fn what_lies_over_the_footage_follows_it_when_that_is_linked() {
        let board = board(serde_json::json!([
            { "id": "titles", "kind": "text", "name": "Titles", "items": [
                { "id": "t", "type": "text", "text": "Harbour", "start": 130, "duration": 20 },
            ]},
            { "id": "main", "kind": "video", "name": "Footage", "role": "main", "items": [
                { "id": "a", "type": "clip", "media": "m", "in": 0, "duration": 100 },
                { "id": "b", "type": "clip", "media": "m", "in": 100, "duration": 80 },
            ]},
        ]));
        let start = |plan: &Plan| {
            let after = Board::new(&plan.made(&board).unwrap());
            after.clip("t").unwrap().start
        };
        let plan = set_speed(&board, "a", 2.0).unwrap();
        assert_eq!(start(&plan), 130.0);
        assert_eq!(start(&plan.with_overlays(&board)), 80.0);
    }

    #[test]
    fn a_ramp_plays_the_same_stretch_of_the_media() {
        let board = one_clip();
        let clip = a_video(&board);
        let span = clip.item.source_span();
        for ramp in &RAMP_PRESETS {
            let plan = set_ramp(&board, clip.id(), Some(ramp.id)).unwrap();
            let after = plan.preview(&board);
            let item = &after.clip(clip.id()).unwrap().item;
            let plays = item.source_span();
            assert!(
                (plays - span).abs() < 6.0,
                "{}: {plays} for {span}",
                ramp.label
            );
            let keys = item.speed_keys.as_deref().unwrap();
            assert_eq!(RampPreset::of(keys, item.duration), Some(ramp));
        }
    }

    #[test]
    fn backwards_twice_is_where_it_was() {
        let board = one_clip();
        let clip = a_video(&board);
        let back = set_reverse(&board, clip.id(), true)
            .unwrap()
            .preview(&board);
        let again = set_reverse(&back, clip.id(), false).unwrap().preview(&back);
        let after = again.clip(clip.id()).unwrap();
        assert!((after.source_in - clip.source_in).abs() <= 1.0);
        assert_eq!(after.item.reverse, None);
    }
}
