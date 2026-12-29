//! What a project may be made with: brand kits, the user's own skills and those of plugins, and the
//! skills of the user's Claude Code.

mod import;
mod shape;
mod shelf;
mod site;
mod typefaces;
pub(crate) mod used;

use std::path::PathBuf;
use std::sync::Arc;

use tokio::runtime::Handle;
use uncut_checks::BrandPalette;
use uncut_media::trouble;
use uncut_protocol::{
    AddBrandFile, Answer, BrandActive, BrandFileAdded, BrandImported, BrandState, ClaudeCodeSkill,
    ImportBrand, Refusal, SaveKit, SaveSkill, TrustSkills, WhichBrand,
};

use crate::refusals;
use crate::service::Core;
use import::{Imported, KitAt};
pub(crate) use shape::is_id;
pub(crate) use shelf::Shelf;
pub(crate) use uncut_compat::text::slug;

const CHANGED: &str = "This project's skills changed. Look at them again.";

fn refused(problem: impl Into<String>) -> Refusal {
    refusals::of_brand("failed", problem)
}

fn no_project() -> Refusal {
    refusals::of_brand("no-project", "Open a project to choose its kit.")
}

/// Kits and skills as the open project sees them.
pub(crate) async fn shelf(core: &Arc<Core>) -> Result<Shelf, Refusal> {
    let shown = Arc::clone(&core.shown);
    let project = core.project.ask(move |_| Ok(shown.folder())).await?;
    Ok(Shelf {
        data_folder: core.data_folder.clone(),
        project,
        plugin_skills: core.plugins.skills().await,
    })
}

/// The colours a project's own should be close to.
pub(crate) async fn palette(core: &Arc<Core>) -> Result<Option<BrandPalette>, Refusal> {
    let shelf = shelf(core).await?;
    let read = core.off_the_loop(move || {
        let state = shelf.state();
        Ok(state.active_kit().map(|kit| BrandPalette {
            kit: kit.name.clone(),
            colours: kit.colors.iter().map(|colour| colour.hex.clone()).collect(),
        }))
    });
    read.await
}

/// The ids of the skills that the open project uses.
pub(crate) async fn active_skills(core: &Arc<Core>) -> Result<Vec<String>, Refusal> {
    let shelf = shelf(core).await?;
    let read = core.off_the_loop(move || Ok(shelf.state().active.skills));
    read.await
}

async fn state(core: &Arc<Core>, shelf: Shelf) -> Result<BrandState, Refusal> {
    let project = shelf.project.clone();
    let read = core.off_the_loop(move || {
        let state = shelf.state();
        shelf.bring_to_project(&state);
        Ok(state)
    });
    let mut state = read.await?;
    let (skills, asked) = core.agents.agents.claude_skills(project.as_deref()).await;
    let skills = skills.into_iter().map(|skill| ClaudeCodeSkill {
        id: skill.id,
        plugin: skill.plugin,
        name: skill.name,
        description: skill.description,
    });
    state.claude_skills = skills.collect();
    state.project_skills_ask = asked;
    Ok(state)
}

/// Works on the service's own threads: whoever waits for it needn't have a runtime.
fn answer<T: Send + 'static>(
    runtime: Handle,
    work: impl Future<Output = Result<T, Refusal>> + Send + 'static,
) -> Answer<T> {
    let working = runtime.spawn(work);
    Box::pin(async move { working.await.map_err(|_| refusals::closing())? })
}

pub(crate) fn get(core: &Arc<Core>) -> Answer<BrandState> {
    let core = Arc::clone(core);
    answer(core.runtime.clone(), async move {
        let shelf = shelf(&core).await?;
        state(&core, shelf).await
    })
}

/// Changes something on the shelf and answers with all of it.
fn change<T: Send + 'static>(
    core: &Arc<Core>,
    work: impl FnOnce(&Shelf) -> Result<T, String> + Send + 'static,
) -> Answer<(T, BrandState)> {
    let core = Arc::clone(core);
    answer(core.runtime.clone(), async move {
        let shelf = shelf(&core).await?;
        let changed = core.off_the_loop(move || {
            let done = work(&shelf).map_err(refused)?;
            Ok((done, shelf))
        });
        let (done, shelf) = changed.await?;
        Ok((done, state(&core, shelf).await?))
    })
}

fn then_state<T: Send + 'static>(changed: Answer<(T, BrandState)>) -> Answer<BrandState> {
    Box::pin(async move { Ok(changed.await?.1) })
}

pub(crate) fn save_kit(core: &Arc<Core>, asked: SaveKit) -> Answer<BrandState> {
    then_state(change(core, move |shelf| shelf.save_kit(&asked.kit)))
}

