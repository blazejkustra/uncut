//! What the window, the headless server and agents ask of the open project and its media.

mod desk;
mod elsewhere;
mod history;
mod hub;
mod local;
mod project_thread;
mod watch;

use std::ffi::OsString;
use std::io;
use std::path::PathBuf;
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::Duration;

use tokio::runtime::{Builder, Handle, Runtime};
use tokio::time::timeout;
use uncut_agent::Cards;
use uncut_agent::environment::Variables;
use uncut_core::release::VERSION;
use uncut_media::capture::Recorder;
use uncut_media::tools::Tools;
use uncut_model::Modules;
use uncut_plugins::generators::{Addresses, Keys};
use uncut_plugins::{Places, Plugins};
use uncut_protocol::{
    AnalysisPhase, Answer, Client, GeneratePhase, ImportJob, ImportPhase, LinkPhase, Refusal,
};
use uncut_store::{Projects, Recents};

pub(crate) use desk::{Desk, OpeningId, Reshaped, Shown, ShownMedia, ShownProject};
pub(crate) use hub::{Events, Hub, Listener, Order};
pub(crate) use local::LocalClient;
pub(crate) use project_thread::ProjectThread;

use crate::agents::{self, AgentDesk};
use crate::analyses::{self, Analyses};
use crate::capture::{self, Captures};
use crate::copies::{self, Copies};
use crate::exports::{self, Drawer, Exports};
use crate::footage::Footage;
use crate::footage_search::FootageIndex;
use crate::generate::{self, KeyPlace, Making};
use crate::heard_sounds::HeardSounds;
use crate::imports::Imports;
use crate::library_pictures::LibraryPictures;
use crate::link_imports::LinkImports;
use crate::liveness;
use crate::outside::own::Clients;
use crate::plugins::{self, Programs};
use crate::recent_media::RecentMediaIndex;
use crate::refusals;
use crate::sounds::{self, SoundPlaces, Sounds};
use crate::telemetry::Telemetry;
use crate::uploads::Uploads;
use crate::voices::{self, Voices};

const WORKERS: usize = 4;
const BLOCKING_WORKERS: usize = 8;
const LONGEST_LAST_TAKE: Duration = Duration::from_secs(5);

/// What a service is started with.
#[derive(Clone, Debug)]
pub struct Options {
    /// Where the recent projects are kept.
    pub data_folder: PathBuf,
    pub modules: Arc<Modules>,
    /// Shown to clients.
    pub version: String,
    /// Where ffmpeg and ffprobe are looked for.
    pub tools_path: OsString,
    /// The program that makes exports and draws small copies: one that calls `run_as_export_worker`
    /// first.
    pub export_worker: PathBuf,
    /// Whether heavy footage gets small copies for playback.
    pub makes_small_copies: bool,
    /// Another server for the speech models, with the same file names.
    pub speech_model_address: Option<String>,
    /// Another server for the offline voice's model, with the same file names.
    pub voice_model_address: Option<String>,
    /// The program between an agent and Uncut's tools: one that calls `run_as_mcp_bridge` first.
    pub agent_bridge: PathBuf,
    /// The environment that the agents' programs are found and started with.
    pub agent_variables: Variables,
    /// Where the user answers the cards of agents.
    pub cards: Cards,
    /// Records the screen for agents when there is no window.
    pub recorder: Option<Arc<dyn Recorder>>,
    pub plugin_places: Places,
    /// Skills of plugins that this run does without.
    pub skills_off: Vec<String>,
    /// Where the services that generate are.
    pub service_addresses: Addresses,
    /// Where the user's keys for them are kept.
    pub key_place: KeyPlace,
    pub sound_places: SoundPlaces,
    /// None for a service that tells nobody anything.
    pub telemetry: Option<Telemetry>,
}

/// The service layer of one running Uncut. Dropping it closes the open project.
pub struct Service {
    core: Arc<Core>,
    footage: Footage,
    runtime: Option<Runtime>,
    agents: Option<JoinHandle<()>>,
    threads: Vec<JoinHandle<()>>,
}

