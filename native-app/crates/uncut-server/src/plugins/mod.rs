//! What plugins need of the service, and the methods that also need the open project.

mod checker;
mod component;
mod programs;

use std::path::Path;
use std::sync::Arc;

use uncut_checks::{PluginAnswer, PluginRule, RuleSpec, Severity, plugin_findings};
use uncut_model::{JsonField, Modules};
use uncut_plugins::{Called, Places, PluginError, PluginReason, Plugins, Reserved, Rule, Start};
use uncut_protocol::{AddedComponent, Answer, PluginChecks, PluginContributions, Refusal};

use crate::refusals;
use crate::service::Core;

pub use checker::run_as_plugin_check;
pub(crate) use programs::Programs;

pub(crate) fn start(
    data_folder: &Path,
    places: Places,
    modules: &Modules,
    programs: &Arc<Programs>,
    skills_off: Vec<String>,
) -> Arc<Plugins> {
    let programs = Arc::clone(programs);
    Arc::new(Plugins::new(Start {
        data_folder: data_folder.to_path_buf(),
        places,
        reserved: reserved(modules),
        variables: Arc::new(move || {
            let programs = Arc::clone(&programs);
            Box::pin(async move { programs.variables_of_plugins().await })
        }),
        skills_off,
    }))
}

fn reserved(modules: &Modules) -> Reserved {
    Reserved {
        modules: modules.iter().map(|module| module.id.clone()).collect(),
        is_tool: Some(uncut_agent::tools::is_known),
    }
}

/// Asks the plugins without holding up the thread that answers.
pub(crate) fn ask<T, F>(
    core: &Arc<Core>,
    work: impl FnOnce(Arc<Plugins>) -> F + Send + 'static,
) -> Answer<T>
where
    T: Send + 'static,
    F: Future<Output = Result<T, PluginError>> + Send + 'static,
{
    let working = core.runtime.spawn(work(Arc::clone(&core.plugins)));
    Box::pin(async move {
        let done = working.await.map_err(|_| refusals::closing())?;
        done.map_err(refusals::of_plugin)
    })
}

pub(crate) async fn contributions(
    plugins: Arc<Plugins>,
) -> Result<PluginContributions, PluginError> {
    plugins.refresh().await;
    Ok(plugins.contributions().await.shown())
}

/// What the plugins' own programs find in the open project. Nothing without one.
pub(crate) fn check(core: &Arc<Core>) -> Answer<PluginChecks> {
    let (core, open) = (Arc::clone(core), open_project(core));
    Box::pin(async move {
        let Some(open) = open.await? else {
            return Ok(PluginChecks::default());
        };
        let project = open.project.to_value();
        let answers = core.plugins.ask_checkers(&project, &open.folder).await;
        let mut all = PluginChecks::default();
        for answer in answers {
            let found = findings(answer);
            all.checks.extend(found.checks);
            all.notes.extend(found.notes);
        }
        Ok(all)
    })
}

fn open_project(core: &Arc<Core>) -> Answer<Option<crate::service::ShownProject>> {
    let shown = Arc::clone(&core.shown);
    core.project.ask(move |_| Ok(shown.project()))
}

fn findings(answer: Called) -> PluginChecks {
    let rules = answer.plugin.contributions.rules.iter();
    let rules = rules.filter(|rule| rule.is_of_program()).map(own_rule);
    let result = &answer.result;
    let answered = PluginAnswer {
        is_error: result.is_error,
        text: result.first_text().to_string(),
        structured: result.structured.clone(),
    };
    let found = plugin_findings(answer.plugin.name(), &rules.collect::<Vec<_>>(), &answered);
    PluginChecks {
        checks: found.checks.iter().map(|check| check.to_value()).collect(),
        notes: found.notes,
    }
}

fn own_rule(rule: &Rule) -> PluginRule {
    PluginRule {
        id: rule.id.clone(),
        title: rule.title.clone(),
        description: rule.description.clone(),
        severity: Severity::parse(&rule.severity).unwrap_or(Severity::Warn),
        hint: rule.hint.clone(),
        plugin: rule.plugin_name.clone(),
        spec: RuleSpec::Process,
    }
}

/// Copies the scene script of a component into the open project, for a graphic item.
pub(crate) fn add_component(core: &Arc<Core>, id: String) -> Answer<AddedComponent> {
    let (core, open) = (Arc::clone(core), open_project(core));
    Box::pin(async move {
        let refuse = |reason, message: String| -> Refusal {
            refusals::of_plugin(PluginError::new(reason, message))
        };
        let components = core.plugins.contributions().await.components;
        let mut components = components.into_iter();
        let component = components.find(|component| component.shown.id == id);
        let component = component.ok_or_else(|| {
            let message = format!("There's no component {id} from an allowed plugin.");
            refuse(PluginReason::UnknownPlugin, message)
        })?;
        let open = open.await?;
        let open = open.ok_or_else(|| refuse(PluginReason::Io, "Open a project first.".into()))?;
        let copy = core.off_the_loop(move || {
            let name = component.shown.name;
            let src = component::copy(&open.folder, &id, &component.scene);
            let src = src.map_err(|problem| {
                let message = format!("Couldn't copy {name} into the project: {problem}");
                refuse(PluginReason::Io, message)
            })?;
            Ok(AddedComponent {
                src,
                name,
                props: component.shown.defaults,
            })
        });
        copy.await
    })
}
