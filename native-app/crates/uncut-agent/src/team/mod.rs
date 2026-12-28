//! The agents of the open project. One thread has them: every call, every line of an agent's
//! program and every alarm is a job for it, done in order.

mod alarms;
mod asks;
mod budgets;
mod cards;
mod claude;
mod client_edits;
mod codex;
mod compose;
mod copies;
mod end;
mod late;
mod load;
mod member;
mod outside;
mod permits;
mod plans;
mod prepare;
mod publish;
mod reading;
mod reviews;
mod roster;
mod save;
mod send;
mod sessions;
mod start;
mod stop;
mod takes;
mod times;
mod tools;
mod undo;

use std::collections::HashMap;
use std::io;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use tokio::runtime::Handle;
use tokio::sync::{mpsc, oneshot};
use uncut_protocol::agent::{AgentPlan, AgentState};
use uncut_protocol::{Answer, ProjectSkillsAsk, Refusal};

use crate::bridge::Socket;
use crate::claude_skills::{self, ClaudeSkill, InstalledPlugin};
use crate::environment::Environment;
use crate::hosts::{Hosts, ProjectView};
use crate::message::names::Names;
use crate::refusals;
use crate::session::{BridgeProgram, Session, SessionId};
use crate::usage::KnownWindows;
use alarms::{Alarm, Alarms};
pub use asks::{Asks, Cards};
pub(crate) use budgets::{EXPORTS, EXPORTS_OF_A_PART, MOST_SPENT};
pub use cards::{CardAnswer, Patience, Verdict};
pub use client_edits::{ByFolder, ClientEdits};
use member::Member;
pub use member::Reviewed;
use outside::Outside;
pub use plans::{PlanPart, PlanSaved};
pub use reviews::Rounds;
use times::Times;
pub use tools::ToolCaller;
use undo::EditFacts;
pub use undo::TurnRefusal;

/// Past this, callers are told that Uncut is busy, and agents wait.
const MOST_WAITING: usize = 256;

type Job = Box<dyn FnOnce(&mut Team) + Send>;
/// Takes every new state.
pub type Publisher = Box<dyn Fn(Option<AgentState>) + Send>;

pub struct Options {
    /// Uncut's own data.
    pub data_folder: PathBuf,
    /// The graphic libraries that come with Uncut.
    pub graphic_libraries: Option<PathBuf>,
    pub bridge: BridgeProgram,
    pub environment: Environment,
    pub cards: Cards,
}

/// The agents, for everyone who asks something of them.
#[derive(Clone)]
pub struct Agents {
    jobs: mpsc::Sender<Message>,
    shared: Arc<Shared>,
}

enum Message {
    Job(Job),
    Stop,
}

/// What needs no turn on the thread.
struct Shared {
    runtime: Handle,
    options: Options,
    hosts: Hosts,
    times: Times,
    socket: Socket,
    /// Claude Code's plugins as it listed them last, and when.
    plugins: tokio::sync::Mutex<Option<(Instant, PathBuf, Vec<InstalledPlugin>)>>,
}

/// The thread's own.
struct Team {
    agents: Agents,
    shared: Arc<Shared>,
    loaded: Option<Loaded>,
    /// Those that are closing too, until their programs have ended.
    sessions: HashMap<SessionId, Session>,
    last_session: SessionId,
    alarms: Alarms,
    outside: Outside,
    windows: KnownWindows,
    /// The installed Claude Code doesn't know these options.
    refuses_thinking: bool,
    refuses_fresh_prompt: bool,
    publisher: Publisher,
}

struct Loaded {
    view: ProjectView,
    plan: Arc<AgentPlan>,
    members: Vec<Member>,
    names: Option<Arc<Names>>,
    facts: EditFacts,
}

impl Agents {
    pub fn start(
        options: Options,
        hosts: Hosts,
        runtime: Handle,
        publisher: Publisher,
    ) -> io::Result<(Self, JoinHandle<()>)> {
        let (jobs, waiting) = mpsc::channel(MOST_WAITING);
        let shared = Arc::new(Shared {
            times: Times::of(options.environment.own()),
            socket: Socket::open(&runtime)?,
            runtime,
            options,
            hosts,
            plugins: tokio::sync::Mutex::default(),
        });
        let agents = Self { jobs, shared };
        agents
            .shared
            .socket
            .serve(&agents.shared.runtime, agents.clone());
        let asked = agents.clone();
        agents.shared.runtime.spawn(async move {
            asked.shared.options.environment.ask_shell().await;
        });
        agents
            .shared
            .runtime
            .spawn(crate::session::folder::clean_up());
        let team = Team {
            agents: agents.clone(),
            shared: Arc::clone(&agents.shared),
            loaded: None,
            sessions: HashMap::new(),
            last_session: 0,
            alarms: Alarms::default(),
            outside: Outside::default(),
            windows: KnownWindows::new(),
            refuses_thinking: false,
            refuses_fresh_prompt: false,
            publisher,
        };
        let thread = std::thread::Builder::new()
            .name("uncut-agents".to_string())
            .spawn(move || team.run(waiting))?;
        Ok((agents, thread))
    }

