//! The state of the service, turned into what the chat shows. Only what changed is made again.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Instant;

use jiff::{Timestamp, ZonedDateTime};
use uncut_protocol::agent as wire;
use uncut_ui::agent::{
    Agent, AgentState, Beat, ChatInfo, Chip, Context, Now, Plan, Queued, Request, Skill, Status,
    Trouble, Turn,
};
use uncut_ui::when::on_day;

use super::cooling::cooling;
use super::turns::{Around, Times, agent_of, turn};
use super::{message, models, requests};

const LONGEST_TITLE: usize = 36;

struct Kept {
    turn: Arc<Turn>,
    undo: wire::TurnUndo,
}

#[derive(Default)]
pub struct Reader {
    pub state: Option<wire::AgentState>,
    kept: HashMap<String, Kept>,
    times: Times,
    /// When each chat of an agent began, oldest first.
    starts: HashMap<String, Vec<String>>,
    /// The chat that shows, where it isn't the newest.
    shown: HashMap<String, String>,
    now: HashMap<String, Now>,
    asked: HashMap<String, Arc<Request>>,
    /// What this window sent, by the prompt that it became.
    sent: HashMap<String, (String, Vec<Chip>)>,
    pub skills: Vec<Skill>,
}

/// The chat before the first one that is known to have begun.
const FIRST_CHAT: &str = "first";

impl Reader {
    /// Whether another project is open now.
    pub fn take(&mut self, change: wire::AgentStateChange) -> bool {
        let is_other = self.state.as_ref().map(|it| &it.dir) != Some(&change.state.dir);
        if is_other {
            let skills = std::mem::take(&mut self.skills);
            *self = Self {
                skills,
                ..Self::default()
            };
        }
        let is_plan_new = self.intended() != change.state.plan.as_ref().and_then(intended_of);
        for held in &change.state.turns {
            self.kept.remove(&held.turn.id);
        }
        if is_plan_new {
            self.kept.clear();
        }
        let state = self.whole(change);
        for agent in state.agents.iter().flatten() {
            self.note_start(agent);
        }
        self.state = Some(state);
        is_other
    }

    /// A change brings only the turns that are different, and the order of all of them.
    fn whole(&mut self, change: wire::AgentStateChange) -> wire::AgentState {
        let known = self.state.take().map(|it| it.turns).unwrap_or_default();
        let all = known.into_iter().chain(change.state.turns);
        let mut all: HashMap<String, wire::AgentTurn> =
            all.map(|held| (held.turn.id.clone(), held)).collect();
        let turns = change.turn_ids.iter().filter_map(|id| all.remove(id));
        wire::AgentState {
            turns: turns.collect(),
            ..change.state
        }
    }

    pub fn intended(&self) -> Option<&[wire::IntendedFinding]> {
        intended_of(self.state.as_ref()?.plan.as_ref()?)
    }

    pub fn close(&mut self) {
        let skills = std::mem::take(&mut self.skills);
        *self = Self {
            skills,
            ..Self::default()
        };
    }

    fn note_start(&mut self, agent: &wire::AgentInfo) {
        let Some(start) = &agent.thread_start else {
            return;
        };
        let starts = self.starts.entry(agent.id.clone()).or_default();
        if !starts.contains(start) {
            starts.push(start.clone());
            starts.sort();
            self.shown.remove(&agent.id);
            self.kept.clear();
        }
    }

    pub fn note_sent(&mut self, prompt: &str, text: &str, chips: &[Chip]) {
        let said = (text.to_string(), chips.to_vec());
        self.sent.insert(prompt.to_string(), said);
    }

    pub fn show_chat(&mut self, agent: &str, chat: &str) {
        self.shown.insert(agent.to_string(), chat.to_string());
    }

    pub fn show_newest(&mut self, agent: &str) {
        self.shown.remove(agent);
    }

    pub fn turn(&self, id: &str) -> Option<&Arc<wire::Turn>> {
        let turns = self.state.as_ref()?.turns.iter();
        turns.map(|it| &it.turn).find(|it| it.id == id)
    }

    pub fn agent(&self, id: &str) -> Option<&wire::AgentInfo> {
        let mut agents = self.state.as_ref()?.agents.iter().flatten();
        agents.find(|agent| agent.id == id)
    }

