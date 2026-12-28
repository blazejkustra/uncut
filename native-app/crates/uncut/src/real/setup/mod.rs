//! What this Mac has for Uncut, through the services of the open windows.

mod environments;
mod outside;
mod plugins;
mod terminal;

use std::io;
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use tokio::runtime::Runtime;
use uncut_media::trouble;
use uncut_protocol::{
    Client, InstallPlugin, KeyInfo, KeyProvider, KeyStorage, KeysList, KeysRemove, KeysSet, Method,
    Nothing, PluginsApprove, PluginsCatalog, PluginsDisable, PluginsEnable, PluginsInstall,
    PluginsList, PluginsRevoke, PluginsUninstall, Refusal, SetKey, SetTelemetry, SetupAsked,
    SetupCheck, SetupCheckNow, SetupComplete, SetupStatus, TelemetrySource, TelemetryState,
    WhichKey, WhichPlugin, call,
};
use uncut_server::outside::{Gateway, OutsideDoor};
use uncut_server::{Starter, write_starter};
use uncut_ui::setup::{
    PluginState, Problem, Program, ProgramKind, ProgramState, ServiceKey, Setup, SetupOrder,
    SetupState, Usage,
};

use super::{Windows, shipped_programs};

type Tell = Arc<dyn Fn(Arc<SetupState>) + Send + Sync>;

/// In the order in which they show, with what each gives.
const SERVICES: [(&str, KeyProvider, &str); 4] = [
    ("openai", KeyProvider::OpenAi, "Pictures and voices"),
    ("google", KeyProvider::Google, "Pictures and videos"),
    (
        "elevenlabs",
        KeyProvider::ElevenLabs,
        "Voices, music and sound effects",
    ),
    ("freesound", KeyProvider::Freesound, "Recorded sounds"),
];

const NO_WINDOW: &str = "Open a window of Uncut first.";

/// Clones share what is known.
#[derive(Clone)]
pub struct Mac(Arc<Shared>);

struct Shared {
    windows: Arc<Windows>,
    runtime: Runtime,
    state: Mutex<SetupState>,
    tell: Mutex<Option<Tell>>,
    is_known: Mutex<bool>,
    door: OutsideDoor,
    gateway: Mutex<Option<Gateway>>,
}

const LOOKS_AGAIN_AFTER: Duration = Duration::from_secs(4);
/// Ten minutes, for a slow download.
const LOOKS_AT_MOST: usize = 150;

fn state_of(check: SetupCheck, kind: ProgramKind) -> ProgramState {
    let shipped = shipped_programs().zip(check.path.as_ref());
    let word = match shipped {
        Some((folder, path)) if Path::new(path).starts_with(&folder) => "Comes with Uncut, version",
        _ => "Version",
    };
    let version = || check.version.map(|version| format!("{word} {version}"));
    match check.status {
        SetupStatus::Ready if kind == ProgramKind::Agent => ProgramState::Ready(check.detail),
        SetupStatus::Ready => ProgramState::Ready(version().unwrap_or("Ready".to_string())),
        SetupStatus::NeedsLogin => ProgramState::SignedOut,
        SetupStatus::Missing => ProgramState::Missing,
        SetupStatus::Warning | SetupStatus::Error => ProgramState::Unsure(check.detail),
    }
}

fn provider(id: &str) -> Option<KeyProvider> {
    let known = SERVICES.iter().find(|it| it.0 == id);
    known.map(|it| it.1)
}

fn keys(infos: &[KeyInfo]) -> Vec<ServiceKey> {
    let keys = SERVICES.iter().filter_map(|(id, provider, gives)| {
        let info = infos.iter().find(|it| it.provider == *provider)?;
        Some(ServiceKey {
            id,
            name: name_of(*provider),
            gives,
            is_stored: info.set,
            is_only_kept_open: info.storage == KeyStorage::Memory,
            note: info.note.clone(),
        })
    });
    keys.collect()
}

fn usage(state: TelemetryState) -> Usage {
    let locked = match state.source {
        TelemetrySource::DoNotTrack => Some("Off because DO_NOT_TRACK is set."),
        TelemetrySource::Env => Some("Off because UNCUT_TELEMETRY is set to off."),
        _ if !state.configured => Some("This build has nowhere to send it to."),
        TelemetrySource::Settings | TelemetrySource::Default => None,
    };
    Usage {
        is_sent: state.enabled && locked.is_none(),
        are_crashes_sent: state.crashes && locked.is_none(),
        locked: locked.map(str::to_string),
    }
}

