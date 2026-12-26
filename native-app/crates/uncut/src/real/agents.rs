use std::sync::Arc;

use uncut_model::Project;
use uncut_ui::agent::{Agent, AgentState, Agents, Order, Trouble};

/// The chat of a build without the agents.
pub struct NotYet;

const WHY: &str = "The agent isn't in this build yet.";

impl Agents for NotYet {
    fn watch(&self, tell: Box<dyn Fn(Arc<AgentState>) + Send + Sync>) {
        let agent = Agent {
            id: "claude".to_string(),
            name: "Claude Code".to_string(),
            trouble: Some(Trouble {
                text: WHY.to_string(),
                help: None,
            }),
            ..Agent::default()
        };
        tell(Arc::new(AgentState {
            agents: vec![agent],
            ..AgentState::default()
        }));
    }

    fn order(&self, _: Order) {}

    fn before(&self, _: &str) -> Option<Arc<Project>> {
        None
    }
}