    pub fn approval(&self, id: &str) -> Option<&wire::Approval> {
        let agents = self.state.as_ref()?.agents.iter().flatten();
        let mut asked = agents.flat_map(cards);
        asked.find(|it| it.id == id)
    }

    pub fn working(&self) -> Vec<String> {
        let agents = self.state.iter().flat_map(|it| &it.agents).flatten();
        let working = agents.filter(|agent| agent.status != wire::AgentStatus::Idle);
        working.map(|agent| agent.id.clone()).collect()
    }

    /// The project's revision before the first edit of a turn.
    pub fn revision_before(&self, turn: &str) -> Option<u64> {
        let first = self.turn(turn)?.edits.first()?.revision;
        u64::try_from(first - 1).ok()
    }

    pub fn revision_after(&self, turn: &str) -> Option<u64> {
        let last = self.turn(turn)?.edits.last()?.revision;
        u64::try_from(last).ok()
    }

    /// The agent works, and a message waits that only the user may send. A new one must not take it
    /// along.
    pub fn is_held(&self, agent: &str) -> bool {
        self.agent(agent).is_some_and(|it| {
            let queued = it.queued.as_ref();
            it.status != wire::AgentStatus::Idle && queued.is_some_and(|it| it.problem.is_some())
        })
    }

    /// One message waits at a time. A second one is written under the first.
    pub fn joined(&mut self, agent: &str, message: wire::Message) -> wire::Message {
        let agents = self.state.iter_mut().flat_map(|it| &mut it.agents);
        let agent = agents.flatten().find(|it| it.id == agent);
        let Some(agent) = agent.filter(|it| it.status != wire::AgentStatus::Idle) else {
            return message;
        };
        let message = match agent.queued.take() {
            Some(first) => {
                let said = |prompt: &str| self.sent.get(prompt).cloned();
                let both = said(&first.message.prompt).zip(said(&message.prompt));
                let joined = join(first.message, message);
                if let Some(((mut text, mut chips), (more, others))) = both {
                    text = format!("{text}\n\n{more}");
                    chips.extend(others);
                    self.sent.insert(joined.prompt.clone(), (text, chips));
                }
                joined
            }
            None => message,
        };
        agent.queued = Some(wire::QueuedMessage {
            message: message.clone(),
            problem: None,
        });
        message
    }

    /// The state as the chat shows it.
    pub fn read(&mut self) -> AgentState {
        let Some(state) = self.state.take() else {
            return AgentState {
                models: models::all(),
                skills: self.skills.clone(),
                ..AgentState::default()
            };
        };
        let turns = self.turns(&state);
        let agents = state.agents.iter().flatten();
        let agents = agents
            .map(|agent| self.info(agent, &state, &turns))
            .collect();
        let shown = AgentState {
            project: Some(state.dir.clone()),
            agents,
            plan: state.plan.as_deref().and_then(plan).map(Arc::new),
            turns,
            models: models::all(),
            skills: self.skills.clone(),
        };
        self.state = Some(state);
        shown
    }

    fn turns(&mut self, state: &wire::AgentState) -> Vec<Arc<Turn>> {
        let intended = state.plan.as_ref().and_then(intended_of);
        let mut turns = Vec::with_capacity(state.turns.len());
        for held in &state.turns {
            let kept = self.kept.get(&held.turn.id);
            if let Some(kept) = kept.filter(|it| it.undo == held.undo) {
                turns.push(kept.turn.clone());
                continue;
            }
            let around = Around {
                chat: self.chat_of(&held.turn),
                undo: &held.undo,
                intended: intended.unwrap_or_default(),
            };
            let mut shown = turn(&held.turn, &around, &mut self.times);
            if let Some((text, chips)) = self.sent.get(&held.turn.prompt) {
                shown.prompt.clone_from(text);
                shown.chips.clone_from(chips);
            }
            let shown = Arc::new(shown);
            let kept = Kept {
                turn: shown.clone(),
                undo: held.undo.clone(),
            };
            self.kept.insert(held.turn.id.clone(), kept);
            turns.push(shown);
        }
        turns
    }

