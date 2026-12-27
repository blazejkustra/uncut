//! Finds the files of media that were moved, and tells the project where they are now.

use std::collections::HashMap;
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;

use serde_json::{Value, json};
use uncut_media::MediaKind;
use uncut_media::probe::{check_path, describe_failure, probe_file, project_probe};
use uncut_media::tools::Tools;
use uncut_model::{JsonField, Media, Project};
use uncut_protocol::{Answer, MissingMedia, Refusal, Relink, Relinked, WrongFile};

use crate::paths::name_of;
use crate::refusals;
use crate::service::{Core, ProjectThread, ShownProject};

/// How many files and folders are looked at before the search gives up.
const MOST_ENTRIES: usize = 200_000;

pub(crate) fn missing(core: &Arc<Core>) -> Answer<Vec<MissingMedia>> {
    core.with_project(refusals::no_project, |open| {
        let gone = gone_from(&open.project, &open.folder).into_iter();
        Ok(gone.map(|media| described(&media, &open.folder)).collect())
    })
}

pub(crate) fn relink(core: &Arc<Core>, asked: Relink) -> Answer<Relinked> {
    let (project, tools) = (core.project.clone(), core.tools.clone());
    core.with_project(refusals::no_project, move |open| {
        let gone = gone_from(&open.project, &open.folder);
        let path = Path::new(&asked.path);
        let found = match &asked.media_id {
            Some(id) => {
                check_path(path).map_err(|problem| refusals::not_brought(problem))?;
                found_beside(id, path, &gone, &open)
            }
            None => found_in(path, &gone),
        };
        link(&project, &tools, &open, found)
    })
}

fn gone_from(project: &Project, folder: &Path) -> Vec<Arc<Media>> {
    let media = project.media.iter();
    let gone = media.filter(|media| !folder.join(&media.path).is_file());
    gone.cloned().collect()
}

fn described(media: &Media, folder: &Path) -> MissingMedia {
    MissingMedia {
        id: media.id.clone(),
        name: media.name.clone(),
        path: folder.join(&media.path).display().to_string(),
    }
}

type Found = Vec<(Arc<Media>, PathBuf)>;

/// The chosen file, and the others that moved along with it.
fn found_beside(id: &str, file: &Path, gone: &[Arc<Media>], open: &ShownProject) -> Found {
    let mut media = open.project.media.iter();
    let Some(chosen) = media.find(|media| media.id == id) else {
        return Vec::new();
    };
    let before = open.folder.join(&chosen.path);
    let others = gone.iter().filter(|media| media.id != id);
    let others = others.filter_map(|media| {
        let moved = moved_along(&before, file, &open.folder.join(&media.path))?;
        Some((Arc::clone(media), moved))
    });
    let chosen = (Arc::clone(chosen), file.to_path_buf());
    std::iter::once(chosen).chain(others).collect()
}

/// Where a file is now, if its folder went the way of the one that `from` became `to` in, or if it
/// lies beside it.
fn moved_along(from: &Path, to: &Path, other: &Path) -> Option<PathBuf> {
    let (mut old, mut new) = (from.parent()?, to.parent()?);
    while old.file_name().is_some() && old.file_name() == new.file_name() {
        (old, new) = (old.parent()?, new.parent()?);
    }
    let along = other.strip_prefix(old).ok().map(|rest| new.join(rest));
    let beside = to.with_file_name(other.file_name()?);
    let places = along.into_iter().chain([beside]);
    places.into_iter().find(|place| place.is_file())
}

/// Looks for the files by name, in a folder and those inside it.
fn found_in(folder: &Path, gone: &[Arc<Media>]) -> Found {
    let mut named: HashMap<String, Vec<PathBuf>> = HashMap::new();
    for media in gone {
        named.entry(key_of(Path::new(&media.path))).or_default();
    }
    let mut folders = vec![folder.to_path_buf()];
    let mut looked_at = 0;
    while let Some(folder) = folders.pop() {
        let entries = fs::read_dir(&folder).into_iter().flatten().flatten();
        for entry in entries {
            looked_at += 1;
            if looked_at > MOST_ENTRIES {
                folders.clear();
                break;
            }
            let path = entry.path();
            let is_folder = entry.file_type().is_ok_and(|kind| kind.is_dir());
            if is_folder && !name_of(&path).starts_with('.') {
                folders.push(path);
            } else if !is_folder && let Some(places) = named.get_mut(&key_of(&path)) {
                places.push(path);
            }
        }
    }
    let found = gone.iter().filter_map(|media| {
        let before = Path::new(&media.path);
        let places = named.get(&key_of(before))?.iter();
        let place = places.max_by_key(|place| (parts_in_common(before, place), *place))?;
        Some((Arc::clone(media), place.clone()))
    });
    found.collect()
}

