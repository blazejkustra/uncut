//! An agent that plays its part from a script, so that the chat can be built and tested before the
//! real one joins. Its edits are real edits of the mock's project.

mod acting;
mod scenes;

use std::sync::{Arc, Mutex, PoisonError};

use uncut_core::Timeline;
use uncut_model::{Op, Project};
use uncut_ui::agent::{
    Agent, AgentState, Agents, Block, ChatInfo, Model, Order, Piece, ProjectChange, Provider,
    Reply, Skill, Status, Strip, Turn, TurnEdit, TurnStatus, UndoState,
};

use super::client::Memory;

pub use scenes::Scene;

type Tell = Arc<dyn Fn(Arc<AgentState>) + Send + Sync>;

/// Clones share one stage.
#[derive(Clone)]
pub struct Actors {
    stage: Arc<Mutex<Stage>>,
    memory: Memory,
}

struct Stage {
    state: AgentState,
    tell: Option<Tell>,
    /// What each turn that edited left behind, oldest first.
    marks: Vec<Mark>,
    /// A performance stops when its number is no longer this one.
    playing: u64,
    count: usize,
    scene: Scene,
    /// The project it is about.
    dir: Option<String>,
}

struct Mark {
    turn: String,
    before: Arc<Project>,
    /// The project's revision after it.
    revision: u64,
}

fn models() -> Vec<Model> {
    let model = |id: &str, name: &str, detail: &str, provider| Model {
        id: id.to_string(),
        name: name.to_string(),
        detail: detail.to_string(),
        provider,
    };
    vec![
        model(
            "claude-opus-5-6",
            "Opus 5.6",
            "Most capable",
            Provider::Claude,
        ),
        model(
            "claude-sonnet-5-6",
            "Sonnet 5.6",
            "Fast and capable",
            Provider::Claude,
        ),
        model(
            "claude-fable-5-2",
            "Fable 5.2",
            "Creative",
            Provider::Claude,
        ),
        model("claude-haiku-5-5", "Haiku 5.5", "Fastest", Provider::Claude),
        model(
            "gpt-6.1-sol",
            "GPT-6.1 Sol",
            "Everyday work",
            Provider::Codex,
        ),
        model(
            "gpt-6-astra",
            "GPT-6 Astra",
            "Most capable",
            Provider::Codex,
        ),
    ]
}

fn skills() -> Vec<Skill> {
    let skill = |name: &str, detail: &str| Skill {
        name: name.to_string(),
        detail: detail.to_string(),
    };
    vec![
        skill("Launch film", "A product film with real screens"),
        skill("Tighten the talk", "Cuts pauses and filler words"),
        skill("Captions", "Word by word, in the brand's look"),
        skill("Vertical cut", "Reframes the film for phones"),
    ]
}

fn new_agent(number: usize) -> Agent {
    let name = match number {
        1 => "Editor".to_string(),
        number => format!("Editor {number}"),
    };
    let chat = format!("chat-{number}-1");
    Agent {
        id: format!("agent-{number}"),
        name,
        chats: vec![fresh_chat(&chat)],
        chat,
        ..Agent::default()
    }
}

fn first_state() -> AgentState {
    AgentState {
        agents: vec![new_agent(1)],
        models: models(),
        skills: skills(),
        ..AgentState::default()
    }
}

fn fresh_chat(id: &str) -> ChatInfo {
    ChatInfo {
        id: id.to_string(),
        title: "New chat".to_string(),
        when: "Now".to_string(),
    }
}

/// The main track in seconds. Blocks that weren't there before count as changed.
pub fn strip(project: &Arc<Project>, before: Option<&Arc<Project>>) -> Strip {
    let fps = project.canvas.fps;
    let timeline = Timeline::new(project);
    let Some(main) = project.tracks.iter().position(|track| track.is_main()) else {
        return Strip::default();
    };
    let old = before.and_then(|before| before.main_track());
    let is_same = |item: &uncut_model::Item| {
        old.is_some_and(|track| track.items.iter().any(|it| it.as_ref() == item))
    };
    let starts = timeline.layout().starts(main);
    let blocks = project.tracks[main].items.iter().zip(starts);
    let blocks = blocks.map(|(item, start)| Block {
        start: start / fps,
        end: (start + item.duration) / fps,
        is_changed: before.is_some() && !is_same(item),
    });
    let blocks: Vec<Block> = blocks.collect();
    Strip {
        length: blocks.last().map_or(0.0, |block| block.end),
        blocks,
    }
}

