//! The chat of one window: which agent it shows and what the next message carries.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use gpui::{AppContext as _, Context, EventEmitter, Window};
use tokio::sync::mpsc;

use super::{
    Access, Agent, AgentState, Agents, Chip, EditedBeat, Effort, Focus, Manner, Message, News,
    Order, Place, Status, Strip, Turn, TurnStatus, strip,
};
use crate::preferences::{AgentChoice, prefer, preferences};
use crate::setup::machine;

pub struct Talk {
    agents: Arc<dyn Agents>,
    state: Arc<AgentState>,
    shown: Option<String>,
    /// Agents that finished while another one was shown.
    unread: HashSet<String>,
    /// The user asked for one more, which shows as soon as it is there.
    awaits_agent: bool,
    pub chips: Vec<Chip>,
    /// There are words in the message field.
    pub is_writing: bool,
    /// A box drawn on the picture goes to the message.
    pub points_at_picture: bool,
    /// The timeline scrolls along with what the agents do.
    pub follows: bool,
    model: Option<String>,
    effort: Effort,
    access: Access,
    opened: HashSet<String>,
    /// Why the last order wasn't done.
    refused: Option<String>,
    first: Option<First>,
    films: HashMap<(String, usize), Film>,
    /// The request, and its shots as the user has them now.
    plan_edit: Option<(String, Vec<EditedBeat>)>,
}

enum Film {
    Asked,
    Missing,
    Here(Arc<(Strip, Strip)>),
}

/// The words a project began with, until its agent is there.
struct First {
    project: String,
    text: String,
    /// The footage they are about is still being read.
    waits: bool,
}

/// A message that wasn't taken comes back to be sent again.
pub struct Returned(pub Message);

impl EventEmitter<Returned> for Talk {}