fn name_of(provider: KeyProvider) -> &'static str {
    match provider {
        KeyProvider::OpenAi => "OpenAI",
        KeyProvider::Google => "Google",
        KeyProvider::ElevenLabs => "ElevenLabs",
        KeyProvider::Freesound => "Freesound",
    }
}

impl Mac {
    pub fn new(windows: Arc<Windows>) -> std::io::Result<Self> {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .thread_name("setup")
            .enable_all()
            .build()?;
        let state = SetupState {
            programs: Program::all(),
            usage: usage(windows.telemetry.state()),
            ..SetupState::default()
        };
        let door = OutsideDoor::in_folder(&windows.data_folder);
        Ok(Self(Arc::new(Shared {
            windows,
            runtime,
            state: Mutex::new(state),
            tell: Mutex::default(),
            is_known: Mutex::default(),
            door,
            gateway: Mutex::default(),
        })))
    }

    fn state(&self) -> MutexGuard<'_, SetupState> {
        self.0.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn gateway(&self) -> MutexGuard<'_, Option<Gateway>> {
        self.0
            .gateway
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    fn change(&self, change: impl FnOnce(&mut SetupState)) {
        let mut state = self.state();
        change(&mut state);
        let tell = self.0.tell.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(tell) = tell.as_ref() {
            tell(Arc::new(state.clone()));
        }
    }

    /// Asks the newest window's service about one program. None without a window.
    async fn look_at(&self, id: &str) -> Option<ProgramState> {
        let client = self.0.windows.clients().pop()?;
        let only = Some(vec![id.to_string()]);
        let rows = call::<SetupCheckNow>(&client, SetupAsked { only }).await;
        let found = match rows {
            Ok(rows) => rows.into_iter().next(),
            Err(refusal) => return Some(ProgramState::Unsure(refusal.message)),
        }?;
        let kind = self.state().programs.iter().find(|it| it.id == id)?.kind;
        Some(state_of(found, kind))
    }

    fn found(&self, id: &str, state: ProgramState) {
        self.change(|setup| {
            if let Some(program) = setup.programs.iter_mut().find(|it| it.id == id) {
                program.state = state;
            }
        });
    }

    /// Each program shows as soon as it answers.
    fn check(&self) {
        let mut ids = Vec::new();
        self.change(|setup| {
            for program in &mut setup.programs {
                program.state = ProgramState::Checking;
                ids.push(program.id);
            }
        });
        self.look_for(ids);
    }

    fn look_for(&self, ids: Vec<&'static str>) {
        for id in ids {
            let mac = self.clone();
            self.0.runtime.spawn(async move {
                if let Some(state) = mac.look_at(id).await {
                    mac.found(id, state);
                }
            });
        }
    }

    /// Runs the command that helps a program, and looks until it has helped.
    fn run_in_terminal(&self, id: &'static str) {
        let program = self.state().programs.iter().find(|it| it.id == id).cloned();
        let Some((program, command)) = program.and_then(|it| Some((it.clone(), it.command()?)))
        else {
            return;
        };
        if let Some(server) = self.0.windows.name_in_use() {
            let words = format!("Run this on {server}, then check again: {command}");
            self.change(|setup| setup.problem = Some(Problem::new(words)));
            return;
        }
        let opens = !self.0.windows.is_driven;
        let ran = terminal::run(&self.0.windows.data_folder, program.name, command, opens);
        let was_followed = program.is_in_terminal;
        self.change(|setup| {
            setup.problem = ran.as_ref().err().map(|error| {
                Problem::new(format!(
                    "The command couldn't be run in Terminal: {}.",
                    trouble::reason(error)
                ))
            });
            if let Some(program) = setup.programs.iter_mut().find(|it| it.id == id) {
                program.is_in_terminal = ran.is_ok();
            }
        });
        if ran.is_ok() && !was_followed {
            let mac = self.clone();
            let before = program.state;
            self.0
                .runtime
                .spawn(async move { mac.follow(id, &before).await });
        }
    }

    async fn follow(&self, id: &'static str, before: &ProgramState) {
        for _ in 0..LOOKS_AT_MOST {
            tokio::time::sleep(LOOKS_AGAIN_AFTER).await;
            match self.look_at(id).await {
                Some(state) if state == *before => {}
                Some(state) => {
                    self.found(id, state);
                    break;
                }
                None => break,
            }
        }
        self.change(|setup| {
            let mut programs = setup.programs.iter_mut();
            if let Some(program) = programs.find(|it| it.id == id) {
                program.is_in_terminal = false;
            }
        });
    }

