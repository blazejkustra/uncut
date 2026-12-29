use std::collections::HashSet;
use std::sync::Arc;

use uncut_audio::{LoudnessTrace, MixEngine, OpenSound, RATE};
use uncut_core::Timeline;
use uncut_core::sound::{Measured, tracks_on};
use uncut_media::Cancel;
use uncut_media::tools::Tools;
use uncut_model::{Id, Item, Project, Track};

use super::loudness::of_loudness;
use crate::files::Files;
use crate::player::open_sounds;
use crate::{EngineError, MediaLibrary};

/// The loudness over time of a mix as its export makes it, and of each group of its items alone,
/// with the gains and the ducking they have in it. None for what isn't heard. Takes a while: it
/// mixes all of it once for the whole and once for each group.
pub fn trace_mix(
    tools: &Tools,
    library: Arc<dyn MediaLibrary>,
    project: &Arc<Project>,
    groups: &[HashSet<Id>],
    cancel: &Cancel,
) -> Result<Vec<Option<LoudnessTrace>>, EngineError> {
    let whole = Arc::new(Timeline::new(project));
    let envelope = |media: &str| library.envelope(&media.to_owned());
    let measured = Arc::new(Measured::of(&whole, &envelope));
    let seconds = whole.layout().duration / project.canvas.fps;
    let length = (seconds * f64::from(RATE)).round() as u64;
    let sounds = open_sounds(Files::new(tools.clone()), library);
    let trace = |timeline: &Arc<Timeline>| {
        let mut mix = MixEngine::new(OpenSound::clone(&sounds));
        mix.set_timeline(Arc::clone(timeline), Arc::clone(&measured));
        if !mix.has_sound() {
            return Ok(None);
        }
        let trace = LoudnessTrace::of(&mut mix, length, cancel);
        trace.map(Some).map_err(of_loudness)
    };
    let mut traces = vec![trace(&whole)?];
    for group in groups {
        let alone = Arc::new(only(project, group));
        traces.push(trace(&Arc::new(Timeline::new(&alone)))?);
        if cancel.is_cancelled() {
            return Err(EngineError::Cancelled);
        }
    }
    Ok(traces)
}

/// The project with every other item silent. Mutes and solos have done their part before.
fn only(project: &Project, group: &HashSet<Id>) -> Project {
    let on = tracks_on(project);
    let tracks = project.tracks.iter().zip(on).map(|(track, is_on)| {
        let items = track.items.iter().map(|item| {
            let is_heard = is_on && group.contains(&item.id);
            Arc::new(Item {
                mute: if is_heard { item.mute } else { Some(true) },
                ..(**item).clone()
            })
        });
        let mixer = track.mixer.clone().map(|mut mixer| {
            mixer.mute = None;
            mixer.solo = None;
            mixer
        });
        Arc::new(Track {
            items: items.collect(),
            mixer,
            ..(**track).clone()
        })
    });
    Project {
        tracks: tracks.collect(),
        ..project.clone()
    }
}
