//! What this Mac has for Uncut: the agents' programs, the keys of services, plugins, and who may
//! work on a project from outside. The service layer stands behind `Setup`.

use std::sync::Arc;

use gpui::{App, Context, Entity, Global, Task};
use tokio::sync::mpsc::unbounded_channel;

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
    pub plugins: Vec<Plugin>,
    /// Why the last order wasn't done.
    pub problem: Option<Problem>,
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
    pub state: ProgramState,
    /// Where it can be had.
    pub page: &'static str,
    /// What to run in a terminal to have it, and to sign in to it.
    pub commands: Option<Commands>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Commands {
    pub install: &'static str,
    pub sign_in: &'static str,
}

impl Program {
    /// The command that helps now.
    pub fn command(&self) -> Option<&'static str> {
        let commands = self.commands?;
        match self.state {
            ProgramState::Missing => Some(commands.install),
            ProgramState::SignedOut => Some(commands.sign_in),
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
    pub state: PluginState,
    pub terms: Terms,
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
    /// What it teaches the agents.
    pub skills: Vec<String>,
    pub tools: Vec<String>,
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
    StoreKey {
        service: &'static str,
        key: Secret,
    },
    ForgetKey(&'static str),
    SendUsage(bool),
    LetIn(bool),
    NewToken,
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
    StopPlugin(String),
    RemovePlugin(String),
}

/// The state as all windows see it.
pub struct Machine {
    setup: Arc<dyn Setup>,
    state: Arc<SetupState>,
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
            _news: task,
        }
    }

    pub fn state(&self) -> &Arc<SetupState> {
        &self.state
    }

    fn order(&self, order: SetupOrder) {
        self.setup.order(order);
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
