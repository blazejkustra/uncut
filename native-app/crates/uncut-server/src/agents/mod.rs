//! The agents of the open project, as methods.

mod client;
mod desk;
pub(crate) mod download;
mod formats;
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
use uncut_agent::hosts::{Edit, Hosts, TellTurnEnd, Workshop as _};
use uncut_agent::{Agents, BRIDGE_ARGUMENT, BridgeProgram, Cards, Options, TurnRefusal, checks_of};
use uncut_protocol::agent::{AgentState, EditAt, TurnAt};
use uncut_protocol::{Answer, ProjectChecks, ProjectSnapshot, Refusal};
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
use crate::telemetry::{self, Telemetry};

pub(crate) struct Start<'a> {
    pub data_folder: PathBuf,
    pub version: &'a str,
    /// Calls `run_as_mcp_bridge` first.
    pub bridge: PathBuf,
    pub variables: Variables,
    pub cards: Cards,
    pub project: ProjectThread,
    pub shown: Arc<Shown>,
    pub order: &'a Arc<Order>,
    pub runtime: &'a Handle,
    pub analyses: &'a Arc<Analyses>,
    pub copies: &'a Arc<Copies>,
    pub telemetry: Telemetry,
}

pub(crate) struct AgentDesk {
    pub agents: Agents,
    states: Arc<Hub<Option<AgentState>>>,
    client: Arc<LateClient>,
    shop: Arc<Shop>,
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
            cards: start.cards,
        };
        let told = Arc::clone(&states);
        let studio = Studio::new(Arc::clone(&client));
        let shop = Arc::new(Shop {
            client: Arc::clone(&client),
            studio: studio.clone(),
        });
        let telemetry = start.telemetry;
        let turn_ended: TellTurnEnd = Arc::new(move |turn| {
            for event in telemetry::turned(turn) {
                telemetry.tell(event);
            }
        });
        let hosts = Hosts {
            frames: Some(Arc::new(studio.clone())),
            graphics: Some(Arc::new(studio)),
            analyzer: Some(Arc::new(analyzer)),
            generators: Some(client.clone()),
            media: Some(client.clone()),
            exports: Some(client.clone()),
            formats: Some(client.clone()),
            skills: Some(client.clone()),
            workshop: Some(shop.clone()),
            turn_ended: Some(turn_ended),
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
            shop,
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

/// Checks the open project as an agent's `project_check` does.
pub(crate) fn check_project(core: &Arc<Core>) -> Answer<ProjectChecks> {
    let shop = Arc::clone(&core.agents.shop);
    let core = Arc::clone(core);
    Box::pin(async move {
        let shown = Arc::clone(&core.shown);
        let open = core.project.ask(move |_| Ok(shown.project())).await?;
        let open = open.ok_or_else(refusals::no_project)?;
        let folder = open.folder.clone();
        let skills = crate::brand::active_skills(&core).await?;
        let asked = core.off_the_loop(move || Ok(checks_of(&folder, &skills)));
        let asked = asked.await?;
        let edit = Edit {
            folder: open.folder,
            revision: open.revision,
            project: open.project,
        };
        let found = shop.check(edit, asked).await?;
        serde_json::from_value(found).map_err(|error| Refusal::new("io", error.to_string()))
    })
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