    /// A driven app shows the first start only to a test that asks for it.
    fn look_for_first_start(&self) {
        let is_wanted =
            !self.0.windows.is_driven || std::env::var_os("UNCUT_FIRST_START").is_some();
        let mac = self.clone();
        self.0.runtime.spawn(async move {
            let client = mac.0.windows.clients().pop();
            let is_here = mac.0.windows.in_use().is_none();
            let Some(client) = client.filter(|_| is_wanted && is_here) else {
                return;
            };
            let state = call::<uncut_protocol::SetupState>(&client, Nothing {}).await;
            if state.is_ok_and(|state| !state.onboarded) {
                mac.change(|setup| setup.is_first_start = true);
            }
        });
    }

    fn finish_first_start(&self) {
        if !std::mem::take(&mut self.state().is_first_start) {
            return;
        }
        self.once::<SetupComplete>(Nothing {});
    }

    /// Another computer has other programs.
    fn look_again(&self) {
        *self
            .0
            .is_known
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = false;
    }

    /// Everything, for the first window. The next ones find it known.
    fn look_once(&self) {
        let is_known = std::mem::replace(
            &mut *self
                .0
                .is_known
                .lock()
                .unwrap_or_else(PoisonError::into_inner),
            true,
        );
        if !is_known {
            self.check();
            self.look_for_first_start();
        }
        self.read();
    }

    /// The keys and plugins as the newest window has them.
    fn read(&self) {
        let mac = self.clone();
        self.0.runtime.spawn(async move { mac.read_now().await });
    }

    async fn read_now(&self) {
        let Some(client) = self.0.windows.clients().pop() else {
            return;
        };
        let (infos, here, catalog) = tokio::join!(
            call::<KeysList>(&client, Nothing {}),
            call::<PluginsList>(&client, Nothing {}),
            call::<PluginsCatalog>(&client, Nothing {}),
        );
        let mut new = Vec::new();
        self.change(|state| {
            if let Ok(infos) = infos {
                state.keys = keys(&infos);
            }
            if let (Ok(here), Ok(catalog)) = (here, catalog) {
                state.plugins = plugins::all(&here, &catalog);
                new = plugins::follow_programs(state);
            }
        });
        self.look_for(new);
    }

    /// Every window has a service, and all of them have to know.
    fn everywhere<M: Method>(&self, input: impl Fn() -> M::Input + Send + 'static) {
        self.work(async move |clients| {
            for client in clients {
                call::<M>(&client, input()).await?;
            }
            Ok(())
        });
    }

    fn once<M: Method>(&self, input: M::Input) {
        self.work(async move |clients| {
            let Some(client) = clients.last() else {
                return Ok(());
            };
            call::<M>(client, input).await.map(|_| ())
        });
    }

    fn work<F>(&self, work: impl FnOnce(Vec<Arc<dyn Client>>) -> F)
    where
        F: Future<Output = Result<(), Refusal>> + Send + 'static,
    {
        self.work_or(work, |_| None);
    }

    /// Does an order, says why when it can't be done, and reads everything again.
    fn work_or<F>(
        &self,
        work: impl FnOnce(Vec<Arc<dyn Client>>) -> F,
        anyway: impl FnOnce(&Refusal) -> Option<SetupOrder> + Send + 'static,
    ) where
        F: Future<Output = Result<(), Refusal>> + Send + 'static,
    {
        let clients = self.0.windows.clients();
        if clients.is_empty() {
            return self.change(|state| state.problem = Some(Problem::new(NO_WINDOW)));
        }
        self.change(|state| state.problem = None);
        let (mac, work) = (self.clone(), work(clients));
        self.0.runtime.spawn(async move {
            let refusal = work.await.err();
            mac.read_now().await;
            if let Some(refusal) = refusal {
                let problem = Problem {
                    anyway: anyway(&refusal),
                    text: refusal.message,
                };
                mac.change(|state| state.problem = Some(problem));
            }
        });
    }

    fn send(&self, asked: SetTelemetry) {
        let kept = self.0.windows.telemetry.set(asked);
        self.change(|state| match kept {
            Ok(now) => state.usage = usage(now),
            Err(error) => {
                state.problem = Some(Problem::new(format!(
                    "That wasn't saved: {}.",
                    error.reason()
                )))
            }
        });
    }

