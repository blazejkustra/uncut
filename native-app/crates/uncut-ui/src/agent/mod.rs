//! The agents of the open project as the chat needs them. The `agent.*` methods stand behind
//! `Agents`.

mod brief;
mod focus;
mod hand;
mod reach;
mod strip;
mod talk;
mod text;

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

use serde::{Deserialize, Serialize};
use uncut_model::{Id, Project};
use uncut_protocol::agent::UiPanel;

pub use brief::{Fact, KINDS, Topic, lines};
pub use focus::Focus;
pub use hand::{Glide, Hand, Helper, Part, Stop, Whereabouts, helper_progress};
pub use reach::{Reach, reach};
pub use strip::{Block, Strip, strip};
pub use talk::{Returned, Talk};
pub use text::{linked, whole_words};

/// Orders return at once. What they change comes to the watcher.
pub trait Agents: Send + Sync {
    /// Calls `tell` with the state now and after every change, from any thread.
    fn watch(&self, tell: Box<dyn Fn(News) + Send + Sync>);
    fn order(&self, order: Order);
    /// The project as it was before a turn. Blocks and runs on a worker.
    fn before(&self, turn: &str) -> Option<Arc<Project>>;
    /// As the turn left it. Blocks and runs on a worker.
    fn after(&self, turn: &str) -> Option<Arc<Project>>;
    /// How strict the critic is about sound, from the brief and what the user asked for.
    fn sound(&self, skills: &[String]) -> Option<String>;
}

/// A recording of this Mac that the user allowed an agent.
#[derive(Clone, Debug, PartialEq)]
pub struct TakeAsked {
    pub card: String,
    /// The screen or window by its name.
    pub source: Option<String>,
    pub seconds: f64,
    pub with_microphone: bool,
}

/// What came of it: the file with the picture, or why there is none.
#[derive(Clone, Debug)]
pub struct TakeMade {
    pub card: String,
    pub source: Option<String>,
    pub made: Result<std::path::PathBuf, String>,
}

pub enum News {
    State(Arc<AgentState>),
    /// An order wasn't done.
    Refused {
        why: String,
        /// What was to be sent.
        message: Option<Message>,
    },
}

#[derive(Clone, Debug, Default)]
pub struct AgentState {
    /// The folder of the project they work on.
    pub project: Option<String>,
    pub agents: Vec<Agent>,
    /// Of every agent, oldest first. A turn that didn't change stays the same `Arc`.
    pub turns: Vec<Arc<Turn>>,
    pub plan: Option<Arc<Plan>>,
    /// The window records it now.
    pub take: Option<TakeAsked>,
    pub models: Vec<Model>,
    pub skills: Vec<Skill>,
    pub showing: Option<Showing>,
}

/// What an agent points the user at. A window takes each one once.
#[derive(Clone, Debug, PartialEq)]
pub struct Showing {
    pub id: String,
    pub turn: String,
    pub agent: String,
    /// Of the project that has it.
    pub revision: u64,
    pub frame: Option<f64>,
    pub item: Option<Id>,
    pub panel: Option<UiPanel>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Status {
    #[default]
    Idle,
    Working,
    Waiting,
}

#[derive(Clone, Debug, Default)]
pub struct Agent {
    pub id: String,
    pub name: String,
    pub status: Status,
    pub chat: String,
    /// The chat it has now is the last one.
    pub chats: Vec<ChatInfo>,
    /// The newest that blocks work is first.
    pub requests: Vec<Arc<Request>>,
    pub queued: Option<Queued>,
    pub context: Option<Context>,
    pub cooling: Option<Cooling>,
    pub trouble: Option<Trouble>,
    pub now: Option<Now>,
    pub hand: Hand,
}

impl Agent {
    /// The chat that a message goes to.
    pub fn newest_chat(&self) -> Option<&ChatInfo> {
        self.chats.last()
    }

    pub fn shows_older_chat(&self) -> bool {
        self.newest_chat().is_some_and(|it| it.id != self.chat)
    }
}

/// A message that goes out when the turn ends, or when the user says so.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Queued {
    pub text: String,
    pub chips: Vec<Chip>,
    /// Why it didn't go out by itself.
    pub problem: Option<String>,
}

#[derive(Clone, Debug)]
pub struct ChatInfo {
    pub id: String,
    pub title: String,
    pub when: String,
}

