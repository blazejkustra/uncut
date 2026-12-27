//! Templates: those that come with Uncut, the user's own briefs in `templates/<id>.md`, and films
//! in `templates/<id>/`.

mod facts;
mod film;
mod scripts;
mod text;

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use uncut_model::JsonField as _;
use uncut_protocol::{
    Answer, ProjectSnapshot, Refusal, SaveFilm, SaveTemplate, TemplateFilled, TemplateInfo,
    UseFilm, WhichTemplate,
};
use uncut_store::write_atomic;

use crate::brand;
use crate::refusals::{self, of_template};
use crate::service::Core;

const BUILT_IN: [(&str, &str); 4] = [
    (
        "keynote-one-take",
        include_str!("builtin/keynote-one-take.txt"),
    ),
    (
        "one-shape-never-cut",
        include_str!("builtin/one-shape-never-cut.txt"),
    ),
    ("beat-cut-reel", include_str!("builtin/beat-cut-reel.txt")),
    (
        "talking-head-subtitles",
        include_str!("builtin/talking-head-subtitles.txt"),
    ),
];
const LARGEST_FILE: u64 = 4 * text::LONGEST_BODY as u64 + 4096;

fn folder_of(data_folder: &Path) -> PathBuf {
    data_folder.join("templates")
}

fn is_built_in(id: &str) -> bool {
    BUILT_IN.iter().any(|(known, _)| *known == id)
}

fn invalid(problem: impl Into<String>) -> Refusal {
    of_template("invalid", problem)
}

fn failed(problem: impl ToString) -> Refusal {
    of_template("failed", problem.to_string())
}

fn gone() -> Refusal {
    of_template("not-found", "That template isn't there any more.")
}

/// A plain file of a sane size. What a link leads to doesn't count.
fn own_brief(file: &Path) -> Option<TemplateInfo> {
    let id = file.file_name()?.to_str()?.strip_suffix(".md")?;
    let about = file.symlink_metadata().ok()?;
    let is_readable = about.is_file() && about.len() <= LARGEST_FILE;
    if !is_readable || !brand::is_id(id) || is_built_in(id) {
        return None;
    }
    Some(text::read(&fs::read_to_string(file).ok()?, id))
}

fn own_film(folder: &Path) -> Option<film::Kept> {
    let is_folder = folder.symlink_metadata().is_ok_and(|about| about.is_dir());
    is_folder.then(|| film::read(folder)).flatten()
}

fn all(data_folder: &Path) -> Vec<TemplateInfo> {
    let built_in = BUILT_IN.iter().map(|(id, file)| TemplateInfo {
        builtin: Some(true),
        ..text::read(file, id)
    });
    let entries = fs::read_dir(folder_of(data_folder)).into_iter().flatten();
    let entries = entries.flatten().map(|entry| entry.path());
    let own = entries.filter_map(|path| {
        let brief = own_brief(&path);
        brief.or_else(|| Some(own_film(&path)?.info))
    });
    let mut own: Vec<_> = own.collect();
    own.sort_by_key(|template| (template.name.to_lowercase(), template.id.clone()));
    built_in.chain(own).collect()
}

pub(crate) fn list(core: &Arc<Core>) -> Answer<Vec<TemplateInfo>> {
    let data_folder = core.data_folder.clone();
    core.off_the_loop(move || Ok(all(&data_folder)))
}

fn save_brief(data_folder: &Path, template: &TemplateInfo) -> Result<(), Refusal> {
    if !brand::is_id(&template.id) {
        return Err(invalid(
            "A template's id is lowercase letters, digits and dashes.",
        ));
    }
    if is_built_in(&template.id) {
        return Err(of_template(
            "builtin",
            "That's one of Uncut's templates, which can't be changed. Duplicate it to make your own.",
        ));
    }
    if template.name.trim().is_empty() {
        return Err(invalid("Give the template a name."));
    }
    if template.body.chars().count() > text::LONGEST_BODY {
        let most = text::LONGEST_BODY;
        return Err(invalid(format!("A template is at most {most} characters.")));
    }
    let folder = folder_of(data_folder);
    let file = folder.join(format!("{}.md", template.id));
    let there = file.symlink_metadata();
    if there.is_ok_and(|about| !about.is_file()) || folder.join(&template.id).exists() {
        return Err(invalid(
            "Something else has that template's name. Choose another one.",
        ));
    }
    fs::create_dir_all(&folder).map_err(failed)?;
    write_atomic(&file, &text::write(template)).map_err(failed)
}

pub(crate) fn save(core: &Arc<Core>, asked: SaveTemplate) -> Answer<Vec<TemplateInfo>> {
    let data_folder = core.data_folder.clone();
    core.off_the_loop(move || {
        save_brief(&data_folder, &asked.template)?;
        Ok(all(&data_folder))
    })
}

