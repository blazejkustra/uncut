//! Films kept as templates: the timeline without its footage, and the scripts of its graphics.

use std::collections::HashMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde_json::{Value, json};
use uncut_compat::json as own_json;
use uncut_compat::trouble;
use uncut_core::plan::{Desk, Film, FilmFill, FilmPart};
use uncut_engine::Outlines;
use uncut_model::{Canvas, JsonField as _, Op, Project};
use uncut_protocol::{FilledPlace, FilmPlace, FilmTemplate, PlaceKind, TemplateInfo};
use uncut_store::write_atomic;

use super::scripts::{GRAPHICS, bring, copy_all, needed, renamed};

const FILE: &str = "film.json";

/// A film as it lies on the disk.
pub struct Kept {
    pub info: TemplateInfo,
    folder: PathBuf,
    film: Film,
    canvas: Canvas,
}

fn said(error: io::Error) -> String {
    trouble::sentence(&error)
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

impl Kept {
    /// Brings the files of its graphics into the project, where they get other names when theirs
    /// are taken.
    pub fn bring_graphics(&mut self, project: &Path) -> Result<(), String> {
        let suffix = bring(&self.folder.join(GRAPHICS), project, &self.info.id)?;
        self.film.rename_graphics(|name| renamed(name, &suffix));
        Ok(())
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
        let pasted = desk.use_film(
            &self.film,
            &self.canvas,
            &filled.collect(),
            &mut Outlines::default(),
        )?;
        Ok((pasted.plan.ops, format!("Use {}", self.info.name)))
    }
}