#[derive(Clone, Debug)]
pub struct Now {
    /// In the present tense, as "Placing a title at 0:17".
    pub doing: String,
    pub since: Instant,
}

/// A long chat that its service soon forgets, so that the next message reads all of it again.
#[derive(Clone, Debug, PartialEq)]
pub struct Cooling {
    /// The answer that was the last one.
    pub answer: String,
    pub forgotten_at: Instant,
    pub tokens: f64,
    /// When a key pays for it.
    pub dollars: Option<f64>,
}

/// What fills the context window, in tokens.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Context {
    pub window: f64,
    pub tools: f64,
    pub talk: f64,
    pub message: f64,
    /// Where the chat is made shorter by itself.
    pub shortened_at: Option<f64>,
}

const LETTERS_IN_TOKEN: f64 = 4.0;

impl Context {
    fn used(&self) -> f64 {
        self.tools + self.talk + self.message
    }

    pub fn part(&self) -> f64 {
        (self.used() / self.window).clamp(0.0, 1.0)
    }

    /// How near it is to where something has to go.
    pub fn pressure(&self) -> f64 {
        self.used() / self.shortened_at.unwrap_or(self.window)
    }

    /// What a message adds: its words, and as much around them as the last one had.
    pub fn added_by(&self, draft: &str) -> Option<f64> {
        let letters = draft.trim().chars().count();
        (letters > 0).then(|| (letters as f64 / LETTERS_IN_TOKEN).round() + self.message)
    }
}

/// Why the agent can't go on, in one line, and the one thing that helps.
#[derive(Clone, Debug, PartialEq)]
pub struct Trouble {
    pub text: String,
    pub help: Option<Help>,
}

