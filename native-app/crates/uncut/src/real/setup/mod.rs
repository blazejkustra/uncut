//! What this Mac has for Uncut, through the services of the open windows.

mod plugins;
mod programs;
mod tools;

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use tokio::runtime::Runtime;
use uncut_agent::environment::{Environment, Variables};
use uncut_protocol::{
    Client, InstallPlugin, KeyInfo, KeyProvider, KeyStorage, KeysList, KeysRemove, KeysSet, Method,
    Nothing, PluginsApprove, PluginsCatalog, PluginsDisable, PluginsEnable, PluginsInstall,
    PluginsList, PluginsRevoke, PluginsUninstall, Refusal, SetKey, WhichKey, WhichPlugin, call,
};
use uncut_ui::setup::{
    Commands, PluginState, Problem, Program, ProgramKind, ProgramState, ServiceKey, Setup,
    SetupOrder, SetupState,
};

use super::Windows;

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
    environment: Environment,
    runtime: Runtime,
    state: Mutex<SetupState>,
    tell: Mutex<Option<Tell>>,
}

fn program(id: &'static str) -> Program {
    let (name, kind, page, commands) = match id {
        "claude" => (
            "Claude Code",
            ProgramKind::Agent,
            "https://claude.com/claude-code",
            Some(Commands {
                install: "curl -fsSL https://claude.ai/install.sh | bash",
                sign_in: "claude auth login",
            }),
        ),
        "codex" => (
            "Codex",
            ProgramKind::Agent,
            "https://developers.openai.com/codex",
            Some(Commands {
                install: "npm install -g @openai/codex",
                sign_in: "codex login",
            }),
        ),
        _ => (
            "FFmpeg",
            ProgramKind::Tool,
            "https://ffmpeg.org/download.html",
            None,
        ),
    };
    Program {
        id,
        name,
        kind,
        state: ProgramState::Checking,
        page,
        commands,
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
            programs: ["claude", "codex", "ffmpeg"].map(program).into(),
            ..SetupState::default()
        };
        Ok(Self(Arc::new(Shared {
            windows,
            environment: Environment::new(Variables::of_this_process(), env!("CARGO_PKG_VERSION")),
            runtime,
            state: Mutex::new(state),
            tell: Mutex::default(),
        })))
    }

    fn state(&self) -> MutexGuard<'_, SetupState> {
        self.0.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn change(&self, change: impl FnOnce(&mut SetupState)) {
        let mut state = self.state();
        change(&mut state);
        let tell = self.0.tell.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(tell) = tell.as_ref() {
            tell(Arc::new(state.clone()));
        }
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
        self.change(|setup| {
            for program in &mut setup.programs {
                program.state = ProgramState::Checking;
            }
        });
        let mac = self.clone();
        self.0.runtime.spawn_blocking(move || {
            mac.found("ffmpeg", tools::ffmpeg());
        });
        let mac = self.clone();
        self.0.runtime.spawn(async move {
            mac.0.environment.ask_shell().await;
            let claude = async {
                let state = programs::claude(&mac.0.environment).await;
                mac.found("claude", state);
            };
            let codex = async {
                let state = programs::codex(&mac.0.environment).await;
                mac.found("codex", state);
            };
            tokio::join!(claude, codex);
        });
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
        self.change(|state| {
            if let Ok(infos) = infos {
                state.keys = keys(&infos);
            }
            if let (Ok(here), Ok(catalog)) = (here, catalog) {
                state.plugins = plugins::all(&here, &catalog);
            }
        });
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

impl Setup for Mac {
    fn watch(&self, tell: Box<dyn Fn(Arc<SetupState>) + Send + Sync>) {
        *self.0.tell.lock().unwrap_or_else(PoisonError::into_inner) = Some(tell.into());
        self.check();
        let mac = Arc::downgrade(&self.0);
        self.0.windows.when_connected(move || {
            if let Some(shared) = mac.upgrade() {
                Self(shared).read();
            }
        });
    }

    fn order(&self, order: SetupOrder) {
        match order {
            SetupOrder::CheckPrograms => self.check(),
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
            SetupOrder::AllowPlugin { id, terms } => {
                self.once::<PluginsApprove>(plugins::approval(id, *terms));
            }
            SetupOrder::StopPlugin(id) => self.once::<PluginsRevoke>(WhichPlugin { id }),
            SetupOrder::RemovePlugin(id) => self.remove(id),
            SetupOrder::SendUsage(_) | SetupOrder::LetIn(_) | SetupOrder::NewToken => {}
        }
    }
}
