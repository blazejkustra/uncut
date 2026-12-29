//! One agent of the open project.

use std::collections::{BTreeSet, HashMap, HashSet, VecDeque};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

use serde_json::Value;
use tokio_util::sync::CancellationToken;
use uncut_protocol::agent::{
    AgentImage, AgentUi, ContextUse, ExportSpans, ItemKind, QueuedMessage, Review, Turn,
};

use super::cards::Card;
use super::plans::PlanChanges;
use super::takes::Expected;
use crate::chat::Bounds;
use crate::cursor::Trail;
use crate::limits::Limits;
use crate::message::Known;
use crate::permissions::Access;
use crate::roster::SavedAgent;
use crate::session::codex_items::CodexItems;
use crate::session::writing::Writing;
use crate::session::{Conversation, SessionId};

#[derive(Debug)]
pub(super) struct Member {
    pub info: SavedAgent,
    pub turns: Vec<Held>,
    pub running: Option<Running>,
    /// A message is being prepared for it.
    pub is_starting: bool,
    pub session: Option<SessionId>,
    /// The first one is answered first.
    pub cards: VecDeque<Card>,
    /// The recording that the window makes for it.
    pub take: Option<Expected>,
    pub queued: Option<QueuedMessage>,
    /// The queued message came with the project. Only the user sends it.
    pub waits_for_user: bool,
    /// Kept apart: a message with pictures is long.
    pub is_queue_saved: bool,
    /// Its turn is paused.
    pub warning: Option<String>,
    pub conversation: Option<Conversation>,
    pub context: Option<ContextUse>,
    pub thread_start: Option<String>,
    /// The newest revision it knows.
    pub seen_to: i64,
    /// Revisions it was given. It may base an edit on these only.
    pub given: HashSet<i64>,
    /// The same for the copies it works on, by their folders.
    pub copies: HashMap<PathBuf, KnownCopy>,
    /// What it has to be told from an earlier opening, and from this one.
    pub carried: String,
    pub pending: String,
    pub rights: Rights,
    pub told: Told,
    pub ui: Option<AgentUi>,
    /// Why its chat can't be read. Nothing is saved over it.
    pub unreadable: Option<String>,
}

/// A turn as it is, and what is kept beside it.
#[derive(Clone, Debug)]
pub(super) struct Held {
    pub turn: Arc<Turn>,
    pub bounds: Bounds,
    pub is_saved: bool,
}

/// What an agent knows of a copy.
#[derive(Clone, Debug, Default)]
pub(super) struct KnownCopy {
    pub seen_to: i64,
    pub given: HashSet<i64>,
}

/// What the user allowed for the chat. Never saved.
#[derive(Debug, Default)]
pub(super) struct Rights {
    pub grants: HashSet<String>,
    pub folders: Vec<String>,
    /// Folders the user named and hasn't given yet.
    pub named: Vec<String>,
    /// What the user wrote since the chat was opened, the newest last. Older messages are read from
    /// a file of the project, so they allow nothing.
    pub said: Vec<String>,
    /// What the user typed into the cards of questions.
    pub answers: Vec<String>,
    pub is_web_used: bool,
    /// Texts like secrets that came from files.
    pub secrets: BTreeSet<String>,
}

/// What the conversation was told of the brand kit and the plan.
#[derive(Debug, Default)]
pub(super) struct Told {
    pub conversation: Option<Conversation>,
    pub known: Option<Known>,
    /// Counts once the agent answers the message that has it.
    pub pending: Option<PendingBlocks>,
}

#[derive(Debug)]
pub(super) struct PendingBlocks {
    pub turn: String,
    pub known: Known,
    /// The blocks as the message has them.
    pub lean: String,
}

/// A turn that isn't over.
#[derive(Debug)]
pub(super) struct Running {
    pub turn: String,
    pub session: SessionId,
    pub access: Access,
    /// Ends what its tools still do.
    pub work: CancellationToken,
    pub is_stopped: bool,
    pub stop_reason: Option<String>,
    /// Why it can't go on, once that is known.
    pub failure: Option<String>,
    /// Its end is being tidied up. It takes no more calls.
    pub is_ending: bool,
    pub message: String,
    pub images: Vec<AgentImage>,
    pub ranges: ExportSpans,
    /// The agent has answered something, so it has read the message.
    pub is_delivered: bool,
    pub note_revision: i64,
    pub writing: Writing,
    pub codex_items: CodexItems,
    pub trail: Trail,
    pub limits: Limits,
    /// The tools of the calls by their ids.
    pub tools: HashMap<String, String>,
    /// Calls it said it makes and Uncut hasn't got yet.
    pub announced: Vec<(String, Value)>,
    /// Tools of Uncut it called by a name that doesn't work.
    pub bare_calls: Vec<String>,
    pub added_tracks: BTreeSet<String>,
    pub grants: HashSet<String>,
    /// What the agent was told, by what the user refused.
    pub refusals: HashMap<String, String>,
    pub work_done: WorkDone,
    pub is_reminded: bool,
    /// How many items the turn had when it was asked for the critic.
    pub reminded_at: Option<usize>,
    /// It was given more to do after its first end.
    pub has_gone_on: bool,
    pub plan_changes: PlanChanges,
    /// Those that the agent knows of.
    pub told_changes: PlanChanges,
    /// Its last count of tokens is from before a compaction.
    pub is_usage_old: bool,
    pub shown_uis: usize,
    /// In dollars, by turns before it that count for it too.
    pub spent_before: f64,
    pub used: Used,
    pub started: Instant,
}

