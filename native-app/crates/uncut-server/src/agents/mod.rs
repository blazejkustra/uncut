//! The agents of the open project, as methods.

mod client;
mod desk;
pub(crate) mod download;
mod media;
mod module_rows;
mod shaders;
mod studio;
mod watch;
mod workshop;

use std::io;
use std::path::PathBuf;
use std::sync::Arc;
use std::thread::JoinHandle;

use tokio::runtime::Handle;
use tokio::sync::Notify;
use uncut_agent::environment::{Environment, Variables};
use uncut_agent::hosts::Hosts;
use uncut_agent::{Agents, BRIDGE_ARGUMENT, BridgeProgram, Options, TurnRefusal};
use uncut_protocol::agent::{AgentState, EditAt, TurnAt};
use uncut_protocol::{Answer, ProjectSnapshot};
use uncut_store::session::Snapshot;

use self::client::LateClient;
use self::desk::OpenProject;
use self::studio::Studio;
use self::watch::Watch;
use self::workshop::Shop;
use crate::analyses::{Analyses, ForAgents};
use crate::copies::Copies;
use crate::refusals;
use crate::service::{Core, Desk, Events, Hub, Order, ProjectThread, Shown};

pub(crate) struct Start<'a> {
    pub data_folder: PathBuf,
    pub version: &'a str,
    /// Calls `run_as_mcp_bridge` first.
    pub bridge: PathBuf,
    pub variables: Variables,
    pub project: ProjectThread,
    pub shown: Arc<Shown>,
    pub order: &'a Arc<Order>,
    pub runtime: &'a Handle,
    pub analyses: &'a Arc<Analyses>,
    pub copies: &'a Arc<Copies>,
}

pub(crate) struct AgentDesk {
    pub agents: Agents,
    states: Arc<Hub<Option<AgentState>>>,
    client: Arc<LateClient>,
}

impl AgentDesk {
    /// Its tools have the methods of Uncut once `connect` was called.
    pub fn start(start: Start<'_>) -> io::Result<(Self, JoinHandle<()>)> {
        let states = Hub::new(start.order, None);
        let client = Arc::<LateClient>::default();
        let analyzer = ForAgents::new(
            start.analyses,
            (start.runtime, start.copies),
            &start.variables,
        );
        let desk = OpenProject::new(Arc::clone(&start.shown), start.project);
        let options = Options {
            data_folder: start.data_folder,
            graphic_libraries: None,
            bridge: BridgeProgram {
                program: start.bridge,
                arguments: vec![BRIDGE_ARGUMENT.to_string()],
            },
            environment: Environment::new(start.variables, start.version),
        };
        let told = Arc::clone(&states);
        let studio = Studio::new(Arc::clone(&client));
        let shop = Shop {
            client: Arc::clone(&client),
            studio: studio.clone(),
        };
        let hosts = Hosts {
            frames: Some(Arc::new(studio.clone())),
            graphics: Some(Arc::new(studio)),
            analyzer: Some(Arc::new(analyzer)),
            generators: Some(client.clone()),
            media: Some(client.clone()),
            exports: Some(client.clone()),
            skills: Some(client.clone()),
            workshop: Some(Arc::new(shop)),
            ..Hosts::new(Arc::new(desk), client.clone())
        };
        let (agents, thread) = Agents::start(
            options,
            hosts,
            start.runtime.clone(),
            Box::new(move |state| told.set(state)),
        )?;
        start.runtime.spawn(follow(start.shown, agents.clone()));
        let desk = Self {
            agents,
            states,
            client,
        };
        Ok((desk, thread))
    }

    pub fn connect(&self, core: &Arc<Core>) {
        self.client.connect(core);
    }

    pub fn states(&self) -> &Arc<Hub<Option<AgentState>>> {
        &self.states
    }

    pub fn watch(&self, wake: Arc<Notify>) -> Box<dyn Events> {
        Box::new(Watch::new(self.states.listen(wake)))
    }
}

async fn follow(shown: Arc<Shown>, agents: Agents) {
    let wake = Arc::new(Notify::new());
    let snapshots = shown.snapshots.listen(Arc::clone(&wake));
    loop {
        wake.notified().await;
        if snapshots.newest().is_some() {
            agents.project_changed().await;
        }
    }
}

pub(crate) fn undo_turn(core: &Arc<Core>, at: TurnAt) -> Answer<ProjectSnapshot> {
    settled(core, core.agents.agents.undo_turn(at.turn_id))
}

pub(crate) fn undo_edit(core: &Arc<Core>, at: EditAt) -> Answer<ProjectSnapshot> {
    settled(core, core.agents.agents.undo_edit(at))
}

pub(crate) fn redo_turn(core: &Arc<Core>, at: TurnAt) -> Answer<ProjectSnapshot> {
    settled(core, core.agents.agents.redo_turn(at.turn_id))
}

/// The project as the turn's undo or redo leaves it.
fn settled(
    core: &Arc<Core>,
    changed: Answer<Result<Snapshot, TurnRefusal>>,
) -> Answer<ProjectSnapshot> {
    let core = Arc::clone(core);
    Box::pin(async move {
        match changed.await? {
            Ok(_) => core.project.ask(Desk::snapshot).await,
            Err(TurnRefusal::Agent(refusal)) => Err(refusal),
            Err(TurnRefusal::Session(error)) => Err(refusals::of_session(error)),
        }
    })
}