pub(crate) fn delete(core: &Arc<Core>, which: WhichTemplate) -> Answer<Vec<TemplateInfo>> {
    let data_folder = core.data_folder.clone();
    core.off_the_loop(move || {
        if is_built_in(&which.id) {
            let problem = "Uncut's own templates can't be deleted.";
            return Err(of_template("builtin", problem));
        }
        if !brand::is_id(&which.id) {
            return Err(gone());
        }
        let folder = folder_of(&data_folder);
        let (brief, film) = (
            folder.join(format!("{}.md", which.id)),
            folder.join(&which.id),
        );
        if own_brief(&brief).is_some() {
            fs::remove_file(brief).map_err(failed)?;
        } else if own_film(&film).is_some() {
            fs::remove_dir_all(film).map_err(failed)?;
        }
        Ok(all(&data_folder))
    })
}

fn brief_length(project: &Path) -> Option<String> {
    let brief = fs::read_to_string(project.join("brief.json")).ok()?;
    let brief: serde_json::Value = serde_json::from_str(&brief).ok()?;
    brief["duration"].as_str().map(str::to_string)
}

pub(crate) fn fill(core: &Arc<Core>, which: WhichTemplate) -> Answer<TemplateFilled> {
    let core = Arc::clone(core);
    Box::pin(async move {
        let shelf = brand::shelf(&core).await?;
        let shown = Arc::clone(&core.shown);
        let open = core.project.ask(move |_| Ok(shown.project())).await?;
        let filled = core.off_the_loop(move || {
            let templates = all(&shelf.data_folder);
            let template = templates.into_iter().find(|it| it.id == which.id);
            let template = template.filter(|it| it.film.is_none()).ok_or_else(gone)?;
            let values = match &open {
                None => facts::Values::new(),
                Some(open) => {
                    let state = shelf.state();
                    let kit = state.active_kit().map(|kit| {
                        let files = state.files.get(&kit.id);
                        let names = files.into_iter().flat_map(|files| files.keys().cloned());
                        (kit, names.collect())
                    });
                    let length = brief_length(&open.folder);
                    facts::values(&open.folder, &open.project, kit, length.as_deref())
                }
            };
            let (text, missing) = text::fill(&template.body, &values);
            Ok(TemplateFilled { text, missing })
        });
        filled.await
    })
}

pub(crate) fn save_film(core: &Arc<Core>, asked: SaveFilm) -> Answer<Vec<TemplateInfo>> {
    let data_folder = core.data_folder.clone();
    core.with_project(refusals::no_project, move |open| {
        let name = asked.name.trim();
        if name.is_empty() {
            return Err(invalid("Give the template a name."));
        }
        let templates = folder_of(&data_folder);
        let slug = brand::slug(name, "film");
        let numbered = (2..).map(|number| format!("{slug}-{number}"));
        let mut ids = std::iter::once(slug.clone()).chain(numbered);
        let is_free = |id: &String| {
            let brief = templates.join(format!("{id}.md"));
            !is_built_in(id) && !brief.exists() && !templates.join(id).exists()
        };
        let id = ids.find(is_free).unwrap_or(slug);
        film::save(
            &templates.join(id),
            &open.folder,
            &open.project,
            name,
            asked.description.trim(),
        )
        .map_err(failed)?;
        Ok(all(&data_folder))
    })
}

pub(crate) fn use_film(core: &Arc<Core>, asked: UseFilm) -> Answer<ProjectSnapshot> {
    let core = Arc::clone(core);
    Box::pin(async move {
        let opening = core.project.ask(|desk| Ok(desk.opening())).await?;
        let opening = opening.ok_or_else(refusals::no_project)?;
        let (templates, project) = (folder_of(&core.data_folder), opening.folder.clone());
        let kept = core.off_the_loop(move || {
            let is_known = brand::is_id(&asked.id);
            let kept = is_known.then(|| own_film(&templates.join(&asked.id)));
            let mut kept = kept.flatten().ok_or_else(gone)?;
            kept.bring_graphics(&project).map_err(failed)?;
            Ok((kept, asked.places))
        });
        let (kept, places) = kept.await?;
        let edit = core.project.ask(move |desk| {
            let mut refused = None;
            desk.edit_in(&opening, None, |project, _| {
                match kept.plan(project, places) {
                    Ok((ops, summary)) => (ops.iter().map(|op| op.to_value()).collect(), summary),
                    Err(problem) => {
                        refused = Some(invalid(problem));
                        Default::default()
                    }
                }
            })?;
            match refused {
                Some(refused) => Err(refused),
                None => desk.snapshot(),
            }
        });
        edit.await
    })
}