pub(crate) fn delete_kit(core: &Arc<Core>, which: WhichBrand) -> Answer<BrandState> {
    then_state(change(core, move |shelf| {
        shelf.delete_kit(&which.id, which.scope)
    }))
}

pub(crate) fn save_skill(core: &Arc<Core>, asked: SaveSkill) -> Answer<BrandState> {
    then_state(change(core, move |shelf| shelf.save_skill(&asked.skill)))
}

pub(crate) fn delete_skill(core: &Arc<Core>, which: WhichBrand) -> Answer<BrandState> {
    then_state(change(core, move |shelf| {
        shelf.delete_skill(&which.id, which.scope)
    }))
}

pub(crate) fn set_active(core: &Arc<Core>, active: BrandActive) -> Answer<BrandState> {
    let core = Arc::clone(core);
    answer(core.runtime.clone(), async move {
        let shown = Arc::clone(&core.shown);
        let open = core.project.ask(move |_| Ok(shown.folder())).await?;
        open.ok_or_else(no_project)?;
        then_state(change(&core, move |shelf| shelf.choose(&active))).await
    })
}

pub(crate) fn trust_project_skills(core: &Arc<Core>, asked: TrustSkills) -> Answer<BrandState> {
    let core = Arc::clone(core);
    answer(core.runtime.clone(), async move {
        let shelf = shelf(&core).await?;
        let project = shelf.project.clone().ok_or_else(no_project)?;
        let agents = &core.agents.agents;
        let kept = agents.answer_project_skills(&project, &asked.key, asked.load);
        let is_kept = kept.await.map_err(|_| refused(trouble::STOPPED))?;
        if !is_kept {
            return Err(refused(CHANGED));
        }
        state(&core, shelf).await
    })
}

pub(crate) fn add_file(core: &Arc<Core>, asked: AddBrandFile) -> Answer<BrandFileAdded> {
    let AddBrandFile { kit, scope, path } = asked;
    let added = change(core, move |shelf| {
        shelf.add_file(&kit, scope, &expanded(&path))
    });
    answer(core.runtime.clone(), async move {
        let (name, state) = added.await?;
        Ok(BrandFileAdded { name, state })
    })
}

pub(crate) fn import(core: &Arc<Core>, asked: ImportBrand) -> Answer<BrandImported> {
    let core = Arc::clone(core);
    answer(core.runtime.clone(), async move {
        let shelf = shelf(&core).await?;
        let (imported, shelf) = bring(&core, shelf, asked).await?;
        let state = state(&core, shelf).await?;
        Ok(BrandImported {
            files: imported.files,
            page: imported.page,
            state,
        })
    })
}

async fn bring(
    core: &Arc<Core>,
    shelf: Shelf,
    asked: ImportBrand,
) -> Result<(Imported, Shelf), Refusal> {
    let ImportBrand { kit, scope, source } = asked;
    let source = source.trim().to_string();
    if source.is_empty() {
        return Err(refused("Give a file, a folder or a web address."));
    }
    if let Some(address) = address_of(&source) {
        let into = KitAt {
            shelf: &shelf,
            kit: &kit,
            scope,
        };
        let imported = into.take_from_web(core.sounds.web(), &address).await;
        return Ok((imported.map_err(refused)?, shelf));
    }
    let path = expanded(&source);
    if !path.is_absolute() {
        return Err(refused(format!(
            "\"{source}\" isn't a full path or a web address. Give one like ~/Downloads/logo.svg or https://example.com."
        )));
    }
    let read = core.off_the_loop(move || {
        let into = KitAt {
            shelf: &shelf,
            kit: &kit,
            scope,
        };
        let files = into.take_from_disk(&path).map_err(refused)?;
        let page = import::colours_of(&path);
        Ok((Imported { files, page }, shelf))
    });
    read.await
}

/// People leave out `https://`.
fn address_of(source: &str) -> Option<String> {
    if source.contains("://") {
        return Some(source.to_string());
    }
    let is_path = source.starts_with(['/', '~', '.', '$']);
    let host = source.split('/').next().unwrap_or_default();
    let is_host = host.contains('.') && !host.contains(char::is_whitespace);
    (!is_path && is_host).then(|| format!("https://{source}"))
}

fn expanded(path: &str) -> PathBuf {
    let inside = ["~/", "$HOME/"]
        .iter()
        .find_map(|start| path.strip_prefix(start));
    match (inside, std::env::home_dir()) {
        (Some(inside), Some(home)) => home.join(inside),
        _ => PathBuf::from(path),
    }
}