impl Actors {
    pub fn new(scene: Scene, memory: Memory) -> Self {
        let actors = Self {
            stage: Arc::new(Mutex::new(Stage {
                state: first_state(),
                tell: None,
                marks: Vec::new(),
                playing: 0,
                count: 0,
                scene,
                dir: memory.dir(),
            })),
            memory,
        };
        actors.set_scene(scene);
        actors
    }

    fn with<T>(&self, change: impl FnOnce(&mut Stage) -> T) -> T {
        change(&mut self.stage.lock().unwrap_or_else(PoisonError::into_inner))
    }

    fn change(&self, change: impl FnOnce(&mut Stage)) {
        let (tell, state) = self.with(|stage| {
            change(stage);
            (stage.tell.clone(), Arc::new(stage.state.clone()))
        });
        if let Some(tell) = tell {
            tell(state);
        }
    }

    fn change_agent(&self, id: &str, change: impl FnOnce(&mut Agent)) {
        self.change(|stage| {
            if let Some(agent) = stage.state.agents.iter_mut().find(|it| it.id == id) {
                change(agent);
            }
        });
    }

    fn change_turn(&self, id: &str, change: impl FnOnce(&mut Turn)) {
        self.change(|stage| {
            if let Some(turn) = stage.state.turns.iter_mut().find(|it| it.id == id) {
                change(Arc::make_mut(turn));
            }
        });
    }

    /// Edits in the name of a turn, and shows on it what changed.
    fn edit(&self, turn: &str, ops: &[Op], edit: TurnEdit) -> bool {
        let Some(before) = self.memory.project() else {
            return false;
        };
        let Some(revision) = self.memory.edit(ops) else {
            return false;
        };
        let Some(after) = self.memory.project() else {
            return false;
        };
        self.with(|stage| {
            stage.marks.push(Mark {
                turn: turn.to_string(),
                before: before.clone(),
                revision,
            });
        });
        self.change_turn(turn, |turn| {
            turn.change = Some(ProjectChange {
                edits: vec![edit],
                before: strip(&before, None),
                after: strip(&after, Some(&before)),
                undo: UndoState::Available,
            });
        });
        true
    }

    /// Undo depends on what came after, so it is worked out again whenever the project changes.
    pub fn project_changed(&self) {
        let dir = self.memory.dir();
        let is_other = self.with(|stage| std::mem::replace(&mut stage.dir, dir.clone()) != dir);
        if is_other {
            self.change(|stage| {
                stage.playing += 1;
                stage.marks.clear();
                stage.state = first_state();
            });
            return;
        }
        let now = self.memory.revision();
        let is_any = self.with(|stage| !stage.marks.is_empty());
        if !is_any {
            return;
        }
        self.change(|stage| {
            let last = stage.marks.last().map(|mark| mark.turn.clone());
            for mark in &stage.marks {
                let turn = stage.state.turns.iter_mut().find(|it| it.id == mark.turn);
                let Some(turn) = turn else { continue };
                let Some(change) = &turn.change else { continue };
                if change.undo == UndoState::Undone {
                    continue;
                }
                let is_free = Some(&mark.turn) == last.as_ref() && mark.revision == now;
                let undo = match is_free {
                    true => UndoState::Available,
                    false => UndoState::Blocked(
                        "The project was edited after this turn, and those edits build on it."
                            .to_string(),
                    ),
                };
                if change.undo != undo
                    && let Some(change) = &mut Arc::make_mut(turn).change
                {
                    change.undo = undo;
                }
            }
        });
    }

    fn undo(&self, turn: &str, with_later: bool) {
        let revision = self.with(|stage| {
            let mark = stage.marks.iter().find(|mark| mark.turn == turn);
            mark.map(|mark| mark.revision)
        });
        let Some(revision) = revision else { return };
        let since = self.memory.revision().saturating_sub(revision);
        let steps = if with_later { since + 1 } else { 1 };
        if since > 0 && !with_later {
            return;
        }
        for _ in 0..steps {
            self.memory.undo();
        }
        self.mark_undone(turn, true);
    }

    fn redo(&self, turn: &str) {
        if self.memory.redo() {
            self.mark_undone(turn, false);
        }
    }

    fn mark_undone(&self, turn: &str, is_undone: bool) {
        let now = self.memory.revision();
        self.change(|stage| {
            if let Some(mark) = stage.marks.iter_mut().find(|mark| mark.turn == turn) {
                mark.revision = now;
            }
            if let Some(turn) = stage.state.turns.iter_mut().find(|it| it.id == turn)
                && let Some(change) = &mut Arc::make_mut(turn).change
            {
                change.undo = match is_undone {
                    true => UndoState::Undone,
                    false => UndoState::Available,
                };
            }
        });
    }

