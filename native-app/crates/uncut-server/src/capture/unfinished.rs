//! Takes of this Mac that Uncut couldn't finish, as after a crash. A note lies beside each take from
//! its first moment until it is in the project.

use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};

use uncut_media::probe::probe_file;
use uncut_media::tools::Tools;
use uncut_model::Project;
use uncut_protocol::{CAPTURE_FOLDER, SaveMulti, UnfinishedTake};
use uncut_store::{place_in_project, write_in_project};

const NOTES: &str = "media/captures/.unfinished";

/// Notes how a take has to be saved, for the case that nobody can any more.
pub fn note_take(project: &Path, take: &SaveMulti) -> io::Result<()> {
    let real = project.canonicalize()?;
    let mut take = take.clone();
    for part in &mut take.parts {
        let path = Path::new(&part.path);
        let own = path
            .strip_prefix(&real)
            .or_else(|_| path.strip_prefix(project));
        let own = own.map_err(|_| io::Error::other("The take isn't in the project."))?;
        part.path = own.display().to_string();
    }
    let id = take.parts.first().and_then(|part| id_of(&part.path));
    let id = id.ok_or_else(|| io::Error::other("The take isn't in the folder of takes."))?;
    write_in_project(project, note(&id), &serde_json::to_string(&take)?)
}

pub(crate) fn forget(project: &Path, stored: &str) {
    if let Some(id) = id_of(stored)
        && let Ok(note) = place_in_project(project, note(&id))
    {
        let _ = fs::remove_file(note);
    }
}

fn note(id: &str) -> PathBuf {
    Path::new(NOTES).join(format!("{id}.json"))
}

/// The folder of a take, or its only file.
fn id_of(stored: &str) -> Option<String> {
    let place = Path::new(stored).strip_prefix(CAPTURE_FOLDER).ok()?;
    match place.components().next()? {
        Component::Normal(name) => Some(name.to_str()?.to_owned()),
        _ => None,
    }
}

/// Blocks.
pub(crate) fn list(tools: &Tools, folder: &Path, project: &Project) -> Vec<UnfinishedTake> {
    let notes = fs::read_dir(folder.join(NOTES)).into_iter().flatten();
    let names = notes.flatten().map(|entry| entry.file_name());
    let names = names.filter_map(|name| name.to_str()?.strip_suffix(".json").map(str::to_owned));
    let mut ids: Vec<_> = names.collect();
    ids.sort();
    let takes = ids.into_iter().filter_map(|id| {
        let take = read(folder, &id)?;
        let mut paths = take.parts.iter().map(|part| part.path.as_str());
        let is_saved = |path: &str| project.media.iter().any(|media| media.path == path);
        let path = folder.join(CAPTURE_FOLDER).join(&id);
        if !path.exists() || paths.any(is_saved) {
            forget(folder, &take.parts.first()?.path);
            return None;
        }
        let lengths = take.parts.iter().filter_map(|part| {
            let probe = probe_file(tools, &folder.join(&part.path)).ok()?;
            probe.duration_seconds
        });
        let seconds = lengths.fold(0.0, f64::max);
        (seconds > 0.0).then(|| UnfinishedTake {
            path: path.display().to_string(),
            seconds,
            id,
        })
    });
    takes.collect()
}

/// How the take has to be saved. Its paths are relative to the project.
fn read(folder: &Path, id: &str) -> Option<SaveMulti> {
    let is_plain = id_of(&format!("{CAPTURE_FOLDER}/{id}")).as_deref() == Some(id);
    let file = place_in_project(folder, note(id))
        .ok()
        .filter(|_| is_plain)?;
    let take: SaveMulti = serde_json::from_str(&fs::read_to_string(file).ok()?).ok()?;
    let is_its = |path: &str| id_of(path).as_deref() == Some(id);
    let has_own = !take.parts.is_empty() && take.parts.iter().all(|part| is_its(&part.path));
    has_own.then_some(take)
}

pub(crate) fn saving(folder: &Path, id: &str) -> Result<SaveMulti, String> {
    let take = read(folder, id).ok_or("That take isn't there any more.")?;
    let parts = take.parts.into_iter().map(|mut part| {
        part.path = folder.join(&part.path).display().to_string();
        part
    });
    Ok(SaveMulti {
        parts: parts.collect(),
        ..take
    })
}