/// What the methods work with.
pub(crate) struct Core {
    pub version: String,
    pub data_folder: PathBuf,
    pub project: ProjectThread,
    pub shown: Arc<Shown>,
    pub imports: Imports,
    pub exports: Arc<Exports>,
    pub analyses: Arc<Analyses>,
    pub copies: Arc<Copies>,
    pub agents: AgentDesk,
    pub clients: Clients,
    pub plugins: Arc<Plugins>,
    pub making: Arc<Making>,
    pub sounds: Arc<Sounds>,
    pub recent_media: Arc<RecentMediaIndex>,
    pub footage: Arc<FootageIndex>,
    pub captures: Arc<Captures>,
    pub links: Arc<LinkImports>,
    pub programs: Arc<Programs>,
    pub tools: Tools,
    pub uploads: Uploads,
    pub material: Footage,
    pub voices: Arc<Voices>,
    pub telemetry: Telemetry,
    pub runtime: Handle,
}

impl Core {
    /// Whether something runs that outlives the call that began it, and needs the open project.
    pub fn has_jobs(&self) -> bool {
        let is_importing =
            |job: &ImportJob| !matches!(job.phase, ImportPhase::Done | ImportPhase::Failed);
        exports::is_busy(&self.exports.jobs().now())
            || self.imports.jobs().now().iter().any(is_importing)
            || self
                .making
                .jobs()
                .now()
                .iter()
                .any(|job| matches!(job.phase, GeneratePhase::Running | GeneratePhase::Importing))
            || self
                .links
                .jobs()
                .now()
                .iter()
                .any(|job| matches!(job.phase, LinkPhase::Running | LinkPhase::Importing))
            || self
                .analyses
                .jobs
                .now()
                .iter()
                .any(|job| matches!(job.phase, AnalysisPhase::Queued | AnalysisPhase::Running))
    }

    /// Does what may take a while away from the threads that answer.
    pub fn off_the_loop<T: Send + 'static>(
        &self,
        work: impl FnOnce() -> Result<T, Refusal> + Send + 'static,
    ) -> Answer<T> {
        let working = self.runtime.spawn_blocking(work);
        Box::pin(async move { working.await.map_err(|_| refusals::closing())? })
    }

    /// The same with the project as the edits asked before leave it.
    pub fn with_project<T: Send + 'static>(
        &self,
        no_project: fn() -> Refusal,
        work: impl FnOnce(ShownProject) -> Result<T, Refusal> + Send + 'static,
    ) -> Answer<T> {
        let shown = Arc::clone(&self.shown);
        let open = self.project.ask(move |_| Ok(shown.project()));
        let runtime = self.runtime.clone();
        Box::pin(async move {
            let open = open.await?.ok_or_else(no_project)?;
            let working = runtime.spawn_blocking(move || work(open));
            working.await.map_err(|_| refusals::closing())?
        })
    }
}

impl Options {
    pub fn new(data_folder: impl Into<PathBuf>, modules: Arc<Modules>) -> Self {
        Self {
            data_folder: data_folder.into(),
            modules,
            version: VERSION.to_string(),
            tools_path: std::env::var_os("PATH").unwrap_or_default(),
            export_worker: std::env::current_exe().unwrap_or_default(),
            makes_small_copies: std::env::var_os("UNCUT_PROXIES")
                .is_none_or(|asked| asked != "off"),
            speech_model_address: address("UNCUT_WHISPER_MODEL_URL"),
            voice_model_address: address("UNCUT_REVERB_MODEL_URL"),
            agent_bridge: std::env::current_exe().unwrap_or_default(),
            agent_variables: Variables::of_this_process(),
            cards: Cards::InWindow,
            recorder: None,
            plugin_places: plugin_places(),
            skills_off: skills_off(),
            service_addresses: Addresses::default(),
            key_place: KeyPlace::of_this_process(),
            sound_places: SoundPlaces::default(),
            telemetry: None,
        }
    }
}

fn address(variable: &str) -> Option<String> {
    let address = std::env::var(variable).ok();
    address.filter(|address| !address.is_empty())
}

/// `UNCUT_SKILLS_OFF="motion-film,sound-design"` shows what they are worth.
fn skills_off() -> Vec<String> {
    let listed = std::env::var("UNCUT_SKILLS_OFF").unwrap_or_default();
    let names = listed.split(',').map(str::trim);
    names
        .filter(|name| !name.is_empty())
        .map(str::to_owned)
        .collect()
}