    fn stop(&self, id: &str) {
        self.change(|stage| {
            stage.playing += 1;
            for turn in &mut stage.state.turns {
                if turn.agent == id && turn.status == TurnStatus::Running {
                    let turn = Arc::make_mut(turn);
                    turn.status = TurnStatus::Stopped;
                    for piece in &mut turn.pieces {
                        if let Piece::Text { live, .. } = piece {
                            *live = false;
                        }
                    }
                }
            }
            if let Some(agent) = stage.state.agents.iter_mut().find(|it| it.id == id) {
                agent.status = Status::Idle;
                agent.now = None;
                agent.requests.clear();
            }
        });
    }

    fn new_chat(&self, id: &str) {
        self.stop(id);
        self.change_agent(id, |agent| {
            let chat = format!("chat-{}-{}", agent.id, agent.chats.len() + 1);
            agent.chats.push(fresh_chat(&chat));
            agent.chat = chat;
            agent.context = None;
        });
    }

    fn remove(&self, id: &str) {
        self.stop(id);
        self.change(|stage| {
            if stage.state.agents.len() > 1 {
                stage.state.agents.retain(|agent| agent.id != id);
            }
        });
    }

    fn intended(&self, turn: &str, finding: &str) {
        self.change_turn(turn, |turn| {
            for piece in &mut turn.pieces {
                let Piece::Critic(critic) = piece else {
                    continue;
                };
                let findings = critic.rounds.iter_mut().flat_map(|it| &mut it.findings);
                for it in findings.filter(|it| it.id == finding) {
                    it.is_intended = true;
                }
            }
        });
    }

    fn undo_edit(&self, turn: &str) {
        let only = self.with(|stage| {
            let turn = stage.state.turns.iter().find(|it| it.id == turn);
            turn.and_then(|turn| turn.change.as_ref())
                .is_some_and(|change| change.edits.len() == 1)
        });
        if only {
            self.undo(turn, false);
        }
    }
}

impl Agents for Actors {
    fn watch(&self, tell: Box<dyn Fn(Arc<AgentState>) + Send + Sync>) {
        self.change(|stage| stage.tell = Some(tell.into()));
        let own = self.clone();
        self.memory.watch(move || own.project_changed());
    }

    fn order(&self, order: Order) {
        match order {
            Order::Send { agent, message } => self.receive(&agent, message),
            Order::Queue { agent, text } => {
                self.change_agent(&agent, |agent| agent.queued = text);
            }
            Order::SendQueued { agent } => self.send_queued(&agent),
            Order::Stop { agent } => self.stop(&agent),
            Order::StopAll => {
                let all = self.with(|stage| stage.state.agents.clone());
                for agent in all.iter().filter(|it| it.status != Status::Idle) {
                    self.stop(&agent.id);
                }
            }
            Order::Reply { request, reply } => self.take_reply(&request, &reply),
            Order::UndoTurn { turn, with_later } => self.undo(&turn, with_later),
            Order::RedoTurn { turn } => self.redo(&turn),
            Order::UndoEdit { turn, .. } => self.undo_edit(&turn),
            Order::Intended { turn, finding } => self.intended(&turn, &finding),
            Order::NewChat { agent } => self.new_chat(&agent),
            Order::ShowChat { agent, chat } => {
                self.change_agent(&agent, |agent| agent.chat = chat);
            }
            Order::Compact { agent } => self.change_agent(&agent, |agent| {
                if let Some(context) = &mut agent.context {
                    context.talk /= 8.0;
                }
            }),
            Order::NewAgent => self.change(|stage| {
                let count = stage.state.agents.len() + 1;
                stage.state.agents.push(new_agent(count));
            }),
            Order::RemoveAgent { agent } => self.remove(&agent),
            Order::SignIn { agent } | Order::TryAgain { agent } => {
                self.change_agent(&agent, |agent| agent.trouble = None);
            }
        }
    }

    fn before(&self, turn: &str) -> Option<Arc<Project>> {
        self.with(|stage| {
            let mark = stage.marks.iter().find(|mark| mark.turn == turn)?;
            Some(mark.before.clone())
        })
    }
}

/// How an answer reads in the chat.
fn in_words(reply: &Reply, options: &[(String, String)]) -> String {
    match reply {
        Reply::Choice(at) => options.get(*at).map(|it| it.0.clone()).unwrap_or_default(),
        Reply::Text(text) => text.clone(),
        Reply::Skip | Reply::No => "Skipped".to_string(),
        Reply::Yes | Reply::Always => "Yes".to_string(),
    }
}
