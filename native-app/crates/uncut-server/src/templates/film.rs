//! Films kept as templates: the timeline without its footage, and the scripts of its graphics.

use std::collections::{BTreeSet, HashMap};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde_json::{Value, json};
use uncut_compat::json as own_json;
use uncut_core::plan::{Desk, Film, FilmFill, FilmPart};
use uncut_model::{Canvas, JsonField as _, Op, Project};
use uncut_protocol::{FilledPlace, FilmPlace, FilmTemplate, PlaceKind, TemplateInfo};
use uncut_store::{folder_in_project, write_atomic};

use crate::whole_files::{copy_new, have_same_bytes};

const FILE: &str = "film.json";
const GRAPHICS: &str = "graphics";
const LARGEST_FILE: u64 = 40 * 1024 * 1024;
const MOST_FILES: usize = 200;

/// A film as it lies on the disk.
pub struct Kept {
    pub info: TemplateInfo,
    folder: PathBuf,
    film: Film,
    canvas: Canvas,
}

fn said(error: io::Error) -> String {
    error.to_string()
}

fn frames(frames: f64) -> u64 {
    frames.max(0.0).round() as u64
}

fn info_of(value: &Value, id: &str, film: &Film, canvas: &Canvas) -> TemplateInfo {
    let text = |key: &str| value[key].as_str().unwrap_or_default().to_string();
    let names = &value["media"];
    let places = film.places(&|media| names[media].as_str().map(str::to_string));
    let places = places.into_iter().map(|place| FilmPlace {
        id: place.item,
        kind: match place.part {
            FilmPart::Picture => PlaceKind::Picture,
            FilmPart::Sound => PlaceKind::Sound,
            FilmPart::Text => PlaceKind::Text,
        },
        shown: place.shown,
        start: frames(place.start),
        length: frames(place.length),
    });
    TemplateInfo {
        id: id.to_string(),
        name: text("name"),
        description: text("description"),
        film: Some(FilmTemplate {
            width: canvas.width as u32,
            height: canvas.height as u32,
            length: frames(film.length()),
            fps: canvas.fps.round() as u32,
            places: places.collect(),
        }),
        ..TemplateInfo::default()
    }
}

pub fn read(folder: &Path) -> Option<Kept> {
    let id = folder.file_name()?.to_str()?;
    let file = folder.join(FILE);
    if !file.symlink_metadata().ok()?.is_file() {
        return None;
    }
    let value = own_json::parse(&fs::read_to_string(file).ok()?).ok()?;
    let film = Film::from_value(&value["items"])?;
    let canvas = Canvas::from_value(value["canvas"].clone()).ok()?;
    Some(Kept {
        info: info_of(&value, id, &film, &canvas),
        folder: folder.to_path_buf(),
        film,
        canvas,
    })
}

/// Files of a folder, as names from it. Links aren't followed.
fn files_in(folder: &Path) -> Vec<String> {
    let mut found = Vec::new();
    let mut open = vec![PathBuf::new()];
    while let Some(inner) = open.pop() {
        let entries = fs::read_dir(folder.join(&inner)).into_iter().flatten();
        for entry in entries.flatten() {
            let name = inner.join(entry.file_name());
            match entry.file_type() {
                Ok(kind) if kind.is_dir() => open.push(name),
                Ok(kind) if kind.is_file() => {
                    found.extend(name.to_str().map(str::to_string));
                }
                _ => {}
            }
        }
    }
    found.sort();
    found
}

/// The scripts and whatever they name: other scripts, pictures and models.
fn needed(folder: &Path, scripts: Vec<String>) -> Vec<String> {
    let all = files_in(folder);
    let mut needed = BTreeSet::new();
    let mut open = scripts;
    while let Some(name) = open.pop() {
        if !all.contains(&name) || !needed.insert(name.clone()) {
            continue;
        }
        let Ok(text) = fs::read_to_string(folder.join(&name)) else {
            continue;
        };
        let is_named = |file: &&String| {
            let last = Path::new(file.as_str()).file_name();
            let last = last.and_then(|last| last.to_str()).unwrap_or(file);
            text.contains(last)
        };
        open.extend(all.iter().filter(is_named).cloned());
    }
    needed.into_iter().take(MOST_FILES).collect()
}

fn copy_all(from: &Path, names: &[String], into: &Path) -> io::Result<()> {
    for name in names {
        let source = from.join(name);
        if source.symlink_metadata()?.len() > LARGEST_FILE {
            continue;
        }
        let target = into.join(name);
        let (Some(folder), Some(last)) = (target.parent(), target.file_name()) else {
            continue;
        };
        fs::create_dir_all(folder)?;
        copy_new(&source, folder, &last.to_string_lossy())?;
    }
    Ok(())
}

/// Keeps the edit of a project in a new folder.
pub fn save(
    folder: &Path,
    project_folder: &Path,
    project: &Arc<Project>,
    name: &str,
    description: &str,
) -> Result<(), String> {
    let film = Desk::new(Arc::clone(project)).film()?;
    let media = project.media.iter();
    let media: HashMap<_, _> = media.map(|media| (&media.id, &media.name)).collect();
    let value = json!({
        "name": name,
        "description": description,
        "canvas": project.canvas.to_value(),
        "media": media,
        "items": film.to_value(),
    });
    let graphics = project_folder.join(GRAPHICS);
    let kept = || -> io::Result<()> {
        fs::create_dir_all(folder)?;
        copy_all(
            &graphics,
            &needed(&graphics, film.graphics()),
            &folder.join(GRAPHICS),
        )?;
        let text = own_json::stringify_pretty(&value, 2) + "\n";
        write_atomic(&folder.join(FILE), &text)
    };
    kept().map_err(|error| {
        let _ = fs::remove_dir_all(folder);
        said(error)
    })
}

fn is_same_folder(kept: &Path, names: &[String], there: &Path) -> bool {
    names.iter().all(|name| {
        let (one, other) = (kept.join(name), there.join(name));
        other.is_file() && have_same_bytes(&one, &other).unwrap_or(false)
    })
}

impl Kept {
    /// Brings the scripts into a folder of the project's graphics that is theirs alone.
    pub fn bring_graphics(&mut self, project: &Path) -> Result<(), String> {
        let kept = self.folder.join(GRAPHICS);
        let names = files_in(&kept);
        if names.is_empty() {
            return Ok(());
        }
        let id = &self.info.id;
        let numbered = (2..100).map(|number| format!("{id}-{number}"));
        for folder in std::iter::once(id.clone()).chain(numbered) {
            let there = project.join(GRAPHICS).join(&folder);
            if there.symlink_metadata().is_ok() && !is_same_folder(&kept, &names, &there) {
                continue;
            }
            let into = folder_in_project(project, Path::new(GRAPHICS).join(&folder));
            copy_all(&kept, &names, &into.map_err(said)?).map_err(said)?;
            self.film.move_graphics(&folder);
            return Ok(());
        }
        Err("Remove some of the old copies of this template from the project first.".to_string())
    }

    pub fn plan(
        &self,
        project: &Arc<Project>,
        filled: Vec<FilledPlace>,
    ) -> Result<(Vec<Op>, String), String> {
        let filled = filled.into_iter().filter_map(|place| {
            let media = place.media.map(FilmFill::Media);
            Some((place.id, media.or(place.text.map(FilmFill::Text))?))
        });
        let desk = Desk::new(Arc::clone(project));
        let pasted = desk.use_film(&self.film, &self.canvas, &filled.collect())?;
        Ok((pasted.plan.ops, format!("Use {}", self.info.name)))
    }
}
