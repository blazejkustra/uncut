//! Recordings of the Mac that agents ask for, between the service and the window.

use std::collections::HashMap;

use uncut_protocol::agent::{AgentInfo, AgentState, ScreenAsk, ScreenTake};
use uncut_ui::agent::{TakeAsked, TakeMade};

/// What each card asked for. The state only names the card once it was allowed.
#[derive(Default)]
pub struct Screens(HashMap<String, ScreenAsk>);

impl Screens {
    pub fn note(&mut self, agent: &AgentInfo) {
        for card in agent.approval.iter().chain(&agent.approvals) {
            if let Some(asked) = &card.screen {
                self.0.insert(card.id.clone(), asked.clone());
            }
        }
    }

    /// What the window records now.
    pub fn allowed(&self, state: &AgentState) -> Option<TakeAsked> {
        let mut agents = state.agents.iter().flatten();
        let card = agents.find_map(|agent| agent.screen_take.as_ref())?;
        let asked = self.0.get(card)?;
        Some(TakeAsked {
            card: card.clone(),
            source: asked.source.clone(),
            seconds: asked.seconds,
            with_microphone: asked.with_mic,
        })
    }
}

pub fn answer(take: TakeMade) -> ScreenTake {
    let (path, problem) = match take.made {
        Ok(path) => (Some(path.to_string_lossy().into_owned()), None),
        Err(problem) => (None, Some(problem)),
    };
    ScreenTake {
        id: take.card,
        path,
        source: take.source,
        problem,
    }
}