fn key_of(path: &Path) -> String {
    name_of(path).to_lowercase()
}

/// How many parts two paths share, counted from their ends.
fn parts_in_common(one: &Path, other: &Path) -> usize {
    let parts = |path: &Path| -> Vec<String> {
        let parts = path.components().rev();
        let parts = parts.filter(|part| matches!(part, Component::Normal(_)));
        let parts = parts.map(|part| part.as_os_str().to_string_lossy().to_lowercase());
        parts.collect()
    };
    let (one, other) = (parts(one), parts(other));
    let pairs = one.iter().zip(&other);
    pairs.take_while(|(one, other)| one == other).count()
}

struct Link {
    media: Arc<Media>,
    op: Value,
}

fn link(
    project: &ProjectThread,
    tools: &Tools,
    open: &ShownProject,
    found: Found,
) -> Result<Relinked, Refusal> {
    let mut wrong = Vec::new();
    let mut links = Vec::new();
    for (media, file) in found {
        match op_for(tools, open, &media, &file) {
            Ok(op) => links.push(Link { media, op }),
            Err(message) => wrong.push(WrongFile {
                name: media.name.clone(),
                message,
            }),
        }
    }
    let opening = open.opening;
    let answer = project.ask_and_wait(move |desk| {
        let opening = desk.opening_of(opening);
        let opening = opening.ok_or_else(refusals::project_was_closed)?;
        let mut apply = |links: &[Link]| {
            let ops = links.iter().map(|link| link.op.clone()).collect();
            desk.edit_in(&opening, None, |_, _| (ops, summary(links)))
        };
        let mut linked = Vec::new();
        if apply(&links).is_ok() {
            linked.extend(links.iter().map(|link| link.media.id.clone()));
        } else {
            for link in links.chunks(1) {
                match apply(link) {
                    Ok(_) => linked.push(link[0].media.id.clone()),
                    Err(refusal) => wrong.push(WrongFile {
                        name: link[0].media.name.clone(),
                        message: refusal.message,
                    }),
                }
            }
        }
        let now = desk.snapshot()?;
        let gone = gone_from(&now.project, &opening.folder).into_iter();
        let missing = gone.map(|media| described(&media, &opening.folder));
        Ok(Relinked {
            media: linked,
            wrong,
            missing: missing.collect(),
        })
    });
    answer.unwrap_or_else(|| Err(refusals::stopped()))
}

fn summary(links: &[Link]) -> String {
    match links {
        [one] => format!("Find the file of {}", one.media.name),
        many => format!("Find the files of {} media", many.len()),
    }
}

fn op_for(tools: &Tools, open: &ShownProject, media: &Media, file: &Path) -> Result<Value, String> {
    let probe = probe_file(tools, file).map_err(|error| describe_failure(&error))?;
    if probe.kind != media.kind {
        return Err(format!(
            "{} is {}, and the project needs {}.",
            name_of(file),
            kind_words(probe.kind),
            kind_words(media.kind)
        ));
    }
    let probe = project_probe(&probe, open.project.canvas.fps);
    let inside = file.strip_prefix(&open.folder).unwrap_or(file);
    let set = json!({ "path": inside.display().to_string(), "probe": probe.to_value() });
    Ok(json!({ "op": "update_media", "media": media.id, "set": set }))
}

fn kind_words(kind: MediaKind) -> &'static str {
    match kind {
        MediaKind::Video => "a video",
        MediaKind::Image => "a picture",
        MediaKind::Audio => "a sound",
    }
}
