//! Subtitles among the imported files: each becomes a track of its own.

use std::collections::HashSet;
use std::sync::Arc;

use uncut_core::plan::Desk;
use uncut_core::subtitles::TimedText;
use uncut_model::{Id, Op, Project};
use uncut_protocol::ImportedSubtitles;

use super::job::{File, Left};
use crate::paths::name_of;

/// A subtitles file that could be read.
pub(super) struct Subtitles {
    pub file: File,
    pub cues: Vec<TimedText>,
}

/// What puts them on the timeline, with the places in the list of files.
#[derive(Default)]
pub(super) struct Tracks {
    pub ops: Vec<Op>,
    pub added: Vec<(usize, ImportedSubtitles)>,
}

pub(super) fn read(file: File, left: &mut Left) -> Option<Subtitles> {
    match crate::subtitles::read_file(file.path.as_ref()) {
        Ok(cues) => Some(Subtitles { file, cues }),
        Err(problem) => {
            left.fail(file.at, &file.path, problem);
            None
        }
    }
}

/// Each track is planned on the project with those before it.
pub(super) fn tracks(
    project: &Arc<Project>,
    files: &[Subtitles],
    taken: &mut HashSet<Id>,
    left: &mut Left,
) -> Tracks {
    let mut project = Arc::clone(project);
    let mut tracks = Tracks::default();
    for Subtitles { file, cues } in files {
        let desk = Desk::new(Arc::clone(&project));
        let name = name_of(file.path.as_ref());
        let planned = desk.import_subtitles(cues, &name, taken);
        let planned = planned.and_then(|made| Ok((desk.draft(&made.plan.ops)?, made)));
        match planned {
            Ok((after, made)) => {
                project = after;
                tracks.ops.extend(made.plan.ops);
                let added = ImportedSubtitles {
                    path: file.path.clone(),
                    track: made.track,
                    cues: made.cues,
                };
                tracks.added.push((file.at, added));
            }
            Err(problem) => left.fail(file.at, &file.path, problem),
        }
    }
    tracks
}
