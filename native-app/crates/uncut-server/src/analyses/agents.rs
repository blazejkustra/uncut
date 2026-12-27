//! The tools of the agents that look into media, on the queue that the window sees too.

use std::sync::Arc;
use std::time::Duration;

use serde_json::Value;
use uncut_agent::environment::Variables;
use uncut_agent::hosts::{Analyzer, Edit};
use uncut_analysis::agent_tools::{AgentTools, Asked, Told};
use uncut_protocol::{Answer, Refusal};

use super::Analyses;

/// How long a call waits for the jobs it started.
const PATIENCE: Duration = Duration::from_secs(55);
/// Another wait, in milliseconds.
const PATIENCE_VARIABLE: &str = "UNCUT_ANALYZE_WAIT_MS";

pub(crate) struct ForAgents {
    tools: AgentTools,
}

impl ForAgents {
    pub fn new(analyses: &Arc<Analyses>, variables: &Variables) -> Self {
        let given = variables.text(PATIENCE_VARIABLE);
        let given = given.and_then(|patience| patience.parse().ok());
        let patience = given.map_or(PATIENCE, Duration::from_millis);
        Self {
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

    fn vision(&self, _: Edit, _: String) -> Answer<Value> {
        let why = "Faces and subjects can't be looked for yet.";
        Box::pin(async move { Err(Refusal::new("unavailable", why)) })
    }
}
