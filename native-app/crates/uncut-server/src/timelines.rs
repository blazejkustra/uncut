//! The timeline of the open project as a file for another editor.

use std::path::Path;
use std::sync::Arc;

use rustix::fs::{Access, access};
use uncut_core::flatten_sequences;
use uncut_core::interchange::{TimelineFormat, write_timeline};
use uncut_engine::why_not_writable;
use uncut_protocol::{Answer, Refusal, SaveTimeline, SavedTimeline};
use uncut_store::write_atomic;

use crate::library::ProjectFiles;
use crate::refusals::of_export as refusal;
use crate::service::{Core, ShownProject};
use crate::subtitles::check_place;

const NOWHERE: &str = "Choose where to save the timeline: a .fcpxml or .edl file.";
const NOTHING: &str = "The timeline is empty: there's nothing to export yet.";

pub(crate) fn save(core: &Arc<Core>, asked: SaveTimeline) -> Answer<SavedTimeline> {
    let no_project = || refusal("no-project", "Open a project first.");
    core.with_project(no_project, move |open| save_file(&open, &asked))
}

fn save_file(open: &ShownProject, asked: &SaveTimeline) -> Result<SavedTimeline, Refusal> {
    let project = flatten_sequences(&open.project).unwrap_or_else(|_| Arc::clone(&open.project));
    let path = Path::new(asked.output.trim());
    let format = TimelineFormat::of_name(&path.to_string_lossy());
    let format = format.filter(|_| path.is_absolute());
    let format = format.ok_or_else(|| refusal("invalid-path", NOWHERE))?;
    if project.tracks.iter().all(|track| track.items.is_empty()) {
        return Err(refusal("empty", NOTHING));
    }
    let folder = path.parent().unwrap_or(path);
    if !folder.is_dir() {
        let message = format!("The folder {} doesn't exist.", folder.display());
        return Err(refusal("invalid-path", message));
    }
    let not_writable = |error| refusal("invalid-path", why_not_writable(&error, folder));
    access(folder, Access::WRITE_OK).map_err(|error| not_writable(error.into()))?;
    let files = ProjectFiles::new(&open.folder, &project);
    check_place(path, &project, &files, asked.overwrite.unwrap_or(false))?;
    let written = write_timeline(&project, format, |media| {
        open.folder.join(&media.path).display().to_string()
    });
    write_atomic(path, &written.text).map_err(not_writable)?;
    Ok(SavedTimeline {
        path: path.display().to_string(),
        warnings: written.warnings,
    })
}
