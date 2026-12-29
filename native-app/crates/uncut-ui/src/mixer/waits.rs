//! What an effect waits for before it does what its settings say.

use gpui::App;
use uncut_model::Track;

use crate::analyses::Analyses;
use crate::desk::Models;
use crate::timeline::board::Board;
use crate::timeline::plan::{self, Switch};

pub fn sounding(board: &Board, track: &Track) -> Vec<(String, String)> {
    let lane = board.lanes.iter().find(|lane| lane.track.id == track.id);
    let clips = lane.into_iter().flat_map(|lane| &lane.clips);
    let media = clips
        .filter(|clip| super::has_sound(clip))
        .filter_map(|clip| {
            let media = clip.media.as_ref()?;
            Some((media.id.clone(), media.name.clone()))
        });
    media.collect()
}

pub fn is_heard(board: &Board, track: &Track) -> bool {
    let mut lanes = board.lanes.iter();
    let has_solo = lanes.any(|lane| Switch::Solo.is_on(&lane.track));
    !Switch::Mute.is_on(track) && (!has_solo || Switch::Solo.is_on(track))
}

/// The recordings whose noise its removal goes by.
pub fn need_noise(models: &Models, track: &str, cx: &mut App) {
    let Some(board) = models.session.read(cx).kept_board() else {
        return;
    };
    let Ok(track) = plan::track(&board, track) else {
        return;
    };
    let media = sounding(&board, track).into_iter().map(|(id, _)| id);
    let media: Vec<String> = media.collect();
    models
        .analyses
        .update(cx, |analyses, cx| analyses.need_levels(&media, cx));
}

pub fn of_noise(board: &Board, track: &Track, analyses: &Analyses) -> &'static str {
    let mut media = sounding(board, track).into_iter();
    match media.any(|(id, _)| analyses.level(&id).is_some()) {
        true => "Goes by the noise that was measured in the quiet parts of this track.",
        false => "Takes the noise to be at \u{2212}40 dB until this track has been measured.",
    }
}
