//! The tools of the agents that look into media, on the queue that the window sees too.

use std::sync::Arc;
use std::time::Duration;

use serde_json::Value;
use tokio::runtime::Handle;
use uncut_agent::environment::Variables;
use uncut_agent::hosts::{Analyzer, Edit, Heard, Shots};
use uncut_analysis::Target;
use uncut_analysis::agent_tools::{self, AgentTools, Asked, Told};
use uncut_core::clip_box::Size;
use uncut_core::people::SeenInMedia;
use uncut_core::plan::{Sighted, ToSee, people_to_find};
use uncut_model::Id;
use uncut_protocol::{Answer, Refusal};

use super::Analyses;
use crate::copies::{Asking, Copies, FilmAsking};
use crate::{people, vision};

/// How long a call waits for the jobs it started.
const PATIENCE: Duration = Duration::from_secs(55);
/// Another wait, in milliseconds.
const PATIENCE_VARIABLE: &str = "UNCUT_ANALYZE_WAIT_MS";

pub(crate) struct ForAgents {
    runtime: Handle,
    copies: Arc<Copies>,
    tools: AgentTools,
}

impl ForAgents {
    pub fn new(
        analyses: &Arc<Analyses>,
        (runtime, copies): (&Handle, &Arc<Copies>),
        variables: &Variables,
    ) -> Self {
        let given = variables.text(PATIENCE_VARIABLE);
        let given = given.and_then(|patience| patience.parse().ok());
        let patience = given.map_or(PATIENCE, Duration::from_millis);
        Self {
            runtime: runtime.clone(),
            copies: Arc::clone(copies),
            tools: AgentTools::new(analyses.queue.clone(), patience),
        }
    }

    fn ask<Work>(
        &self,
        edit: Edit,
        arguments: Value,
        tool: impl FnOnce(AgentTools, Asked) -> Work,
    ) -> Answer<Value>
    where
        Work: Future<Output = Told> + Send + 'static,
    {
        let asked = Asked {
            folder: edit.folder,
            project: edit.project,
            arguments: match arguments {
                Value::Object(arguments) => arguments,
                _ => Default::default(),
            },
        };
        let told = tool(self.tools.clone(), asked);
        Box::pin(async move { told.await.map_err(|why| Refusal::new("refused", why)) })
    }
}

fn target_of(edit: &Edit, media: &Id) -> Result<Target, Refusal> {
    let found = edit.project.media.iter().find(|other| other.id == *media);
    let gone = || Refusal::new("refused", format!("There's no media \"{media}\"."));
    Ok(Target::of(
        &edit.folder,
        &edit.project,
        found.ok_or_else(gone)?,
    ))
}

impl Analyzer for ForAgents {
    fn analyze(&self, edit: Edit, arguments: Value) -> Answer<Value> {
        self.ask(edit, arguments, |tools, asked| async move {
            tools.media_analyze(asked).await
        })
    }

    fn rank(&self, edit: Edit, arguments: Value) -> Answer<Value> {
        self.ask(edit, arguments, |tools, asked| async move {
            tools.media_rank(asked).await
        })
    }

    fn beat_grid(&self, edit: Edit, arguments: Value) -> Answer<Value> {
        self.ask(edit, arguments, |tools, asked| async move {
            tools.beat_grid(asked).await
        })
    }

    fn transcript(&self, edit: Edit, arguments: Value) -> Answer<Value> {
        self.ask(edit, arguments, |tools, asked| async move {
            tools.transcript_read(asked).await
        })
    }

    fn speech(&self, edit: Edit, media: Id) -> Answer<Heard> {
        let tools = self.tools.clone();
        Box::pin(async move {
            let heard = tools.speech(target_of(&edit, &media)?).await;
            let heard = heard.map_err(|why| Refusal::new("refused", why))?;
            Ok(match heard {
                agent_tools::Heard::Speech(speech) => Heard::Speech(speech),
                agent_tools::Heard::Nothing { has_sound } => Heard::Nothing { has_sound },
                agent_tools::Heard::NotYet { state, waited } => Heard::NotYet { state, waited },
                agent_tools::Heard::Failed(why) => Heard::Failed(why),
            })
        })
    }

    fn shots(&self, edit: Edit, media: Id) -> Answer<Shots> {
        let tools = self.tools.clone();
        Box::pin(async move {
            let found = tools.shots(target_of(&edit, &media)?).await;
            let found = found.map_err(|why| Refusal::new("refused", why))?;
            Ok(match found {
                agent_tools::Shots::Found(shots) => Shots::Found(shots),
                agent_tools::Shots::NoPicture => Shots::NoPicture,
                agent_tools::Shots::NotYet { state, waited } => Shots::NotYet { state, waited },
                agent_tools::Shots::Failed(why) => Shots::Failed(why),
            })
        })
    }

    fn measure_ducking(&self, edit: Edit) -> Answer<Option<String>> {
        let tools = self.tools.clone();
        Box::pin(async move {
            let measured = tools.measure_ducking(edit.folder, edit.project).await;
            measured.map_err(|why| Refusal::new("refused", why))
        })
    }

    fn see(&self, edit: Edit, to_see: ToSee) -> Answer<Sighted> {
        let (runtime, copies) = (self.runtime.clone(), Arc::clone(&self.copies));
        let asking = Asking {
            folder: edit.folder,
            project: edit.project,
            to_see,
            item: None,
            target: None,
        };
        Box::pin(async move {
            let seen = vision::see(&runtime, &copies, asking).await;
            seen.map_err(people::refusal_of)
        })
    }

    fn people(&self, edit: Edit, before: Size) -> Answer<SeenInMedia> {
        let (runtime, copies) = (self.runtime.clone(), Arc::clone(&self.copies));
        let footage = people_to_find(&edit.project, before);
        let asking = FilmAsking {
            folder: edit.folder,
            project: edit.project,
            footage,
        };
        Box::pin(async move {
            if asking.footage.is_empty() {
                return Ok(SeenInMedia::new());
            }
            let seen = people::see_for_agent(&runtime, &copies, asking).await;
            seen.map_err(people::refusal_of)
        })
    }
}
