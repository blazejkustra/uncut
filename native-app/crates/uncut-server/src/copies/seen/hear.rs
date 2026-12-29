use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use uncut_analysis::same_sound::{SoundTrace, heard_together};
use uncut_core::plan::{SameSounds, Sighted};
use uncut_media::{Cancel, MediaAddress, MediaError, MediaFile};
use uncut_model::{Id, Media};
use uncut_protocol::VisionOutput;

use super::ask::Asking;
use super::files_of;
use crate::copies::Copies;
use crate::copies::runs::NoCopy;

/// Recordings that were heard last, so that asking again is quick. An hour takes 4 MB.
const MOST_KEPT: usize = 12;
/// Of the whole work, what hearing the files takes.
const HEARING: f64 = 0.85;

#[derive(Default)]
pub(in crate::copies) struct HeardFiles(Mutex<VecDeque<(PathBuf, String, Arc<SoundTrace>)>>);

impl HeardFiles {
    fn of(&self, path: &Path, key: &str) -> Option<Arc<SoundTrace>> {
        let kept = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let mut kept = kept.iter();
        let found = kept.find(|(of, version, _)| of == path && version == key)?;
        Some(Arc::clone(&found.2))
    }

    fn keep(&self, path: PathBuf, key: String, trace: Arc<SoundTrace>) {
        let mut kept = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        kept.retain(|(of, _, _)| *of != path);
        kept.push_back((path, key, trace));
        if kept.len() > MOST_KEPT {
            kept.pop_front();
        }
    }
}

impl Copies {
    /// Blocks until all of these recordings were heard and compared.
    pub(super) fn hear(
        &self,
        asking: &Asking,
        recordings: &[Id],
        cancel: &Cancel,
    ) -> Result<Sighted, NoCopy> {
        let listed = asking.project.media.iter().map(Arc::as_ref);
        let of = |id: &Id| listed.clone().find(|media| media.id == *id);
        let media: Vec<&Media> = recordings.iter().filter_map(of).collect();
        let first = media.first().ok_or_else(|| missing("that recording"))?;
        let (files, _) = files_of(&asking.folder, first).ok_or_else(|| missing(&first.name))?;
        let part = asking.part(VisionOutput::Sounds, 0.0, 0.0);
        self.told_of(&files, part, cancel, |on_progress| {
            let share = HEARING / media.len() as f64;
            let mut traces = Vec::with_capacity(media.len());
            for (index, media) in media.iter().enumerate() {
                let mut on_part = |part: f64| on_progress((index as f64 + part) * share);
                traces.push(self.trace_of(&asking.folder, media, cancel, &mut on_part)?);
            }
            let traces: Vec<&SoundTrace> = traces.iter().map(Arc::as_ref).collect();
            let mut on_part = |part: f64| on_progress(HEARING + part * (1.0 - HEARING));
            let found = heard_together(&traces, cancel, &mut on_part)
                .map_err(|error| cannot_hear(first, &error))?;
            let mut same_sounds = SameSounds::default();
            for (of, found) in media.iter().zip(found) {
                if let Some((with, same)) = found {
                    same_sounds.add(of.id.clone(), media[with].id.clone(), same);
                }
            }
            Ok(Sighted::Sounds(same_sounds))
        })
    }

    fn trace_of(
        &self,
        folder: &Path,
        media: &Media,
        cancel: &Cancel,
        on_progress: &mut dyn FnMut(f64),
    ) -> Result<Arc<SoundTrace>, NoCopy> {
        let (files, path) = files_of(folder, media).ok_or_else(|| missing(&media.name))?;
        if let Some(trace) = self.heard.of(&path, &files.key) {
            return Ok(trace);
        }
        let mut hear = || {
            let file = MediaFile::open(&MediaAddress::File(path.clone()), &self.tools)?;
            let Some(mut sound) = file.sound()? else {
                return Ok(None);
            };
            SoundTrace::of(sound.as_mut(), cancel, on_progress).map(Some)
        };
        let trace = hear().map_err(|error| cannot_hear(media, &error))?;
        let silent = || NoCopy::Failed(format!("{} has no sound to line it up by.", media.name));
        let trace = Arc::new(trace.ok_or_else(silent)?);
        self.heard.keep(path, files.key, Arc::clone(&trace));
        Ok(trace)
    }
}

fn missing(name: &str) -> NoCopy {
    NoCopy::Failed(format!("The file of {name} is missing."))
}

fn cannot_hear(media: &Media, error: &MediaError) -> NoCopy {
    match error {
        MediaError::Cancelled => NoCopy::Cancelled,
        error => NoCopy::Failed(format!(
            "The sound of {} couldn't be read: {error}",
            media.name
        )),
    }
}
