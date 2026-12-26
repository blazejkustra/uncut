//! What this Mac has for Uncut: the agents' programs, the keys of services, plugins, and who may
//! work on a project from outside. The service layer will stand behind `Setup`.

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
    pub outside: OutsideAgents,
    pub plugins: Vec<Plugin>,
    /// Why the last order wasn't done.
    pub problem: Option<String>,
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
}

#[derive(Clone, Debug, PartialEq)]
pub struct Program {
    pub id: &'static str,
    pub name: &'static str,
    pub kind: ProgramKind,
    pub state: ProgramState,
    /// Where it can be had.
    pub page: &'static str,
}

/// The key itself never comes back.
#[derive(Clone, Debug, PartialEq)]
pub struct ServiceKey {
    pub id: &'static str,
    pub name: &'static str,
    pub gives: &'static str,
    pub is_stored: bool,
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
    /// What it may do, a sentence each.
    pub asks: Vec<String>,
    pub state: PluginState,
}

#[derive(Clone, Debug, PartialEq)]
pub enum SetupOrder {
    CheckPrograms,
    StoreKey { service: &'static str, key: String },
    ForgetKey(&'static str),
    SendUsage(bool),
    LetIn(bool),
    NewToken,
    AllowPlugin(String),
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

    pub fn order(&self, order: SetupOrder) {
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
            None if agents().any(|it| it.state == ProgramState::Checking) => Lack::Unknown,
            None => Lack::Program,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lack {
    Program,
    SignIn(&'static str),
    /// It is still being looked for.
    Unknown,
}