/// The folders that development and tests name in place of the usual ones.
fn plugin_places() -> Places {
    let folder = |name| {
        let folder = std::env::var_os(name).filter(|folder| !folder.is_empty());
        folder.map(PathBuf::from)
    };
    Places {
        extra: folder("UNCUT_PLUGINS_DIR").into_iter().collect(),
        bundled: folder("UNCUT_BUNDLED_PLUGINS_DIR"),
        catalog: folder("UNCUT_PLUGIN_CATALOG_DIR"),
    }
}

impl Service {
    pub fn start(options: Options) -> io::Result<Self> {
        let data_folder = options.data_folder.clone();
        let telemetry = options.telemetry;
        let telemetry = telemetry.unwrap_or_else(|| Telemetry::nowhere(&data_folder));
        let runtime = Builder::new_multi_thread()
            .worker_threads(WORKERS)
            .max_blocking_threads(BLOCKING_WORKERS)
            .thread_name("uncut-service")
            .enable_all()
            .build()?;
        let order = Arc::<Order>::default();
        let shown = Arc::new(Shown::new(Hub::new(&order, None), Hub::new(&order, None)));
        let recents = Recents::in_folder(&options.data_folder);
        let projects = Projects::new(Arc::clone(&options.modules), recents);
        let projects = match &options.cards {
            Cards::InWindow => projects,
            Cards::Nowhere(_) => projects.giving_way(),
        };
        let programs = Arc::new(Programs::new(
            options.agent_variables.clone(),
            &options.version,
        ));
        let plugins = plugins::start(
            &options.data_folder,
            options.plugin_places,
            &options.modules,
            &programs,
            options.skills_off,
        );
        let (project, project_thread) = ProjectThread::start(projects, Arc::clone(&shown))?;
        let tools = Tools::find_in(&options.tools_path);
        let (copies, copy_threads) = Copies::start(copies::Start {
            tools: tools.clone(),
            worker: options.export_worker.clone(),
            shown: Arc::clone(&shown),
            order: &order,
            makes_small: options.makes_small_copies,
        })?;
        let drawer = Drawer {
            program: options.export_worker.clone(),
            tools: tools.clone(),
        };
        let voice_worker = options.export_worker.clone();
        let (exports, export_thread) = Exports::start(
            Arc::clone(&copies),
            tools.clone(),
            options.export_worker,
            &order,
            telemetry.clone(),
        )?;
        let analyses = Analyses::start(analyses::Start {
            data_folder: &options.data_folder,
            tools: tools.clone(),
            model_address: options.speech_model_address,
            exports: Arc::clone(exports.jobs()),
            shown: Arc::clone(&shown),
            order: &order,
        });
        analyses.follow(&shown, exports.jobs(), runtime.handle());
        copies.finds_shots_with(analyses.queue.clone());
        copies.follow(exports.jobs(), runtime.handle());
        let footage = Footage::new(Arc::clone(&shown), Arc::clone(&copies), tools.clone());
        let index = FootageIndex::start(
            &options.data_folder,
            &analyses,
            &shown,
            tools.clone(),
            &order,
        )?;
        let index = Arc::new(index);
        index.follow(&analyses, runtime.handle());
        let recent_media = RecentMediaIndex::new(&options.data_folder, Arc::clone(&shown));
        let links = LinkImports::new(Arc::clone(&plugins), Arc::clone(&programs), &order);
        let voices = Voices::start(voices::Start {
            data_folder: &options.data_folder,
            model_address: options.voice_model_address,
            tools: tools.clone(),
            worker: voice_worker,
            analyses: Arc::clone(&analyses),
            plugins: &plugins,
            order: &order,
        });
        let captures = Captures::new(
            &plugins,
            Arc::clone(&programs),
            tools.clone(),
            project.clone(),
            options.recorder,
        );
        capture::keep_for_its_users(&plugins, &options.data_folder, runtime.handle());
        let keys = options.key_place.store();
        let sounds = Sounds::new(sounds::Start {
            data_folder: &options.data_folder,
            places: options.sound_places,
            keys: Keys::new(Arc::clone(&keys)),
            tools: tools.clone(),
            clock: sounds::clock(),
        });
        let making = Making::start(generate::Start {
            plugins: Arc::clone(&plugins),
            programs: Arc::clone(&programs),
            addresses: options.service_addresses,
            keys,
            tools: tools.clone(),
            drawer,
            project: project.clone(),
            order: &order,
        });
        let (imports, import_thread) = Imports::start(tools.clone(), &order, project.clone())?;
        let (agents, agent_thread) = AgentDesk::start(agents::Start {
            data_folder: options.data_folder,
            version: &options.version,
            bridge: options.agent_bridge,
            variables: options.agent_variables,
            cards: options.cards,
            project: project.clone(),
            shown: Arc::clone(&shown),
            order: &order,
            runtime: runtime.handle(),
            analyses: &analyses,
            copies: &copies,
            telemetry: telemetry.clone(),
        })?;
        let uploads = Uploads::new(Arc::clone(&shown));
        let core = Arc::new(Core {
            data_folder,
            version: options.version,
            project,
            shown,
            imports,
            exports,
            analyses,
            copies,
            agents,
            clients: Clients::default(),
            plugins,
            making,
            sounds: Arc::new(sounds),
            recent_media: Arc::new(recent_media),
            footage: index,
            captures,
            links,
            programs,
            tools,
            uploads,
            material: footage.clone(),
            voices,
            telemetry,
            runtime: runtime.handle().clone(),
        });
        core.agents.connect(&core);
        let mut threads = vec![project_thread, import_thread, export_thread];
        threads.extend(copy_threads);
        Ok(Self {
            core,
            footage,
            runtime: Some(runtime),
            agents: Some(agent_thread),
            threads,
        })
    }