impl Talk {
    pub fn new(agents: Arc<dyn Agents>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let (send, mut receive) = mpsc::unbounded_channel();
        let mut plugins = Vec::new();
        cx.observe(&machine(cx), move |this, machine, cx| {
            let now = &machine.read(cx).state().plugins;
            if *now != plugins {
                plugins.clone_from(now);
                this.order(Order::ReadSkills);
            }
        })
        .detach();
        agents.watch(Box::new(move |news| {
            send.send(news).ok();
        }));
        cx.spawn_in(window, async move |this, cx| {
            while let Some(first) = receive.recv().await {
                let mut all = vec![first];
                while let Ok(newer) = receive.try_recv() {
                    all.push(newer);
                }
                let taken = this.update(cx, |this, cx| {
                    for news in all {
                        this.take(news, cx);
                    }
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
            unread: HashSet::new(),
            awaits_agent: false,
            chips: Vec::new(),
            is_writing: false,
            points_at_picture: false,
            follows: false,
            model: None,
            effort: Effort::default(),
            access: Access::default(),
            opened: HashSet::new(),
            refused: None,
            first: None,
            films: HashMap::new(),
            plan_edit: None,
        }
    }

    fn take(&mut self, news: News, cx: &mut Context<Self>) {
        match news {
            News::State(state) => {
                let is_other = state.project != self.state.project;
                self.look_for_new(&state);
                self.note_finished(&state);
                self.state = state;
                self.read_shown();
                if is_other {
                    self.start_over(cx);
                }
                self.try_first(cx);
            }
            News::Refused { why, message } => {
                self.refused = Some(why);
                if let Some(message) = message {
                    cx.emit(Returned(message));
                }
            }
        }
    }

    fn look_for_new(&mut self, state: &AgentState) {
        if !self.awaits_agent {
            return;
        }
        let is_new = |agent: &&Agent| self.state.agents.iter().all(|it| it.id != agent.id);
        if let Some(new) = state.agents.iter().rev().find(is_new) {
            self.shown = Some(new.id.clone());
            self.awaits_agent = false;
        }
    }

    fn note_finished(&mut self, next: &AgentState) {
        let works = |id: &str, state: &AgentState| {
            let mut agents = state.agents.iter();
            agents.any(|it| it.id == id && it.status != Status::Idle)
        };
        self.unread.retain(|id| !works(id, next));
        let ids = next.agents.iter().map(|it| &it.id);
        let finished = ids.filter(|id| works(id, &self.state) && !works(id, next));
        self.unread.extend(finished.cloned());
    }

    fn read_shown(&mut self) {
        if let Some(id) = self.agent().map(|it| it.id.clone()) {
            self.unread.remove(&id);
        }
    }

    pub fn is_unread(&self, agent: &str) -> bool {
        self.unread.contains(agent)
    }

    pub fn order_new_agent(&mut self, name: Option<String>, focus: Focus) {
        self.awaits_agent = true;
        self.order(Order::NewAgent { name, focus });
    }

    /// Another project is open. It has its own choices.
    fn start_over(&mut self, cx: &mut Context<Self>) {
        self.shown = None;
        self.unread.clear();
        self.awaits_agent = false;
        self.refused = None;
        self.chips.clear();
        self.opened.clear();
        self.films.clear();
        let project = self.state.project.as_ref();
        self.first.take_if(|first| Some(&first.project) != project);
        self.read_choices(cx);
    }

    fn read_choices(&mut self, cx: &Context<Self>) {
        let kept = preferences(cx).agent_choices.iter();
        let mut kept = kept.filter(|it| Some(&it.project) == self.state.project.as_ref());
        let kept = kept.next().cloned().unwrap_or_default();
        self.model = kept.model;
        self.effort = kept.effort;
        self.access = kept.access;
    }

    /// How the agent works on the next message.
    pub fn choice(&self) -> AgentChoice {
        AgentChoice {
            project: self.state.project.clone().unwrap_or_default(),
            model: self.model.clone(),
            effort: self.effort,
            access: self.access,
        }
    }

    fn keep_choices(&self, cx: &mut Context<Self>) {
        if self.state.project.is_some() {
            let choice = self.choice();
            prefer(cx, |preferences| preferences.keep_agent_choice(choice));
        }
    }

    /// The words that a new project was made with. They go out once its agent is there, and after
    /// `send_first` when they wait for footage.
    pub fn begin(
        &mut self,
        text: String,
        choice: AgentChoice,
        waits: bool,
        cx: &mut Context<Self>,
    ) {
        let project = choice.project.clone();
        prefer(cx, |preferences| preferences.keep_agent_choice(choice));
        if self.state.project.as_ref() == Some(&project) {
            self.read_choices(cx);
        }
        self.first = (!text.trim().is_empty()).then_some(First {
            project,
            text,
            waits,
        });
        self.try_first(cx);
        cx.notify();
    }

    pub fn send_first(&mut self, cx: &mut Context<Self>) {
        if let Some(first) = &mut self.first {
            first.waits = false;
        }
        self.try_first(cx);
        cx.notify();
    }

    fn try_first(&mut self, cx: &mut Context<Self>) {
        let project = self.state.project.clone();
        let is_here = |first: &mut First| !first.waits && project.as_ref() == Some(&first.project);
        if self.agent().is_some()
            && let Some(first) = self.first.take_if(is_here)
        {
            self.send(&first.text, Place::default(), cx);
        }
    }

    /// The words that wait for the footage.
    pub fn first(&self) -> Option<&String> {
        self.first.as_ref().map(|first| &first.text)
    }

    pub fn take_first(&mut self, cx: &mut Context<Self>) -> Option<String> {
        cx.notify();
        self.first.take().map(|first| first.text)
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

    pub fn refused(&self) -> Option<&String> {
        self.refused.as_ref()
    }

    pub fn forget_refusal(&mut self, cx: &mut Context<Self>) {
        self.refused = None;
        cx.notify();
    }

    pub fn show(&mut self, agent: &str, cx: &mut Context<Self>) {
        self.shown = Some(agent.to_string());
        self.read_shown();
        cx.notify();
    }

    /// Shows the turn that an agent does now, also when an older chat of it was open.
    pub fn show_work(&mut self, agent: &str, cx: &mut Context<Self>) {
        self.show(agent, cx);
        let mut turns = self.state.turns.iter().rev();
        let turn = turns.find(|turn| turn.agent == agent && turn.status == TurnStatus::Running);
        let chat = turn.map(|turn| turn.chat.clone());
        let shown = self.agent().map(|agent| &agent.chat);
        if let Some(chat) = chat.filter(|chat| Some(chat) != shown) {
            let agent = agent.to_string();
            self.order(Order::ShowChat { agent, chat });
        }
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
        self.keep_choices(cx);
        cx.notify();
    }

    pub fn effort(&self) -> Effort {
        self.effort
    }

    pub fn set_effort(&mut self, effort: Effort, cx: &mut Context<Self>) {
        self.effort = effort;
        self.keep_choices(cx);
        cx.notify();
    }

    pub fn access(&self) -> Access {
        self.access
    }

    pub fn set_access(&mut self, access: Access, cx: &mut Context<Self>) {
        self.access = access;
        self.keep_choices(cx);
        cx.notify();
    }

    pub fn set_plan_edit(
        &mut self,
        edit: Option<(String, Vec<EditedBeat>)>,
        cx: &mut Context<Self>,
    ) {
        if self.plan_edit != edit {
            self.plan_edit = edit;
            cx.notify();
        }
    }

    /// The shots of a storyboard request, once the user changed them.
    pub fn plan_edit(&self, request: &str) -> Option<&Vec<EditedBeat>> {
        let edit = self.plan_edit.as_ref();
        edit.filter(|(id, _)| id == request).map(|(_, beats)| beats)
    }

    pub fn order(&self, order: Order) {
        self.agents.order(order);
    }

    /// The film before and after a turn. It is worked out when it is first asked for.
    pub fn film(&mut self, turn: &Turn, cx: &mut Context<Self>) -> Option<Arc<(Strip, Strip)>> {
        let edits = turn.change.as_ref()?.edits.len();
        let key = (turn.id.clone(), edits);
        match self.films.get(&key) {
            Some(Film::Here(film)) => return Some(film.clone()),
            Some(_) => return None,
            None => {}
        }
        self.films.insert(key.clone(), Film::Asked);
        let agents = self.agents.clone();
        let asked = key.0.clone();
        let film = cx.background_spawn(async move {
            let (before, after) = (agents.before(&asked)?, agents.after(&asked)?);
            Some((strip(&before, None), strip(&after, Some(&before))))
        });
        cx.spawn(async move |this, cx| {
            let film = film.await;
            this.update(cx, |this, cx| {
                let film = film.map_or(Film::Missing, |film| Film::Here(Arc::new(film)));
                this.films.insert(key, film);
                cx.notify();
            })
            .ok();
        })
        .detach();
        None
    }

    /// An order for the agent that shows.
    pub fn order_agent(&self, order: impl FnOnce(String) -> Order) {
        if let Some(agent) = self.agent() {
            self.order(order(agent.id.clone()));
        }
    }

    pub fn send_queued(&self) {
        let manner = Manner {
            model: self.model_id(),
            effort: self.effort,
            access: self.access,
        };
        self.order_agent(|agent| Order::SendQueued { agent, manner });
    }

    fn model_id(&self) -> String {
        self.model().map(|it| it.id.clone()).unwrap_or_default()
    }

    /// Whether there was something to send.
    pub fn send(&mut self, text: &str, place: Place, cx: &mut Context<Self>) -> bool {
        let text = text.trim();
        if (text.is_empty() && self.chips.is_empty()) || self.agent().is_none() {
            return false;
        }
        let message = Message {
            text: text.to_string(),
            chips: std::mem::take(&mut self.chips),
            model: self.model_id(),
            effort: self.effort,
            access: self.access,
            place,
        };
        self.refused = None;
        self.order_agent(|agent| Order::Send { agent, message });
        cx.notify();
        true
    }

    /// Sends something else than what is being written, which stays.
    pub fn send_with(
        &mut self,
        text: &str,
        chips: Vec<Chip>,
        place: Place,
        cx: &mut Context<Self>,
    ) -> bool {
        let written = std::mem::replace(&mut self.chips, chips);
        let is_sent = self.send(text, place, cx);
        self.chips = written;
        is_sent
    }

    /// Sends the message of the last turn once more.
    pub fn send_again(&mut self, place: Place, cx: &mut Context<Self>) {
        if let Some(turn) = self.turns().pop() {
            self.send_with(&turn.prompt, turn.chips.clone(), place, cx);
        }
    }

    pub fn add_chip(&mut self, chip: Chip, cx: &mut Context<Self>) {
        if !self.chips.contains(&chip) {
            self.chips.push(chip);
            cx.notify();
        }
    }

    pub fn point_at_picture(&mut self, on: bool, cx: &mut Context<Self>) {
        self.points_at_picture = on;
        cx.notify();
    }

    pub fn follow(&mut self, on: bool, cx: &mut Context<Self>) {
        self.follows = on;
        cx.notify();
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

    pub fn open(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.opened.insert(id.to_string()) {
            cx.notify();
        }
    }

    /// Opens or folds a log, a step or a list of edits.
    pub fn toggle(&mut self, id: &str, cx: &mut Context<Self>) {
        if !self.opened.remove(id) {
            self.opened.insert(id.to_string());
        }
        cx.notify();
    }
}