    fn install(&self, source: String, branch: Option<String>, replaces: bool) {
        let again = SetupOrder::InstallPlugin {
            source: source.clone(),
            branch: branch.clone(),
            replaces: true,
        };
        let input = InstallPlugin {
            source,
            git_ref: branch,
            replace_bundled: replaces.then_some(true),
        };
        let work = async move |clients: Vec<Arc<dyn Client>>| {
            let Some(client) = clients.last() else {
                return Ok(());
            };
            call::<PluginsInstall>(client, input).await.map(|_| ())
        };
        self.work_or(work, |refusal| {
            (refusal.reason == "replaces-bundled").then_some(again)
        });
    }

    fn make(&self, starter: Starter, author: &str, name: &str, into: &Path) {
        let made = write_starter(starter, author, name, into);
        self.change(|state| match made {
            Ok(folder) => {
                state.problem = None;
                state.made_plugin = Some(folder);
            }
            Err(problem) => state.problem = Some(Problem::new(not_made(&problem, into))),
        });
    }

    fn get(&self, id: String) {
        self.change(|state| {
            if let Some(plugin) = state.plugins.iter_mut().find(|it| it.id == id) {
                plugin.state = PluginState::Installing;
            }
        });
        self.once::<PluginsEnable>(WhichPlugin { id });
    }

    /// A copy from the catalog goes back there.
    fn remove(&self, id: String) {
        let which = WhichPlugin { id: id.clone() };
        let work = async move |clients: Vec<Arc<dyn Client>>| {
            let Some(client) = clients.last() else {
                return Ok(());
            };
            let catalog = call::<PluginsCatalog>(client, Nothing {}).await?;
            let is_of_catalog = catalog.plugins.iter().any(|it| it.id == id && it.enabled);
            match is_of_catalog {
                true => call::<PluginsDisable>(client, which).await.map(|_| ()),
                false => call::<PluginsUninstall>(client, which).await.map(|_| ()),
            }
        };
        self.work(work);
    }
}

fn not_made(problem: &io::Error, into: &Path) -> String {
    let into = into.display();
    match problem.kind() {
        io::ErrorKind::AlreadyExists => format!("{into} has a folder for that plugin already."),
        io::ErrorKind::NotFound => format!("There is no folder {into}."),
        io::ErrorKind::InvalidInput => "Its name and its maker need letters in them.".to_string(),
        _ => format!("The plugin wasn't made: {problem}."),
    }
}

impl Setup for Mac {
    fn watch(&self, tell: Box<dyn Fn(Arc<SetupState>) + Send + Sync>) {
        *self.0.tell.lock().unwrap_or_else(PoisonError::into_inner) = Some(tell.into());
        self.read_environments();
        self.open_door_again();
        let mac = Arc::downgrade(&self.0);
        self.0.windows.when_connected(move || {
            if let Some(shared) = mac.upgrade() {
                Self(shared).look_once();
            }
        });
    }

    fn order(&self, order: SetupOrder) {
        match order {
            SetupOrder::CheckPrograms => self.check(),
            SetupOrder::RunInTerminal(id) => self.run_in_terminal(id),
            SetupOrder::FinishFirstStart => self.finish_first_start(),
            SetupOrder::StoreKey { service, key } => {
                let Some(provider) = provider(service) else {
                    return;
                };
                self.everywhere::<KeysSet>(move || SetKey {
                    provider,
                    key: key.0.clone(),
                });
            }
            SetupOrder::ForgetKey(service) => {
                if let Some(provider) = provider(service) {
                    self.everywhere::<KeysRemove>(move || WhichKey { provider });
                }
            }
            SetupOrder::GetPlugin(id) => self.get(id),
            SetupOrder::InstallPlugin {
                source,
                branch,
                replaces,
            } => self.install(source, branch, replaces),
            SetupOrder::MakePlugin {
                name,
                author,
                has_tool,
                into,
            } => {
                let starter = match has_tool {
                    true => Starter::Tool,
                    false => Starter::Pack,
                };
                self.make(starter, &author, &name, &into);
            }
            SetupOrder::AllowPlugin { id, terms } => {
                self.once::<PluginsApprove>(plugins::approval(id, *terms));
            }
            SetupOrder::StopPlugin(id) => self.once::<PluginsRevoke>(WhichPlugin { id }),
            SetupOrder::RemovePlugin(id) => self.remove(id),
            SetupOrder::SendUsage(on) => self.send(SetTelemetry {
                enabled: Some(on),
                ..SetTelemetry::default()
            }),
            SetupOrder::SendCrashes(on) => self.send(SetTelemetry {
                crashes: Some(on),
                ..SetTelemetry::default()
            }),
            SetupOrder::Environment(order) => self.order_environment(order),
            SetupOrder::LetIn(lets_in) => self.let_in(lets_in),
            SetupOrder::NewToken => self.renew_token(),
        }
    }
}
