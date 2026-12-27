//! A clip's sound as an item of its own.

use uncut_core::arrange::taken_ids;
use uncut_core::plan::DetachTo;
use uncut_model::MediaKind;

use super::super::board::{Board, Clip};
use super::{Plan, Planned};

/// The clip is muted, and the new sound under it is selected.
pub fn detach_audio(board: &Board, id: &str) -> Planned {
    let mut taken = taken_ids(&board.project);
    let detached = board
        .desk()
        .detach_audio(id, &mut taken, DetachTo::default())?;
    Ok(Plan::from(detached.plan).selecting(vec![detached.item]))
}

/// A clip of a video with sound, whether it was detached or not.
pub fn has_own_sound(clip: &Clip) -> bool {
    clip.media.as_ref().is_some_and(|media| {
        let probe = media.probe.as_ref();
        media.kind == MediaKind::Video
            && clip.item.item_type == uncut_model::ItemType::Clip
            && probe.is_some_and(|probe| probe.has_audio == Some(true))
    })
}

#[cfg(test)]
mod tests {
    use super::super::super::board::tests::one_clip;
    use super::super::tests::sent;
    use super::*;

    #[test]
    fn the_sound_gets_a_track_and_the_clip_goes_quiet() {
        let board = one_clip();
        assert!(has_own_sound(board.clip("a").unwrap()));
        let plan = detach_audio(&board, "a").unwrap();
        let after = Board::new(&plan.made(&board).unwrap());
        let sound = after.clip(&plan.select[0]).unwrap();
        assert_eq!((sound.start, sound.duration), (0.0, 100.0));
        assert_eq!(after.clip("a").unwrap().item.mute, Some(true));
        assert_eq!(after.mates("a"), [plan.select[0].as_str()]);
        assert_eq!(sent(&plan)[0]["op"], "add_track");
        assert!(detach_audio(&after, "a").is_err());
    }
}