    /// The skills of the user's Claude Code for a project, and the project's own that wait for a yes.
    pub async fn claude_skills(
        &self,
        project: Option<&Path>,
    ) -> (Vec<ClaudeSkill>, Option<ProjectSkillsAsk>) {
        let plugins = self.shared.plugins_known();
        self.shared.skills_with(plugins, project).await
    }

    /// Keeps the user's answer for the project's skills as they were shown. False when they changed.
    pub async fn answer_project_skills(
        &self,
        project: &Path,
        key: &str,
        load: bool,
    ) -> io::Result<bool> {
        let project = project.canonicalize()?;
        let asked = self.shared.skills_with(Vec::new(), Some(&project)).await.1;
        if asked.is_none_or(|asked| asked.key != key) {
            return Ok(false);
        }
        let data_folder = &self.shared.options.data_folder;
        claude_skills::answer(data_folder, &project, key, load).map(|()| true)
    }

    /// Ends every agent's program. The thread ends after it.
    pub fn stop(&self) {
        self.shared.socket.close();
        let jobs = self.jobs.clone();
        self.shared.runtime.block_on(async move {
            let _ = jobs.send(Message::Stop).await;
        });
    }

    /// Asks at once, so that answers awaited later still keep their order.
    fn ask<T: Send + 'static>(
        &self,
        job: impl FnOnce(&mut Team) -> Result<T, Refusal> + Send + 'static,
    ) -> Answer<T> {
        let (tell, answer) = oneshot::channel();
        let job: Job = Box::new(move |team| {
            let _ = tell.send(job(team));
        });
        let refused = match self.jobs.try_send(Message::Job(job)) {
            Ok(()) => None,
            Err(mpsc::error::TrySendError::Full(_)) => Some(refusals::overloaded()),
            Err(mpsc::error::TrySendError::Closed(_)) => Some(refusals::closing()),
        };
        Box::pin(async move {
            match refused {
                Some(refusal) => Err(refusal),
                None => answer.await.unwrap_or_else(|_| Err(refusals::closing())),
            }
        })
    }

    /// Waits for a place in the queue. For what may not be lost.
    async fn tell(&self, job: impl FnOnce(&mut Team) + Send + 'static) {
        let _ = self.jobs.send(Message::Job(Box::new(job))).await;
    }

    /// The same with an answer. None when the agents have stopped.
    async fn wait_for<T: Send + 'static>(
        &self,
        job: impl FnOnce(&mut Team) -> T + Send + 'static,
    ) -> Option<T> {
        let (tell, answer) = oneshot::channel();
        self.tell(move |team| {
            let _ = tell.send(job(team));
        })
        .await;
        answer.await.ok()
    }

    /// The project changed, or another one is open, or none.
    pub async fn project_changed(&self) {
        self.tell(|team| {
            team.look();
            team.renew_notes();
            team.publish();
        })
        .await;
    }
}

impl Team {
    fn run(mut self, mut jobs: mpsc::Receiver<Message>) {
        let runtime = self.shared.runtime.clone();
        loop {
            while let Some(alarm) = self.alarms.take_due(Instant::now()) {
                self.guarded(|team| team.ring(alarm));
            }
            let next = self.alarms.next();
            let message = runtime.block_on(async {
                match next {
                    Some(at) => tokio::time::timeout_at(at.into(), jobs.recv()).await.ok(),
                    None => Some(jobs.recv().await),
                }
            });
            match message {
                None => {}
                Some(Some(Message::Job(job))) => self.guarded(job),
                Some(None | Some(Message::Stop)) => break,
            }
        }
        self.kill_all();
    }

    /// A job that fails with a panic ends the agents' programs. The chats are read again.
    fn guarded(&mut self, job: impl FnOnce(&mut Self)) {
        if catch_unwind(AssertUnwindSafe(|| job(self))).is_err() {
            tracing::error!("the agents had to be stopped after an error of Uncut's own");
            self.kill_all();
            self.loaded = None;
            self.alarms = Alarms::default();
        }
    }

    fn ring(&mut self, alarm: Alarm) {
        match alarm {
            Alarm::Publish => self.publish(),
            Alarm::Idle(session) => self.close_idle(session),
            Alarm::Kill(session) => self.kill(session),
            Alarm::Handshake(session) => self.give_up_handshake(session),
            Alarm::Interrupt(session) => self.close(session, true),
            Alarm::Card(card) => self.card_timed_out(&card),
            Alarm::Outside => self.end_outside_turn(),
        }
    }

    fn set_alarm(&mut self, after: Duration, alarm: Alarm) {
        self.alarms.set(Instant::now() + after, alarm);
    }

    fn member(&self, agent: &str) -> Option<&Member> {
        self.loaded
            .as_ref()?
            .members
            .iter()
            .find(|member| member.info.id == agent)
    }

    fn member_mut(&mut self, agent: &str) -> Option<&mut Member> {
        self.loaded
            .as_mut()?
            .members
            .iter_mut()
            .find(|member| member.info.id == agent)
    }
}