    /// Asks this service without a socket and without JSON.
    pub fn client(&self) -> Arc<dyn Client> {
        Arc::new(LocalClient::new(Arc::clone(&self.core)))
    }

    /// The files, pictures and peaks of the open project's media.
    pub fn footage(&self) -> Footage {
        self.footage.clone()
    }

    /// The files of the library's sounds, to hear them before they are used.
    pub fn heard_sounds(&self) -> HeardSounds {
        HeardSounds::new(Arc::clone(&self.core.sounds), self.core.runtime.clone())
    }

    /// The pictures of recent media and of moments in footage.
    pub fn library_pictures(&self) -> LibraryPictures {
        let (recent, footage) = (&self.core.recent_media, &self.core.footage);
        let runtime = self.core.runtime.clone();
        LibraryPictures::new(Arc::clone(recent), Arc::clone(footage), runtime)
    }

    /// Makes the analyses that run and the copies that are made stand still while playback needs the
    /// computer.
    pub fn hold_analyses(&self, is_held: bool) {
        self.core.analyses.hold_for_playback(is_held);
        self.core.copies.hold_for_playback(is_held);
    }

    pub(crate) fn block_on<T>(&self, work: impl Future<Output = T>) -> T {
        self.core.runtime.block_on(work)
    }

    /// Writes down when the service is slow to answer, and now and then that it lives.
    pub(crate) fn watch_liveness(&self) {
        self.core
            .runtime
            .spawn(liveness::watch(Arc::downgrade(&self.core)));
    }

    pub(crate) fn core(&self) -> &Arc<Core> {
        &self.core
    }
}

fn join(thread: JoinHandle<()>) {
    if thread.join().is_err() {
        tracing::error!("a thread of the service had panicked");
    }
}

impl Drop for Service {
    fn drop(&mut self) {
        // The agents save their chats through the project's thread, so it has to outlive theirs.
        self.core.agents.agents.stop();
        self.agents.take().into_iter().for_each(join);
        self.core.making.stop();
        self.core.voices.cancel();
        self.core.links.stop();
        self.block_on(self.core.plugins.stop());
        self.core.links.clear();
        self.core.footage.indexer.close();
        self.core.analyses.stop();
        self.core.exports.stop();
        self.core.copies.stop();
        self.core.imports.stop();
        self.core.project.stop();
        self.threads.drain(..).for_each(join);
        let recorder_at_work = Arc::clone(&self.core.captures.recorder_at_work);
        let recorder_rests =
            async { timeout(LONGEST_LAST_TAKE, recorder_at_work.write_owned()).await };
        let _recorder_rests = self.block_on(recorder_rests);
        if let Some(runtime) = self.runtime.take() {
            runtime.shutdown_timeout(Duration::from_millis(100));
        }
    }
}