impl Trouble {
    pub fn new(text: impl Into<String>, help: Option<Help>) -> Self {
        Self {
            text: text.into(),
            help,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Help {
    SwitchModel,
    SignIn,
    /// The program isn't here.
    SetUp,
    TryAgain,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Provider {
    #[default]
    Claude,
    Codex,
}

impl Provider {
    /// Its program, as `Setup` calls it.
    pub fn program(self) -> &'static str {
        match self {
            Self::Claude => "claude",
            Self::Codex => "codex",
        }
    }
}

#[derive(Clone, Debug)]
pub struct Model {
    pub id: String,
    pub name: String,
    pub detail: String,
    pub provider: Provider,
    /// Only shown with the others that newer ones took the place of.
    pub is_older: bool,
}

/// What `/` finds.
#[derive(Clone, Debug)]
pub struct Skill {
    /// What the agent knows it by.
    pub id: String,
    pub name: String,
    pub detail: String,
    /// Of the user's Claude Code.
    pub is_of_claude: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Effort {
    Low,
    Medium,
    #[default]
    High,
    Max,
}

impl Effort {
    pub const ALL: [Self; 4] = [Self::Low, Self::Medium, Self::High, Self::Max];

    pub fn name(self) -> &'static str {
        match self {
            Self::Low => "Low",
            Self::Medium => "Medium",
            Self::High => "High",
            Self::Max => "Max",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Access {
    Look,
    Ask,
    #[default]
    Auto,
}

impl Access {
    pub const ALL: [Self; 3] = [Self::Look, Self::Ask, Self::Auto];

    pub fn name(self) -> &'static str {
        match self {
            Self::Look => "Look only",
            Self::Ask => "Ask first",
            Self::Auto => "Auto",
        }
    }
}

/// Something the message points at.
#[derive(Clone, Debug, PartialEq)]
pub struct Chip {
    pub kind: ChipKind,
    pub label: String,
    /// The start of an item, or the moment itself.
    pub frame: Option<f64>,
    /// Whose picture it shows, and at which second of it.
    pub picture: Option<(Id, f64)>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum ChipKind {
    Media(Id),
    Item(Id),
    Track(Id),
    /// Of an item, by its module.
    Effect(Id, String),
    /// Into an item.
    Transition(Id),
    Marker,
    Moment,
    /// From one frame to another.
    Range(f64, f64),
    /// Of the picture at its frame, or from there to another.
    Area(Area, Option<f64>),
    File(String),
    Image {
        /// Its media type.
        format: String,
        bytes: Arc<Vec<u8>>,
    },
    /// By its id.
    Skill(String),
    /// A template, by its id. Picking it writes its brief into the message.
    Brief(String),
    /// What a message from an earlier start of Uncut pointed at. Only its name is left.
    Earlier,
}

/// In points of the canvas.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Area {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

/// What the user had in front of them when they sent it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Place {
    pub frame: f64,
    pub selected: Option<Id>,
    /// From In to Out.
    pub marks: Option<(f64, f64)>,
    /// From the start of the first selected item to the end of the last.
    pub selection: Option<(f64, f64)>,
}

#[derive(Clone, Debug, Default)]
pub struct Message {
    pub text: String,
    pub chips: Vec<Chip>,
    pub model: String,
    pub effort: Effort,
    pub access: Access,
    pub place: Place,
}

/// How the agent works on a message.
#[derive(Clone, Debug, PartialEq)]
pub struct Manner {
    pub model: String,
    pub effort: Effort,
    pub access: Access,
}

#[derive(Clone, Debug, PartialEq)]
pub enum TurnStatus {
    Running,
    Done,
    Stopped,
    /// What happened and what to do.
    Failed(Trouble),
}

#[derive(Clone, Debug)]
pub struct Turn {
    pub id: String,
    pub agent: String,
    pub chat: String,
    pub prompt: String,
    pub chips: Vec<Chip>,
    /// Edits the user made since the turn before, a line each. The agent was told of them.
    pub by_user: Vec<String>,
    pub status: TurnStatus,
    pub pieces: Vec<Piece>,
    pub change: Option<ProjectChange>,
    pub copies: Vec<ProjectCopy>,
    pub model: String,
    pub seconds: f64,
    /// Dollars on the user's own keys.
    pub spend: f64,
}

/// In the order they came.
#[derive(Clone, Debug)]
pub enum Piece {
    Text {
        text: String,
        live: bool,
    },
    Step(Step),
    Critic(Critic),
    /// A question and what the user said.
    Answered {
        question: String,
        answer: String,
    },
    Note(Note),
}

/// Something that happened beside the answer.
#[derive(Clone, Debug, PartialEq)]
pub struct Note {
    pub text: String,
    pub offer: Option<Offer>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Offer {
    ShowPlan,
    /// Brings back the graphics that were cleaned away.
    BringBack,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StepStatus {
    Running,
    Done,
    Failed,
}

#[derive(Clone, Debug)]
pub struct Step {
    /// What was done, in plain words.
    pub done: String,
    pub status: StepStatus,
    /// Nobody knows it of a step from an earlier start of Uncut.
    pub seconds: Option<f64>,
    pub input: String,
    pub result: String,
    pub is_thinking: bool,
    /// Pictures it looked at or files it brought in.
    pub frames: Vec<(Id, f64)>,
    /// What its helper did.
    pub steps: Vec<Step>,
}

/// What a turn did to the project.
#[derive(Clone, Debug)]
pub struct ProjectChange {
    pub edits: Vec<TurnEdit>,
    pub undo: UndoState,
}

/// Another project that the turn made or changed. Its own history has the edits.
#[derive(Clone, Debug)]
pub struct ProjectCopy {
    pub dir: String,
    pub name: String,
    pub is_new: bool,
    /// A line for each thing that was done.
    pub edits: Vec<String>,
}

#[derive(Clone, Debug)]
pub struct TurnEdit {
    pub id: String,
    pub line: String,
    pub frame: Option<f64>,
    pub item: Option<Id>,
    pub is_undone: bool,
    pub undo: EditUndo,
}

#[derive(Clone, Debug, PartialEq)]
pub enum EditUndo {
    Alone,
    /// The text says why it can't be undone alone.
    Stays(String),
    /// Only with its turn.
    WithTurn,
}

#[derive(Clone, Debug, PartialEq)]
pub enum UndoState {
    Available,
    /// Later edits depend on it. The text says which.
    Blocked(String),
    /// It can't come back any more. The text says why.
    Gone(String),
    Undone,
    /// It was undone, and later edits keep it from being done again.
    RedoBlocked(String),
}

impl UndoState {
    pub fn is_undone(&self) -> bool {
        matches!(self, Self::Undone | Self::RedoBlocked(_))
    }
}

#[derive(Clone, Debug)]
pub struct Critic {
    pub status: CriticStatus,
    pub rounds: Vec<Round>,
    /// What it does now, or why it stopped.
    pub line: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CriticStatus {
    Running,
    Passed,
    ToFix,
}

#[derive(Clone, Debug)]
pub struct Round {
    pub number: usize,
    /// The section it looked at, when it wasn't the whole film.
    pub part: Option<String>,
    /// What the agent changed since the round before.
    pub fixes: Vec<Fix>,
    /// Point and score of 0 to 10.
    pub scores: Vec<(String, f64)>,
    pub findings: Vec<Finding>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fix {
    pub text: String,
    /// The critic saw it on the film.
    pub is_seen: bool,
}

#[derive(Clone, Debug)]
pub struct Finding {
    pub id: String,
    pub text: String,
    /// Where in the film.
    pub seconds: Option<f64>,
    pub picture: Option<Still>,
    pub is_required: bool,
    pub is_intended: bool,
    /// It came back after the agent said it was fixed.
    pub is_back: bool,
}

#[derive(Clone, Debug)]
pub struct Request {
    pub id: String,
    /// One sentence.
    pub text: String,
    pub kind: RequestKind,
    /// After this it counts as no.
    pub until: Option<Instant>,
}

#[derive(Clone, Debug)]
pub enum RequestKind {
    Permission {
        /// The command or address.
        target: String,
        why: Option<String>,
        /// Deleting, spending and publishing never offer it.
        can_always: bool,
    },
    /// On the user's own keys.
    Spend { dollars: f64 },
    /// A screen recording or a simulator.
    Start {
        verb: String,
        detail: String,
        /// Why it can only be refused here.
        cannot: Option<String>,
    },
    /// A large edit or a removal, a line for each change.
    Edit { lines: Vec<String> },
    /// Changes of the brand kit.
    Brand {
        kit: String,
        changes: Vec<BrandChange>,
    },
    Question {
        options: Vec<(String, String)>,
        can_choose_many: bool,
        can_write: bool,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct BrandChange {
    pub field: String,
    /// A colour starts with its number.
    pub before: Vec<String>,
    pub after: Vec<String>,
}

#[derive(Clone, Debug, Default)]
pub struct Plan {
    pub film: String,
    /// What the brief says. Empty without one.
    pub facts: Vec<Fact>,
    /// The ids of those that would help.
    pub skills: Vec<String>,
    pub beats: Vec<Beat>,
    /// The user changed the shots, and the agent follows them.
    pub is_users: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Beat {
    pub start: f64,
    pub end: f64,
    pub title: String,
    pub what: String,
    pub sound: Option<String>,
    pub picture: Option<Still>,
    /// What it is made of, as the agent wrote it.
    pub assets: Vec<String>,
}

/// A shot as the user wants it.
#[derive(Clone, Debug, PartialEq)]
pub struct EditedBeat {
    /// The shot as it was. None for a new one.
    pub of: Option<Beat>,
    pub start: f64,
    pub end: f64,
    pub title: String,
    pub what: String,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Still {
    /// A media and its second.
    Shot(Id, f64),
    File(PathBuf),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Reply {
    No,
    Yes,
    Always,
    Choices(Vec<usize>),
    Text(String),
    Skip,
}

#[derive(Clone, Debug)]
pub enum Order {
    Send {
        agent: String,
        message: Message,
    },
    /// Replaces the waiting message. None removes it.
    Queue {
        agent: String,
        text: Option<String>,
    },
    /// As the choices beside the message stand now, whatever it was written with.
    SendQueued {
        agent: String,
        manner: Manner,
    },
    Stop {
        agent: String,
    },
    StopAll,
    Reply {
        request: String,
        reply: Reply,
    },
    TakeMade(TakeMade),
    UndoTurn {
        turn: String,
        with_later: bool,
    },
    RedoTurn {
        turn: String,
    },
    UndoEdit {
        turn: String,
        edit: String,
    },
    Intended {
        turn: String,
        finding: String,
        is_intended: bool,
    },
    NewChat {
        agent: String,
    },
    ShowChat {
        agent: String,
        chat: String,
    },
    Compact {
        agent: String,
    },
    /// The brief as the user wrote it.
    Brief {
        facts: Vec<Fact>,
    },
    /// The storyboard as the user wants it.
    Storyboard {
        /// None: as they are.
        beats: Option<Vec<EditedBeat>>,
        /// What should be different.
        note: Option<String>,
    },
    /// The plugins changed, and with them the skills.
    ReadSkills,
    NewAgent {
        /// None: named after its focus.
        name: Option<String>,
        focus: Focus,
    },
    BringBack {
        turn: String,
    },
    RemoveAgent {
        agent: String,
    },
}
