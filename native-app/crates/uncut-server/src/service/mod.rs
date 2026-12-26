//! What the window, the headless server and agents ask of the open project and its media.

mod desk;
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
use uncut_media::tools::Tools;
use uncut_model::Modules;
use uncut_protocol::{Answer, Client, Refusal};
use uncut_store::{Projects, Recents};

pub(crate) use desk::{Desk, OpeningId, Shown, ShownProject};
pub(crate) use hub::{Events, Hub, Order};
pub(crate) use project_thread::ProjectThread;

use crate::analyses::{self, Analyses};
use crate::exports::Exports;
use crate::imports::Imports;
use crate::refusals;

const WORKERS: usize = 4;
const BLOCKING_WORKERS: usize = 8;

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
    /// The program that makes exports: one that calls `run_as_export_worker` first.
    pub export_worker: PathBuf,
    /// Another server for the speech models, with the same file names.
    pub speech_model_address: Option<String>,
}

/// The service layer of one running Uncut. Dropping it closes the open project.
pub struct Service {
    core: Arc<Core>,
    runtime: Option<Runtime>,
    threads: Vec<JoinHandle<()>>,
}

/// What the methods work with.
pub(crate) struct Core {
    pub version: String,
    pub project: ProjectThread,
    pub shown: Arc<Shown>,
    pub imports: Imports,
    pub exports: Arc<Exports>,
    pub runtime: Handle,
    pub analyses: Arc<Analyses>,
}

impl Core {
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
            version: env!("CARGO_PKG_VERSION").to_string(),
            tools_path: std::env::var_os("PATH").unwrap_or_default(),
            export_worker: std::env::current_exe().unwrap_or_default(),
            speech_model_address: std::env::var("UNCUT_WHISPER_MODEL_URL")
                .ok()
                .filter(|address| !address.is_empty()),
        }
    }
}

impl Service {
    pub fn start(options: Options) -> io::Result<Self> {
        let runtime = Builder::new_multi_thread()
            .worker_threads(WORKERS)
            .max_blocking_threads(BLOCKING_WORKERS)
            .thread_name("uncut-service")
            .enable_all()
            .build()?;
        let order = Arc::<Order>::default();
        let shown = Arc::new(Shown::new(Hub::new(&order, None)));
        let recents = Recents::in_folder(&options.data_folder);
        let projects = Projects::new(options.modules, recents);
        let (project, project_thread) = ProjectThread::start(projects, Arc::clone(&shown))?;
        let tools = Tools::find_in(&options.tools_path);
        let (exports, export_thread) = Exports::start(
            tools.clone(),
            &options.tools_path,
            options.export_worker,
            &order,
        )?;
        let analyses = Analyses::start(analyses::Start {
            data_folder: &options.data_folder,
            tools: tools.clone(),
            tools_path: options.tools_path,
            model_address: options.speech_model_address,
            exports: Arc::clone(exports.jobs()),
            shown: Arc::clone(&shown),
            order: &order,
        });
        analyses.follow(&shown, exports.jobs(), runtime.handle());
        let (imports, import_thread) = Imports::start(tools, &order, project.clone())?;
        let core = Core {
            version: options.version,
            project,
            shown,
            imports,
            exports,
            runtime: runtime.handle().clone(),
            analyses,
        };
        Ok(Self {
            core: Arc::new(core),
            runtime: Some(runtime),
            threads: vec![project_thread, import_thread, export_thread],
        })
    }

    /// Asks this service without a socket and without JSON.
    pub fn client(&self) -> Arc<dyn Client> {
        Arc::new(local::LocalClient::new(Arc::clone(&self.core)))
    }

    /// Makes the analyses that run stand still while playback needs the computer.
    pub fn hold_analyses(&self, is_held: bool) {
        self.core.analyses.hold_for_playback(is_held);
    }

    pub(crate) fn block_on<T>(&self, work: impl Future<Output = T>) -> T {
        self.core.runtime.block_on(work)
    }

    pub(crate) fn core(&self) -> &Arc<Core> {
        &self.core
    }
}

impl Drop for Service {
    fn drop(&mut self) {
        self.core.analyses.stop();
        self.core.exports.stop();
        self.core.imports.stop();
        self.core.project.stop();
        for thread in self.threads.drain(..) {
            if thread.join().is_err() {
                tracing::error!("a thread of the service had panicked");
            }
        }
        if let Some(runtime) = self.runtime.take() {
            runtime.shutdown_timeout(Duration::from_millis(100));
        }
    }
}