    fn chat_of(&self, turn: &wire::Turn) -> String {
        let starts = self.starts.get(agent_of(turn)).into_iter().flatten();
        let start = starts.rev().find(|start| **start <= turn.started_at);
        start.map_or(FIRST_CHAT, String::as_str).to_string()
    }

    fn info(
        &mut self,
        agent: &wire::AgentInfo,
        state: &wire::AgentState,
        turns: &[Arc<Turn>],
    ) -> Agent {
        let chats = self.chats(agent, state, turns);
        let newest = chats.last().map(|chat| chat.id.clone()).unwrap_or_default();
        let shown = self.shown.get(&agent.id).cloned();
        let shown = shown.filter(|id| chats.iter().any(|chat| chat.id == *id));
        let requests = cards(agent).map(|asked| self.request(asked));
        let requests = requests.collect();
        Agent {
            id: agent.id.clone(),
            name: agent.name.clone(),
            status: match agent.status {
                wire::AgentStatus::Idle => Status::Idle,
                wire::AgentStatus::Working => Status::Working,
                wire::AgentStatus::Waiting => Status::Waiting,
            },
            chat: shown.unwrap_or(newest),
            chats,
            requests,
            queued: agent.queued.as_ref().map(|it| self.queued(it)),
            context: agent.context.as_ref().and_then(context),
            cooling: agent
                .context
                .as_ref()
                .and_then(|it| cooling(it, Timestamp::now())),
            trouble: agent
                .warning
                .as_ref()
                .map(|text| Trouble::new(text.clone(), None)),
            now: self.now_of(agent, state),
        }
    }

    /// The same request stays the same, so that its clock doesn't jump.
    fn request(&mut self, asked: &wire::Approval) -> Arc<Request> {
        let known = self.asked.entry(asked.id.clone());
        known
            .or_insert_with(|| Arc::new(requests::request(asked)))
            .clone()
    }

    fn queued(&self, queued: &wire::QueuedMessage) -> Queued {
        let prompt = &queued.message.prompt;
        let (text, chips) = match self.sent.get(prompt) {
            Some(said) => said.clone(),
            None => {
                let labels = queued.message.mentions.iter().flatten();
                let labels = labels.map(|mention| wire::MentionLabel {
                    kind: mention.kind,
                    label: mention.label.clone(),
                });
                (
                    message::read_back(prompt, &labels.collect::<Vec<_>>()).0,
                    Vec::new(),
                )
            }
        };
        Queued {
            text,
            chips,
            problem: queued.problem.clone(),
        }
    }

    fn chats(
        &self,
        agent: &wire::AgentInfo,
        state: &wire::AgentState,
        turns: &[Arc<Turn>],
    ) -> Vec<ChatInfo> {
        let begun = |id: &str| {
            let mut turns = state.turns.iter();
            let turn = turns.find(|held| held.turn.id == id)?;
            on_day(&turn.turn.started_at, &ZonedDateTime::now())
        };
        let own = || turns.iter().filter(|turn| turn.agent == agent.id);
        let starts = self.starts.get(&agent.id);
        let starts = starts.into_iter().flatten().map(String::as_str);
        let has_first = agent.thread_start.is_none() || own().any(|it| it.chat == FIRST_CHAT);
        let ids = has_first.then_some(FIRST_CHAT).into_iter().chain(starts);
        let chats = ids.filter_map(|id| {
            let first = own().find(|turn| turn.chat == id);
            let is_newest = agent.thread_start.as_deref().unwrap_or(FIRST_CHAT) == id;
            if first.is_none() && !is_newest {
                return None;
            }
            Some(ChatInfo {
                id: id.to_string(),
                title: first.map_or("New chat".to_string(), |turn| title(turn)),
                when: first.and_then(|turn| begun(&turn.id)).unwrap_or_default(),
            })
        });
        chats.collect()
    }

    fn now_of(&mut self, agent: &wire::AgentInfo, state: &wire::AgentState) -> Option<Now> {
        let mut turns = state.turns.iter().rev().map(|held| &held.turn);
        let running = turns
            .find(|turn| agent_of(turn) == agent.id && turn.status == wire::TurnStatus::Running);
        let Some(running) = running else {
            self.now.remove(&agent.id);
            return None;
        };
        let doing = doing(running);
        let is_same = self.now.get(&agent.id).is_some_and(|it| it.doing == doing);
        if !is_same {
            let since = Instant::now();
            self.now.insert(agent.id.clone(), Now { doing, since });
        }
        self.now.get(&agent.id).cloned()
    }
}

