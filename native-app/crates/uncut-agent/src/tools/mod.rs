//! Uncut's own tools, which the agents call over MCP. A tool reads the project as it is at the
//! call and never waits for the interface.

mod analyses;
mod answer;
mod ask;
mod credits;
mod edit;
mod gate;
mod outline;
mod plan;
mod project;
mod show;

use std::pin::Pin;
use std::sync::LazyLock;

use serde_json::{Map, Value};

pub use answer::{ToolAnswer, ToolPart};
pub(crate) use edit::{EditAsked, Edited, Editor};
pub(crate) use gate::{Gate, gate};
pub use show::Shown;

use crate::hosts::ProjectView;
use crate::team::ToolCaller;

/// The arguments of a call.
pub type Arguments = Map<String, Value>;
pub type Answering = Pin<Box<dyn Future<Output = ToolAnswer> + Send>>;

/// One call by the agent of a running turn.
pub struct Call {
    pub arguments: Arguments,
    /// The project as it was when the call came.
    pub view: ProjectView,
    pub caller: ToolCaller,
}

/// A tool that works. The others of the list below aren't offered yet.
struct Tool {
    name: &'static str,
    run: fn(Call) -> Answering,
}

const TOOLS: [Tool; 9] = [
    Tool {
        name: "project_read",
        run: |call| Box::pin(project::read(call)),
    },
    Tool {
        name: "timeline_edit",
        run: |call| Box::pin(edit::edit(call)),
    },
    Tool {
        name: "ui_show",
        run: |call| Box::pin(show::show(call)),
    },
    Tool {
        name: "ask_user",
        run: |call| Box::pin(ask::ask(call)),
    },
    Tool {
        name: "plan_read",
        run: |call| Box::pin(plan::read(call)),
    },
    Tool {
        name: "media_analyze",
        run: |call| Box::pin(analyses::analyze(call)),
    },
    Tool {
        name: "media_rank",
        run: |call| Box::pin(analyses::rank(call)),
    },
    Tool {
        name: "beat_grid",
        run: |call| Box::pin(analyses::beat_grid(call)),
    },
    Tool {
        name: "transcript_read",
        run: |call| Box::pin(analyses::read_transcript(call)),
    },
];

/// Every tool of Uncut as the agents are told of it: name, description and schema.
static DESCRIBED: LazyLock<Vec<Value>> = LazyLock::new(|| {
    let described = serde_json::from_str(include_str!("../../assets/tools.json"));
    described.unwrap_or_else(|error| panic!("assets/tools.json: {error}"))
});

/// The tools an agent may call, as `tools/list` answers.
pub fn listed() -> Vec<Value> {
    let is_ready = |tool: &&Value| TOOLS.iter().any(|ready| tool["name"] == ready.name);
    DESCRIBED.iter().filter(is_ready).cloned().collect()
}

/// Whether Uncut has a tool with this name, ready or not.
pub fn is_known(name: &str) -> bool {
    DESCRIBED.iter().any(|tool| tool["name"] == name)
}

pub(crate) async fn run(name: &str, call: Call) -> ToolAnswer {
    match TOOLS.iter().find(|tool| tool.name == name) {
        Some(tool) => (tool.run)(call).await,
        None => ToolAnswer::refused(format!("Unknown tool {name}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_ready_tool_is_described() {
        let listed = listed();
        assert_eq!(listed.len(), TOOLS.len());
        assert!(listed.iter().all(|tool| tool["inputSchema"].is_object()));
        assert!(is_known("render_frames") && !is_known("Bash"));
    }
}
