//! The chat on the agents of the service.

mod brief;
mod cooling;
mod hand;
mod message;
mod reader;
mod requests;
mod screens;
mod storyboard;
mod turns;

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use jiff::Timestamp;
use tokio::runtime::{Handle, Runtime};
use uncut_model::Project;
use uncut_protocol::agent::{
    self as wire, AgentAt, AgentFocus, EditAt, NewAgent, PlanChange, SendMessage, TurnAt,
    WhichAgent,
};
use uncut_protocol::{
    AgentApprove, AgentArchive, AgentCancel, AgentCreate, AgentNewThread, AgentPlanSave,
    AgentRedoTurn, AgentRestoreCleanup, AgentSend, AgentUndoEdit, AgentUndoTurn, AgentWatch,
    BrandGet, BrandState, Client, HistoryJump, HistoryPreview, Method, Nothing, Refusal,
    RevisionAt, Subscription, call, subscribe,
};
use uncut_ui::agent::{
    Agents, EditedBeat, Fact, Focus, Manner, Message, News, Order, Reply, Skill,
};

use self::reader::Reader;

/// How the service refuses an undo that later edits stand in the way of.
const LATER_EDITS: &str = "EditRefused";
const HELD: &str = "A saved message waits already. Send it, edit it or remove it first.";

type Tell = Arc<dyn Fn(News) + Send + Sync>;

/// The agents of one window's service.
pub struct Team {
    shared: Arc<Shared>,
    /// Ends with the team.
    runtime: Option<Runtime>,
}

struct Shared {
    client: Arc<dyn Client>,
    runtime: Handle,
    reader: Mutex<Reader>,
    tell: Mutex<Option<Tell>>,
    news: Mutex<Option<Subscription>>,
}

impl Shared {
    fn reader(&self) -> MutexGuard<'_, Reader> {
        self.reader.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn say(&self, news: News) {
        let tell = self.tell.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(tell) = tell.as_ref() {
            tell(news);
        }
    }

    /// The states go out in the order in which they were read.
    fn show(&self) {
        let mut reader = self.reader();
        let state = Arc::new(reader.read());
        self.say(News::State(state));
    }

    /// The skills of the plugins that the user allowed.
    fn read_skills(self: &Arc<Self>) {
        let asked = call::<BrandGet>(&self.client, Nothing {});
        let shared = self.clone();
        self.runtime.spawn(async move {
            let Ok(brand) = asked.await else { return };
            shared.reader().skills = skills_in(brand);
            shared.show();
        });
    }

    fn refuse(&self, why: String, message: Option<Message>) {
        self.say(News::Refused { why, message });
    }
}

impl Team {
    pub fn new(client: Arc<dyn Client>) -> std::io::Result<Self> {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .thread_name("chat")
            .build()?;
        let shared = Shared {
            client,
            runtime: runtime.handle().clone(),
            reader: Mutex::default(),
            tell: Mutex::default(),
            news: Mutex::default(),
        };
        Ok(Self {
            shared: Arc::new(shared),
            runtime: Some(runtime),
        })
    }

    /// Asks at once, so that orders keep their order, and says when it is refused.
    fn ask<M: Method>(&self, input: M::Input) {
        let asked = call::<M>(&self.shared.client, input);
        let shared = self.shared.clone();
        self.shared.runtime.spawn(async move {
            if let Err(refusal) = asked.await {
                shared.refuse(refusal.message, None);
            }
        });
    }

    fn send(&self, agent: String, message: Message) {
        let shared = self.shared.clone();
        let prompt = message::prompt_of(&message.text, &message.chips);
        shared
            .reader()
            .note_sent(&prompt, &message.text, &message.chips);
        shared.reader().show_newest(&agent);
        self.shared.runtime.spawn(async move {
            let sent = match message::to_send(&agent, &message) {
                Ok(sent) => sent,
                Err(why) => return shared.refuse(why, Some(message)),
            };
            if shared.reader().is_held(&agent) {
                return shared.refuse(HELD.to_string(), Some(message));
            }
            let sent = shared.reader().joined(&agent, sent);
            let queue = true;
            let asked = call::<AgentSend>(
                &shared.client,
                SendMessage {
                    message: sent,
                    queue,
                },
            );
            if let Err(refusal) = asked.await {
                shared.refuse(refusal.message, Some(message));
            }
        });
    }

    fn say_to(&self, agent: String, prompt: &str, queue: bool) {
        let message = wire::Message {
            prompt: prompt.to_string(),
            agent_id: Some(agent),
            ..wire::Message::default()
        };
        self.ask::<AgentSend>(SendMessage { message, queue });
    }

