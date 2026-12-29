use std::sync::Arc;

use uncut_audio::{LoudnessError, LoudnessGain, RATE, loudness_gain};
use uncut_core::Timeline;
use uncut_core::sound::Measured;
use uncut_media::Cancel;
use uncut_media::tools::Tools;
use uncut_model::Project;

use crate::files::Files;
use crate::player::open_sounds;
use crate::{EngineError, MediaLibrary};

/// The gain with which a project plays at a loudness, as its export would find it, and how loud its
/// mix is without. None for silence, and when it is cancelled. Takes a while: it mixes all of it.
pub fn find_loudness_gain(
    tools: &Tools,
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
    let files = Files::new(tools.clone());
    let sounds = open_sounds(files, library);
    let gain = loudness_gain(sounds, &timeline, measured, length, target_lufs, cancel);
    gain.map_err(of_loudness)
}

pub(super) fn of_loudness(error: LoudnessError) -> EngineError {
    let (media, error) = match error {
        LoudnessError::File(error) => (None, error.into()),
        LoudnessError::Media(media, error) => (Some(media), error),
        LoudnessError::Target(_) => return EngineError::Refused(error.to_string()),
    };
    EngineError::Media { media, error }
}
