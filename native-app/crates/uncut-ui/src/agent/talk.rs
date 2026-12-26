//! The chat of one window: which agent it shows and what the next message carries.

use std::collections::HashSet;
use std::sync::Arc;

use gpui::{Context, Window};
use tokio::sync::mpsc;

use super::{Access, Agent, AgentState, Agents, Chip, Effort, Message, Order, Status, Turn};

pub struct Talk {
    agents: Arc<dyn Agents>,
    state: Arc<AgentState>,
    shown: Option<String>,
    pub chips: Vec<Chip>,
    model: Option<String>,
    pub effort: Effort,
    pub access: Access,
    opened: HashSet<String>,
}

impl Talk {
    pub fn new(agents: Arc<dyn Agents>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let (send, mut receive) = mpsc::unbounded_channel();
        agents.watch(Box::new(move |state| {
            send.send(state).ok();
        }));
        cx.spawn_in(window, async move |this, cx| {
            while let Some(mut state) = receive.recv().await {
                while let Ok(newer) = receive.try_recv() {
                    state = newer;
                }
                let taken = this.update(cx, |this, cx| {
                    this.state = state;
                    cx.notify();
                });
                if taken.is_err() {
                    break;
                }
            }
        })
        .detach();
        Self {
            agents,
            state: Arc::default(),
            shown: None,
            chips: Vec::new(),
            model: None,
            effort: Effort::default(),
            access: Access::default(),
            opened: HashSet::new(),
        }
    }

    pub fn agents(&self) -> &Arc<dyn Agents> {
        &self.agents
    }

    pub fn state(&self) -> &Arc<AgentState> {
        &self.state
    }

    /// The one the chat shows.
    pub fn agent(&self) -> Option<&Agent> {
        let all = &self.state.agents;
        let shown = self.shown.as_ref();
        all.iter()
            .find(|agent| Some(&agent.id) == shown)
            .or(all.first())
    }

    /// Its place in the list, which gives it its colour.
    pub fn place(&self) -> usize {
        let id = self.agent().map(|agent| &agent.id);
        let place = self.state.agents.iter().position(|it| Some(&it.id) == id);
        place.unwrap_or(0)
    }

    pub fn show(&mut self, agent: &str, cx: &mut Context<Self>) {
        self.shown = Some(agent.to_string());
        cx.notify();
    }

    /// The chat that shows, oldest turn first.
    pub fn turns(&self) -> Vec<Arc<Turn>> {
        let Some(agent) = self.agent() else {
            return Vec::new();
        };
        let turns = self.state.turns.iter();
        let own = turns.filter(|turn| turn.agent == agent.id && turn.chat == agent.chat);
        own.cloned().collect()
    }

    pub fn is_working(&self) -> bool {
        self.agent()
            .is_some_and(|agent| agent.status != Status::Idle)
    }

    pub fn is_any_waiting(&self) -> bool {
        let mut agents = self.state.agents.iter();
        agents.any(|agent| agent.status == Status::Waiting)
    }

    pub fn model(&self) -> Option<&super::Model> {
        let models = &self.state.models;
        let chosen = models.iter().find(|it| Some(&it.id) == self.model.as_ref());
        chosen.or(models.first())
    }

    pub fn set_model(&mut self, id: &str, cx: &mut Context<Self>) {
        self.model = Some(id.to_string());
        cx.notify();
    }

    pub fn order(&self, order: Order) {
        self.agents.order(order);
    }

    /// An order for the agent that shows.
    pub fn order_agent(&self, order: impl FnOnce(String) -> Order) {
        if let Some(agent) = self.agent() {
            self.order(order(agent.id.clone()));
        }
    }

    /// Whether there was something to send.
    pub fn send(&mut self, text: &str, cx: &mut Context<Self>) -> bool {
        let text = text.trim();
        if (text.is_empty() && self.chips.is_empty()) || self.agent().is_none() {
            return false;
        }
        let message = Message {
            text: text.to_string(),
            chips: std::mem::take(&mut self.chips),
            model: self.model().map(|it| it.id.clone()).unwrap_or_default(),
            effort: self.effort,
            access: self.access,
        };
        self.order_agent(|agent| Order::Send { agent, message });
        cx.notify();
        true
    }

    pub fn add_chip(&mut self, chip: Chip, cx: &mut Context<Self>) {
        if !self.chips.contains(&chip) {
            self.chips.push(chip);
            cx.notify();
        }
    }

    pub fn remove_chip(&mut self, index: usize, cx: &mut Context<Self>) {
        if index < self.chips.len() {
            self.chips.remove(index);
            cx.notify();
        }
    }

    pub fn is_open(&self, id: &str) -> bool {
        self.opened.contains(id)
    }

    /// Opens or folds a log, a step or a list of edits.
    pub fn toggle(&mut self, id: &str, cx: &mut Context<Self>) {
        if !self.opened.remove(id) {
            self.opened.insert(id.to_string());
        }
        cx.notify();
    }
}