    /// Stops the turn, which lets the waiting message go. Without a turn it goes at once.
    fn send_queued(&self, agent: String, manner: &Manner) {
        let waiting = self.shared.reader().agent(&agent).cloned();
        let Some(queued) = waiting.and_then(|it| it.queued) else {
            return;
        };
        let sent = SendMessage {
            message: message::in_manner(queued.message, &agent, manner),
            queue: true,
        };
        let shared = self.shared.clone();
        self.shared.runtime.spawn(async move {
            let still_waits = match call::<AgentSend>(&shared.client, sent).await {
                Ok(sent) => sent.turn_id.is_none(),
                Err(refusal) => return shared.refuse(refusal.message, None),
            };
            if !still_waits {
                return;
            }
            let which = WhichAgent {
                agent_id: Some(agent),
            };
            if let Err(refusal) = call::<AgentCancel>(&shared.client, which).await {
                shared.refuse(refusal.message, None);
            }
        });
    }

    fn cancel(&self, agent_id: Option<String>) {
        self.ask::<AgentCancel>(WhichAgent { agent_id });
    }

    fn stop_all(&self) {
        let agents = self.shared.reader().working();
        for agent in agents {
            self.cancel(Some(agent));
        }
    }

    fn reply(&self, request: &str, reply: Reply) {
        let asked = self.shared.reader().approval(request).cloned();
        if let Some(asked) = asked {
            self.ask::<AgentApprove>(requests::reply(&asked, reply));
        }
    }

    /// The turn's card says why when a later edit builds on it, so nothing else does.
    fn undo(&self, turn_id: String, with_later: bool) {
        if !with_later {
            let asked = call::<AgentUndoTurn>(&self.shared.client, TurnAt { turn_id });
            let shared = self.shared.clone();
            self.shared.runtime.spawn(async move {
                if let Err(refusal) = asked.await
                    && refusal.reason != LATER_EDITS
                {
                    shared.refuse(refusal.message, None);
                }
            });
            return;
        }
        if let Some(revision) = self.shared.reader().revision_before(&turn_id) {
            self.ask::<HistoryJump>(RevisionAt { revision });
        }
    }

    fn undo_edit(&self, turn_id: String, line: &str) {
        if let Some(revision) = turns::revision_of(line) {
            self.ask::<AgentUndoEdit>(EditAt { turn_id, revision });
        }
    }

    /// Writes down which finding the user wants as it is, or takes that back.
    fn intend(&self, turn: &str, finding: &str, is_intended: bool) {
        let reader = self.shared.reader();
        let Some(mark) = reader.turn(turn).and_then(|it| turns::mark(it, finding)) else {
            return;
        };
        let mut intended = reader.intended().unwrap_or_default().to_vec();
        drop(reader);
        intended.retain(|it| !mark.is_covered_by(it));
        if is_intended {
            intended.push(wire::IntendedFinding {
                kind: mark.kind,
                what: mark.what,
                from: mark.from,
                to: mark.to,
                at: Timestamp::now().to_string(),
            });
        }
        self.ask::<AgentPlanSave>(PlanChange {
            intended: Some(intended),
            ..PlanChange::default()
        });
    }

    fn save_brief(&self, facts: Vec<Fact>) {
        let before = self.shared.reader().brief().cloned();
        self.ask::<AgentPlanSave>(PlanChange {
            brief: Some(brief::written(facts, before.unwrap_or_default())),
            ..PlanChange::default()
        });
    }

    fn save_storyboard(&self, beats: Option<Vec<EditedBeat>>, note: Option<String>) {
        let before = self.shared.reader().storyboard().cloned();
        self.ask::<AgentPlanSave>(PlanChange {
            storyboard: Some(storyboard::written(beats, note, before.unwrap_or_default())),
            ..PlanChange::default()
        });
    }

    fn show_chat(&self, agent: &str, chat: &str) {
        self.shared.reader().show_chat(agent, chat);
        self.shared.show();
    }

    fn project_at(&self, revision: u64) -> Option<Arc<Project>> {
        let asked = call::<HistoryPreview>(&self.shared.client, RevisionAt { revision });
        let answer = self.shared.runtime.block_on(asked);
        answer.ok().map(|past| past.project)
    }
}

