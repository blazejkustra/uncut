//! What this Mac has for Uncut: the agents' programs, the keys of services, plugins, and who may
//! work on a project from outside. The service layer stands behind `Setup`.

use std::path::PathBuf;
use std::sync::Arc;

use gpui::{App, Context, Entity, Global, Task};
use tokio::sync::mpsc::unbounded_channel;
use uncut_protocol::{ARGENT_INSTALL, ARGENT_PLUGIN};

use crate::environments::{EnvironmentOrder, Environments};

/// Orders return at once. What they change comes to the watcher.
pub trait Setup: Send + Sync {
    /// Calls `tell` with the state now and after every change, from any thread.
    fn watch(&self, tell: Box<dyn Fn(Arc<SetupState>) + Send + Sync>);
    fn order(&self, order: SetupOrder);
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct SetupState {
    pub programs: Vec<Program>,
    pub keys: Vec<ServiceKey>,
    pub usage: Usage,
    /// None in a build that agents from outside can't reach.
    pub outside: Option<OutsideAgents>,
    pub environments: Environments,
    pub plugins: Vec<Plugin>,
    /// The folder of the plugin that was made last.
    pub made_plugin: Option<PathBuf>,
    /// Why the last order wasn't done.
    pub problem: Option<Problem>,
    /// Nobody has been through the first start on this Mac.
    pub is_first_start: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Problem {
    pub text: String,
    /// The order that would be done if the user says it once more.
    pub anyway: Option<SetupOrder>,
}

impl Problem {
    pub fn new(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            anyway: None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProgramKind {
    /// One of these is enough.
    Agent,
    Tool,
    /// Uncut does without it.
    Extra,
}

#[derive(Clone, Debug, PartialEq)]
pub enum ProgramState {
    Ready(String),
    SignedOut,
    Missing,
    Checking,
    /// It is here, and why nobody knows more.
    Unsure(String),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Program {
    pub id: &'static str,
    pub name: &'static str,
    pub kind: ProgramKind,
    /// What it is for.
    pub about: &'static str,
    pub state: ProgramState,
    /// Its command runs in a window of Terminal.
    pub is_in_terminal: bool,
    /// Where it can be had.
    pub page: &'static str,
    /// What to run in a terminal to have it.
    install: &'static str,
    sign_in: Option<&'static str>,
}

const PROGRAMS: [Program; 4] = [
    Program {
        id: "claude",
        name: "Claude Code",
        kind: ProgramKind::Agent,
        about: "Works with a Claude plan, an API key or a cloud provider.",
        state: ProgramState::Checking,
        is_in_terminal: false,
        page: "https://claude.com/claude-code",
        install: "curl -fsSL https://claude.ai/install.sh | bash",
        sign_in: Some("claude auth login"),
    },
    Program {
        id: "codex",
        name: "Codex",
        kind: ProgramKind::Agent,
        about: "Works with a ChatGPT plan or an OpenAI key.",
        state: ProgramState::Checking,
        is_in_terminal: false,
        page: "https://developers.openai.com/codex",
        install: "npm install -g @openai/codex",
        sign_in: Some("codex login"),
    },
    Program {
        id: "ffmpeg",
        name: "FFmpeg",
        kind: ProgramKind::Tool,
        about: "Reads footage, draws its pictures and helps with exports.",
        state: ProgramState::Checking,
        is_in_terminal: false,
        page: "https://ffmpeg.org/download.html",
        install: "brew install ffmpeg",
        sign_in: None,
    },
    Program {
        id: "whisper",
        name: "whisper.cpp",
        kind: ProgramKind::Extra,
        about: "Writes down what is said, so that you and the agent can cut by words.",
        state: ProgramState::Checking,
        is_in_terminal: false,
        page: "https://github.com/ggml-org/whisper.cpp",
        install: "brew install whisper-cpp",
        sign_in: None,
    },
];

/// Of the plugin that records devices.
const ARGENT: Program = Program {
    id: "argent",
    name: "Argent",
    kind: ProgramKind::Extra,
    about: "Records apps in simulators and on phones.",
    state: ProgramState::Checking,
    is_in_terminal: false,
    page: "https://github.com/software-mansion/argent",
    install: ARGENT_INSTALL,
    sign_in: None,
};

impl Program {
    /// All that Uncut works with, before anybody has looked for them.
    pub fn all() -> Vec<Self> {
        PROGRAMS.to_vec()
    }

    /// The one that this plugin needs, for as long as the plugin is on.
    pub fn of_plugin(plugin: &str) -> Option<Self> {
        (plugin == ARGENT_PLUGIN).then_some(ARGENT)
    }

    /// The command that helps now.
    pub fn command(&self) -> Option<&'static str> {
        match self.state {
            ProgramState::Missing => Some(self.install),
            ProgramState::SignedOut => self.sign_in,
            _ => None,
        }
    }
}

/// The key itself never comes back.
#[derive(Clone, Debug, PartialEq)]
pub struct ServiceKey {
    pub id: &'static str,
    pub name: &'static str,
    pub gives: &'static str,
    pub is_stored: bool,
    /// It is gone when Uncut quits.
    pub is_only_kept_open: bool,
    /// About the service's terms.
    pub note: Option<String>,
}

/// `Debug` leaves it out.
#[derive(Clone, PartialEq)]
pub struct Secret(pub String);

impl std::fmt::Debug for Secret {
    fn fmt(&self, to: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        to.write_str("Secret")
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Usage {
    pub is_sent: bool,
    pub are_crashes_sent: bool,
    /// Why it can't be turned on here.
    pub locked: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct OutsideAgents {
    pub are_let_in: bool,
    pub url: String,
    pub token: String,
}

#[derive(Clone, Debug, PartialEq)]
pub enum PluginState {
    BuiltIn,
    On,
    /// Its files are here and nothing of it runs.
    Off,
    /// In the catalog.
    Offered,
    Installing,
    Broken(String),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Plugin {
    pub id: String,
    pub name: String,
    pub author: String,
    pub version: String,
    pub about: String,
    /// Its icon as a data address, in one colour.
    pub icon: Option<String>,
    pub state: PluginState,
    pub terms: Terms,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Adds {
    TextLooks,
    Components,
    ColourLooks,
    Effects,
    Checks,
    Skills,
    Tools,
}

impl Adds {
    pub fn title(self) -> &'static str {
        match self {
            Self::TextLooks => "Text looks",
            Self::Components => "Components",
            Self::ColourLooks => "Colour looks",
            Self::Effects => "Effects",
            Self::Checks => "Checks",
            Self::Skills => "Teaches",
            Self::Tools => "Tools",
        }
    }

    /// As one of them and as more.
    pub fn counted(self) -> (&'static str, &'static str) {
        match self {
            Self::TextLooks => ("text look", "text looks"),
            Self::Components => ("component", "components"),
            Self::ColourLooks => ("colour look", "colour looks"),
            Self::Effects => ("effect", "effects"),
            Self::Checks => ("check", "checks"),
            Self::Skills => ("skill", "skills"),
            Self::Tools => ("tool for the agent", "tools for the agent"),
        }
    }
}

/// All that a yes to a plugin is for, as it is shown. It goes back with the yes, and the yes counts
/// for nothing else.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Terms {
    /// What it may do, a sentence each.
    pub asks: Vec<String>,
    /// The program it starts, then its arguments.
    pub command: Vec<String>,
    pub capabilities: Vec<String>,
    /// The names of what it adds, never without one.
    pub adds: Vec<(Adds, Vec<String>)>,
    pub warnings: Vec<String>,
    pub folder: String,
    /// Where Uncut got it, with the branch and the commit.
    pub from: Option<String>,
    /// Of the texts of the skills.
    pub skills_hash: Option<String>,
    /// Of everything together.
    pub fingerprint: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum SetupOrder {
    CheckPrograms,
    /// Runs the command that helps a program now, in a window of Terminal.
    RunInTerminal(&'static str),
    /// The first start is behind the user.
    FinishFirstStart,
    StoreKey {
        service: &'static str,
        key: Secret,
    },
    ForgetKey(&'static str),
    SendUsage(bool),
    SendCrashes(bool),
    LetIn(bool),
    NewToken,
    Environment(EnvironmentOrder),
    /// Copies one of the catalog here. Nothing of it runs yet.
    GetPlugin(String),
    /// From a folder or the address of a git repository. Nothing of it runs yet.
    InstallPlugin {
        source: String,
        branch: Option<String>,
        /// It may take the place of one that is part of Uncut.
        replaces: bool,
    },
    /// The user said yes to exactly these terms.
    AllowPlugin {
        id: String,
        terms: Box<Terms>,
    },
    /// Writes one to change into a new folder. It isn't added yet.
    MakePlugin {
        name: String,
        author: String,
        has_tool: bool,
        into: PathBuf,
    },
    StopPlugin(String),
    RemovePlugin(String),
}

/// The state as all windows see it.
pub struct Machine {
    setup: Arc<dyn Setup>,
    state: Arc<SetupState>,
    /// Another window shows the first start.
    was_offered: bool,
    _news: Task<()>,
}

struct Shared(Entity<Machine>);

impl Global for Shared {}

pub fn install(setup: Arc<dyn Setup>, cx: &mut App) {
    let machine = gpui::AppContext::new(cx, |cx| Machine::new(setup, cx));
    cx.set_global(Shared(machine));
}

pub fn machine(cx: &App) -> Entity<Machine> {
    cx.global::<Shared>().0.clone()
}

pub fn order(what: SetupOrder, cx: &App) {
    machine(cx).read(cx).order(what);
}

impl Machine {
    fn new(setup: Arc<dyn Setup>, cx: &mut Context<Self>) -> Self {
        let (tell, mut news) = unbounded_channel();
        setup.watch(Box::new(move |state| {
            tell.send(state).ok();
        }));
        let task = cx.spawn(async move |this, cx| {
            while let Some(state) = news.recv().await {
                let took = this.update(cx, |this, cx| {
                    this.state = state;
                    cx.notify();
                });
                if took.is_err() {
                    return;
                }
            }
        });
        Self {
            setup,
            state: Arc::default(),
            was_offered: false,
            _news: task,
        }
    }

    pub fn state(&self) -> &Arc<SetupState> {
        &self.state
    }

    fn order(&self, order: SetupOrder) {
        self.setup.order(order);
    }

    /// Whether this is the first start and no window has shown it yet. It says so once.
    pub fn take_first_start(&mut self) -> bool {
        self.state.is_first_start && !std::mem::replace(&mut self.was_offered, true)
    }

    /// The agent's program that is ready, or what is missing.
    pub fn agent(&self) -> Result<&'static str, Lack> {
        let agents = || {
            let programs = self.state.programs.iter();
            programs.filter(|it| it.kind == ProgramKind::Agent)
        };
        let is_ready = |it: &&Program| matches!(it.state, ProgramState::Ready(_));
        if let Some(ready) = agents().find(is_ready) {
            return Ok(ready.name);
        }
        let signed_out = agents().find(|it| it.state == ProgramState::SignedOut);
        Err(match signed_out {
            Some(program) => Lack::SignIn(program.name),
            None if agents().any(|it| is_open(&it.state)) => Lack::Unknown,
            None => Lack::Program,
        })
    }
}

fn is_open(state: &ProgramState) -> bool {
    matches!(state, ProgramState::Checking | ProgramState::Unsure(_))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lack {
    Program,
    SignIn(&'static str),
    /// It is still being looked for.
    Unknown,
}
