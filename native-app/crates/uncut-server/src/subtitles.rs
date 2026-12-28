//! Subtitles in files of their own: read, written, and those a project was given, which nothing
//! writes over.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use rustix::fs::{Access, access};
use serde_json::Value;
use uncut_compat::trouble;
use uncut_core::captions::{SPOKEN, language_name};
use uncut_core::flatten_sequences;
use uncut_core::plan::Desk;
use uncut_core::subtitles::{
    Cue, SubtitleFormat, TimedText, cues_in, decode, read_subtitles, write_subtitles,
};
use uncut_engine::why_not_writable;
use uncut_model::Project;
use uncut_protocol::{Answer, Refusal, SaveSubtitles, SavedSubtitles};
use uncut_store::{check_chosen_place, write_atomic, write_in_project};

use crate::library::ProjectFiles;
use crate::paths::{name_of, real};
use crate::refusals::of_export as refusal;
use crate::service::{Core, ShownProject};

/// An hour of dense subtitles is about 100 kB.
const MOST_MEGABYTES: u64 = 10;
const NOWHERE: &str = "Choose where to save the subtitles: a .srt or .vtt file.";
const NO_SUBTITLES: &str = "There are no captions or subtitles to export: make captions \
                            (Transcript, Make captions) or import a .srt or .vtt file first.";

/// Writes the captions and subtitles of the open project to a file.
pub(crate) fn save(core: &Arc<Core>, asked: SaveSubtitles) -> Answer<SavedSubtitles> {
    let no_project = || refusal("no-project", "Open a project first.");
    core.with_project(no_project, move |open| save_file(&open, &asked))
}

fn save_file(open: &ShownProject, asked: &SaveSubtitles) -> Result<SavedSubtitles, Refusal> {
    let project = flatten_sequences(&open.project).unwrap_or_else(|_| Arc::clone(&open.project));
    let path = Path::new(asked.output.trim());
    let format = SubtitleFormat::of_name(&path.to_string_lossy());
    let format = format.filter(|_| path.is_absolute());
    let format = format.ok_or_else(|| refusal("invalid-path", NOWHERE))?;
    let folder = path.parent().unwrap_or(path);
    if !folder.is_dir() {
        let message = format!("The folder {} doesn't exist.", folder.display());
        return Err(refusal("invalid-path", message));
    }
    let not_writable = |error| refusal("invalid-path", why_not_writable(&error, folder));
    access(folder, Access::WRITE_OK).map_err(|error| not_writable(error.into()))?;
    let files = ProjectFiles::new(&open.folder, &project);
    check_place(path, &project, &files, asked.overwrite.unwrap_or(false))?;
    let cues = cues_to_save(&project, asked.language.as_deref())?;
    let text = write_subtitles(&cues, project.canvas.fps, format);
    write_atomic(path, &text).map_err(not_writable)?;
    Ok(SavedSubtitles {
        path: path.display().to_string(),
        format: wire_format(format),
        cues: cues.len(),
    })
}

/// Refuses a place where something is that must not be lost.
pub(crate) fn check_place(
    path: &Path,
    project: &Project,
    files: &ProjectFiles,
    overwrite: bool,
) -> Result<(), Refusal> {
    let (name, target) = (name_of(path), real(path));
    let mut media = project
        .media
        .iter()
        .filter_map(|media| files.path(&media.id));
    if media.any(|media| real(media) == target) {
        let message = format!(
            "Saving as {name} would replace a file this project uses. Choose another name or \
             folder."
        );
        return Err(refusal("source-media", message));
    }
    check_chosen_place(files.folder(), path)
        .map_err(|error| refusal("invalid-path", trouble::sentence(&error)))?;
    if sources(files.folder()).contains(&target) {
        let message = format!(
            "{name} is a subtitles file this project imported, and Uncut never writes over it. \
             Choose another name."
        );
        return Err(refusal("source-media", message));
    }
    if !overwrite && path.symlink_metadata().is_ok() {
        let message = format!("{name} already exists in that folder.");
        return Err(refusal("exists", message));
    }
    Ok(())
}

/// In a language as an export asks for it, or in the one that shows.
pub(crate) fn cues_to_save(
    project: &Arc<Project>,
    language: Option<&str>,
) -> Result<Vec<Cue>, Refusal> {
    let cues = cues_in(&Desk::new(Arc::clone(project)), language);
    if !cues.is_empty() {
        return Ok(cues);
    }
    match language.filter(|language| *language != SPOKEN) {
        Some(language) => {
            let name = language_name(language);
            let message = format!("The captions have no translation to {name} yet.");
            Err(refusal("empty", message))
        }
        None => Err(refusal("empty", NO_SUBTITLES)),
    }
}

/// The cues of a file someone imports, or a sentence that says why there are none.
pub(crate) fn read_file(path: &Path) -> Result<Vec<TimedText>, String> {
    let name = name_of(path);
    let unreadable = |_| format!("{name} couldn't be read.");
    let size = fs::metadata(path).map_err(unreadable)?.len();
    if size > MOST_MEGABYTES * 1024 * 1024 {
        return Err(format!(
            "{name} is too big for a subtitles file (over {MOST_MEGABYTES} MB)."
        ));
    }
    let bytes = fs::read(path).map_err(unreadable)?;
    read_subtitles(&decode(&bytes), &name).map(|read| read.cues)
}

const SOURCES: &str = ".cache/subtitle-sources.json";

/// The subtitles files that a project was given.
fn sources(project_folder: &Path) -> Vec<PathBuf> {
    let text = fs::read_to_string(project_folder.join(SOURCES)).unwrap_or_default();
    let listed = serde_json::from_str::<Vec<Value>>(&text).unwrap_or_default();
    let paths = listed.iter().filter_map(Value::as_str);
    paths.map(PathBuf::from).collect()
}

/// Remembers them, as far as the cache of the project does.
pub(crate) fn remember_sources<'a>(
    project_folder: &Path,
    paths: impl IntoIterator<Item = &'a Path>,
) {
    let mut known = sources(project_folder);
    for path in paths.into_iter().map(real) {
        if !known.contains(&path) {
            known.push(path);
        }
    }
    let written = serde_json::to_string_pretty(&known).map_err(Into::into);
    let written = written.and_then(|text| write_in_project(project_folder, SOURCES, &text));
    if let Err(error) = written {
        tracing::warn!("the imported subtitles files couldn't be remembered: {error}");
    }
}

pub(crate) fn format_of(format: uncut_protocol::SubtitleFormat) -> SubtitleFormat {
    match format {
        uncut_protocol::SubtitleFormat::Srt => SubtitleFormat::Srt,
        uncut_protocol::SubtitleFormat::Vtt => SubtitleFormat::Vtt,
    }
}

fn wire_format(format: SubtitleFormat) -> uncut_protocol::SubtitleFormat {
    match format {
        SubtitleFormat::Srt => uncut_protocol::SubtitleFormat::Srt,
        SubtitleFormat::Vtt => uncut_protocol::SubtitleFormat::Vtt,
    }
}
