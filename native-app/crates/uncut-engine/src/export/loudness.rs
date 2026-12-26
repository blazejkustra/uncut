use std::sync::Arc;

use uncut_audio::{LoudnessGain, RATE, loudness_gain};
use uncut_core::Timeline;
use uncut_core::sound::Measured;
use uncut_media::Cancel;
use uncut_model::Project;

use crate::files::Files;
use crate::player::open_sounds;
use crate::{EngineError, MediaLibrary, Platform};

/// The gain with which a project plays at a loudness, as its export would find it, and how loud its
/// mix is without. None for silence, and when it is cancelled. Takes a while: it mixes all of it.
pub fn find_loudness_gain(
    platform: &Platform,
    library: Arc<dyn MediaLibrary>,
    project: &Arc<Project>,
    target_lufs: f64,
    cancel: &Cancel,
) -> Result<Option<LoudnessGain>, EngineError> {
    let timeline = Arc::new(Timeline::new(project));
    let envelope = |media: &str| library.envelope(&media.to_owned());
    let measured = Arc::new(Measured::of(&timeline, &envelope));
    let seconds = timeline.layout().duration / project.canvas.fps;
    let length = (seconds * f64::from(RATE)).round() as u64;
    let files = Files::new(platform.tools.clone());
    let sounds = open_sounds(files, library);
    let gain = loudness_gain(sounds, &timeline, measured, length, target_lufs, cancel);
    gain.map_err(of_file)
}

/// Of the temporary file that the mix is in.
pub(super) fn of_file(error: std::io::Error) -> EngineError {
    EngineError::Media {
        media: None,
        error: error.into(),
    }
}