/// What the critic's reminder looks at.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct WorkDone {
    pub reviews: usize,
    pub graphic_writes: usize,
    pub has_planned: bool,
}

/// A round of the critic and what the film was then.
#[derive(Clone, Debug)]
pub struct Reviewed {
    pub review: Review,
    pub revision: i64,
    pub graphic_writes: usize,
}

/// What a turn may do only so often.
#[derive(Debug, Default)]
pub(super) struct Used {
    /// By the part of the timeline.
    pub exports: HashMap<String, usize>,
    /// The rounds of the critic, by the part of the timeline.
    pub reviews: HashMap<String, Vec<Reviewed>>,
    pub downloads: usize,
    pub downloaded_bytes: u64,
}

impl Running {
    pub fn new(turn: String, session: SessionId, access: Access) -> Self {
        Self {
            turn,
            session,
            access,
            work: CancellationToken::new(),
            is_stopped: false,
            stop_reason: None,
            failure: None,
            is_ending: false,
            message: String::new(),
            images: Vec::new(),
            ranges: ExportSpans::default(),
            is_delivered: false,
            note_revision: 0,
            writing: Writing::default(),
            codex_items: CodexItems::default(),
            trail: Trail::default(),
            limits: Limits::default(),
            tools: HashMap::new(),
            announced: Vec::new(),
            bare_calls: Vec::new(),
            added_tracks: BTreeSet::new(),
            grants: HashSet::new(),
            refusals: HashMap::new(),
            work_done: WorkDone::default(),
            is_reminded: false,
            reminded_at: None,
            has_gone_on: false,
            plan_changes: PlanChanges::default(),
            told_changes: PlanChanges::default(),
            is_usage_old: false,
            shown_uis: 0,
            spent_before: 0.0,
            used: Used::default(),
            started: Instant::now(),
        }
    }
}

impl Held {
    pub fn new(turn: Turn, start: i64) -> Self {
        Self {
            turn: Arc::new(turn),
            bounds: Bounds {
                start: Some(start),
                end: None,
            },
            is_saved: false,
        }
    }
}

impl Member {
    /// Without a chat. It knows the project as it is.
    pub fn new(info: SavedAgent, revision: i64) -> Self {
        Self {
            info,
            turns: Vec::new(),
            running: None,
            is_starting: false,
            session: None,
            cards: VecDeque::new(),
            take: None,
            queued: None,
            waits_for_user: false,
            is_queue_saved: true,
            warning: None,
            conversation: None,
            context: None,
            thread_start: None,
            seen_to: revision,
            given: HashSet::new(),
            copies: HashMap::new(),
            carried: String::new(),
            pending: String::new(),
            rights: Rights::default(),
            told: Told::default(),
            ui: None,
            unreadable: None,
        }
    }

    pub fn is_busy(&self) -> bool {
        self.running.is_some() || self.is_starting
    }

    /// The message that goes out when the turn ends, or none.
    pub fn set_queued(&mut self, queued: Option<QueuedMessage>) {
        if self.queued != queued {
            self.queued = queued;
            self.is_queue_saved = false;
        }
        self.waits_for_user = false;
    }

    pub fn held_mut(&mut self, turn: &str) -> Option<&mut Held> {
        self.turns
            .iter_mut()
            .rev()
            .find(|held| held.turn.id == turn)
    }

    /// Turns from before they kept their chat are told apart by when it began, which is about to
    /// change.
    pub fn note_chat_of_old_turns(&mut self) {
        let Some(start) = &self.thread_start else {
            return;
        };
        let is_old = |turn: &Turn| turn.thread_start.is_none() && turn.started_at >= *start;
        for held in self.turns.iter_mut().filter(|held| is_old(&held.turn)) {
            held.is_saved = false;
            Arc::make_mut(&mut held.turn).thread_start = Some(start.clone());
        }
    }

    /// Changes a turn. It will be saved again.
    pub fn change_turn<T>(&mut self, turn: &str, change: impl FnOnce(&mut Turn) -> T) -> Option<T> {
        let held = self.held_mut(turn)?;
        held.is_saved = false;
        Some(change(Arc::make_mut(&mut held.turn)))
    }

    /// Changes the running turn.
    pub fn change_running<T>(
        &mut self,
        change: impl FnOnce(&mut Running, &mut Turn) -> T,
    ) -> Option<T> {
        let running = self.running.as_mut()?;
        let mut turns = self.turns.iter_mut().rev();
        let held = turns.find(|held| held.turn.id == running.turn)?;
        held.is_saved = false;
        Some(change(running, Arc::make_mut(&mut held.turn)))
    }

    pub fn running_turn(&self) -> Option<&Arc<Turn>> {
        let running = self.running.as_ref()?;
        self.turns
            .iter()
            .rev()
            .map(|held| &held.turn)
            .find(|turn| turn.id == running.turn)
    }

    /// What the agent said to the reminder of the critic when it did nothing for it. The user never
    /// asked, so the chat leaves it out.
    pub fn aside_from(&self, turn: &Turn) -> Option<usize> {
        let running = self.running.as_ref().filter(|it| it.turn == turn.id)?;
        let after = running.reminded_at?;
        let mut answer = turn.items.get(after..)?.iter();
        answer
            .all(|item| item.kind != ItemKind::Step)
            .then_some(after)
    }

    /// What the next message has to tell of changes by others.
    pub fn note_to_keep(&self) -> String {
        crate::notes::join(&self.carried, &self.pending)
    }
}