fn join(first: wire::Message, second: wire::Message) -> wire::Message {
    let mentions = first.mentions.into_iter().chain(second.mentions).flatten();
    let mentions: Vec<_> = mentions.collect();
    let images = first.images.into_iter().chain(second.images).flatten();
    let images: Vec<_> = images.take(message::MOST_IMAGES).collect();
    wire::Message {
        prompt: format!("{}\n\n{}", first.prompt, second.prompt),
        mentions: (!mentions.is_empty()).then_some(mentions),
        images: (!images.is_empty()).then_some(images),
        ..second
    }
}

fn doing(turn: &wire::Turn) -> String {
    if turn.kind == Some(wire::TurnKind::Compact) {
        return "Compacting the chat".to_string();
    }
    let Some(last) = turn.items.last() else {
        return "Starting".to_string();
    };
    match last.kind {
        wire::ItemKind::Text if last.live == Some(true) => "Writing".to_string(),
        wire::ItemKind::Step if last.is_running() => {
            last.doing.clone().unwrap_or_else(|| last.text.clone())
        }
        wire::ItemKind::Card if last.is_running() => "Checking the film".to_string(),
        _ => "Thinking".to_string(),
    }
}

fn title(turn: &Turn) -> String {
    let words = turn.prompt.lines().next().unwrap_or_default();
    if words.is_empty() {
        return "Untitled chat".to_string();
    }
    let mut short: String = words.chars().take(LONGEST_TITLE).collect();
    if short.len() < words.len() {
        short.truncate(short.trim_end().len());
        short.push('…');
    }
    short
}

fn context(used: &wire::ContextUse) -> Option<Context> {
    Some(Context {
        window: used.window.filter(|window| *window > 0.0)?,
        tools: used.system_tools,
        talk: used.conversation,
        message: used.message,
    })
}

/// What waits for an answer, the first one first.
fn cards(agent: &wire::AgentInfo) -> impl Iterator<Item = &wire::Approval> {
    agent.approval.iter().chain(&agent.approvals)
}

fn intended_of(plan: &Arc<wire::AgentPlan>) -> Option<&[wire::IntendedFinding]> {
    plan.intended.as_deref()
}

/// None while there is neither a brief nor a storyboard.
fn plan(plan: &wire::AgentPlan) -> Option<Plan> {
    if plan.brief.is_none() && plan.storyboard.is_none() {
        return None;
    }
    let brief = plan.brief.as_ref();
    let storyboard = plan.storyboard.as_ref();
    let film = brief.map(|it| it.film.clone());
    let film = film.or(storyboard.map(|it| it.summary.clone()));
    let beats = storyboard.iter().flat_map(|it| &it.beats);
    let beats = beats.map(|beat| Beat {
        start: beat.start,
        end: beat.end,
        title: beat.title.clone(),
        what: beat.purpose.clone(),
        sound: beat.sound.clone(),
        picture: None,
    });
    Some(Plan {
        film: film.unwrap_or_default(),
        facts: brief.map(facts).unwrap_or_default(),
        beats: beats.collect(),
        is_approved: storyboard.is_some_and(|it| it.status == wire::StoryboardStatus::Approved),
    })
}

fn facts(brief: &wire::Brief) -> Vec<(String, String)> {
    let all = [
        ("For", brief.audience.clone()),
        ("Length", brief.duration.clone()),
        ("Shape", brief.formats.join(", ")),
        ("Look", brief.visual.clone()),
        ("Made of", brief.assets.join(", ")),
        ("Never", brief.hard_lines.join(". ")),
        ("Delivers", brief.deliverables.join(", ")),
        ("Notes", brief.notes.clone().unwrap_or_default()),
    ];
    let known = all.into_iter().filter(|(_, value)| !value.is_empty());
    known
        .map(|(name, value)| (name.to_string(), value))
        .collect()
}