/// Uncut's own and the user's, then those of the user's Claude Code.
fn skills_in(brand: BrandState) -> Vec<Skill> {
    let own: Vec<_> = brand.skills.iter().map(|skill| skill.id.clone()).collect();
    let skills = brand.skills.into_iter().map(|skill| Skill {
        id: skill.id,
        name: skill.name,
        detail: skill.description,
        is_of_claude: false,
    });
    let of_claude = brand.claude_skills.into_iter();
    let of_claude = of_claude.filter(|skill| !own.contains(&skill.id));
    let of_claude = of_claude.map(|skill| Skill {
        name: skill.id.clone(),
        id: skill.id,
        detail: skill.description,
        is_of_claude: true,
    });
    skills.chain(of_claude).collect()
}

fn take_news(shared: &Arc<Shared>, news: Result<Option<wire::AgentStateChange>, Refusal>) {
    let is_other = match news {
        Ok(Some(change)) => shared.reader().take(change),
        Ok(None) => {
            shared.reader().close();
            false
        }
        Err(refusal) => return shared.refuse(refusal.message, None),
    };
    shared.show();
    if is_other {
        shared.read_skills();
    }
}

impl Agents for Team {
    fn sound(&self, skills: &[String]) -> Option<String> {
        self.shared.reader().sound(skills)
    }

    fn watch(&self, tell: Box<dyn Fn(News) + Send + Sync>) {
        *self
            .shared
            .tell
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = Some(tell.into());
        let shared = Arc::downgrade(&self.shared);
        let news = subscribe::<AgentWatch>(&self.shared.client, Nothing {}, move |news| {
            if let Some(shared) = shared.upgrade() {
                take_news(&shared, news);
            }
        });
        *self
            .shared
            .news
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = Some(news);
    }

    fn order(&self, order: Order) {
        match order {
            Order::Send { agent, message } => self.send(agent, message),
            Order::Queue { agent, text } => {
                self.say_to(agent, &text.unwrap_or_default(), true);
            }
            Order::SendQueued { agent, manner } => self.send_queued(agent, &manner),
            Order::Stop { agent } => self.cancel(Some(agent)),
            Order::StopAll => self.stop_all(),
            Order::Reply { request, reply } => self.reply(&request, reply),
            Order::TakeMade(take) => {
                self.ask::<uncut_protocol::AgentScreenTake>(screens::answer(take));
            }
            Order::UndoTurn { turn, with_later } => self.undo(turn, with_later),
            Order::RedoTurn { turn } => self.ask::<AgentRedoTurn>(TurnAt { turn_id: turn }),
            Order::UndoEdit { turn, edit } => self.undo_edit(turn, &edit),
            Order::Intended {
                turn,
                finding,
                is_intended,
            } => self.intend(&turn, &finding, is_intended),
            Order::Brief { facts } => self.save_brief(facts),
            Order::Storyboard { beats, note } => self.save_storyboard(beats, note),
            Order::BringBack { turn } => {
                self.ask::<AgentRestoreCleanup>(TurnAt { turn_id: turn });
            }
            Order::ReadSkills => self.shared.read_skills(),
            Order::NewChat { agent } => self.ask::<AgentNewThread>(WhichAgent {
                agent_id: Some(agent),
            }),
            Order::ShowChat { agent, chat } => self.show_chat(&agent, &chat),
            Order::Compact { agent } => self.say_to(agent, "/compact", false),
            Order::NewAgent { name, focus } => self.ask::<AgentCreate>(NewAgent {
                name,
                focus: focus_of(focus),
            }),
            Order::RemoveAgent { agent } => {
                self.ask::<AgentArchive>(AgentAt { agent_id: agent });
            }
        }
    }

    fn before(&self, turn: &str) -> Option<Arc<Project>> {
        let revision = self.shared.reader().revision_before(turn)?;
        self.project_at(revision)
    }

    fn after(&self, turn: &str) -> Option<Arc<Project>> {
        let revision = self.shared.reader().revision_after(turn)?;
        self.project_at(revision)
    }
}

impl Drop for Team {
    fn drop(&mut self) {
        let news = self
            .shared
            .news
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        drop(news);
        if let Some(runtime) = self.runtime.take() {
            runtime.shutdown_background();
        }
    }
}

fn focus_of(focus: Focus) -> AgentFocus {
    match focus {
        Focus::General => AgentFocus::General,
        Focus::Cuts => AgentFocus::Cuts,
        Focus::Graphics => AgentFocus::Graphics,
        Focus::Look => AgentFocus::Look,
        Focus::Sound => AgentFocus::Sound,
        Focus::Captions => AgentFocus::Captions,
    }
}
