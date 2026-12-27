//! The voices of the offline voiceover. The model's files are downloaded with the first use, and
//! nothing is uploaded.

mod catalogue;
mod cloning;
mod files;
mod order;
mod provider;
mod store;
#[cfg(target_os = "macos")]
mod worker;

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use tokio_util::sync::CancellationToken;
use uncut_media::Cancel;
use uncut_media::tools::Tools;
use uncut_plugins::Plugins;
use uncut_protocol::{
    Answer, CloneVoice, Refusal, VoiceInfo, VoiceJob, VoicePhase, VoiceStarted, VoicesState,
};
use uuid::Uuid;

use self::cloning::Recording;
use self::files::VoiceFiles;
use self::provider::ReverbTools;
use self::store::VoiceStore;
#[cfg(target_os = "macos")]
pub(crate) use self::worker::run_as_voice_worker;
use crate::analyses::Analyses;
use crate::refusals;
use crate::service::{Core, Hub, Order, ShownProject};

/// What the user confirms before a voice is cloned.
const CONSENT: &str = "I have the right to use this voice";
const PLUGIN: &str = "reverb.tts";
const NEEDS_A_MAC: &str = "The offline voice needs a Mac with an Apple chip.";

/// Why there is no voice, or no sound of it.
#[derive(Clone, Debug, PartialEq, Eq)]
enum NoVoice {
    Cancelled,
    NoProject,
    /// The request can't be done as it is.
    Refused(String),
    Failed(String),
}

impl NoVoice {
    fn message(self) -> String {
        match self {
            Self::Cancelled => "Cancelled.".to_owned(),
            Self::NoProject => "Open a project first, or pick a file.".to_owned(),
            Self::Refused(why) | Self::Failed(why) => why,
        }
    }

    fn into_refusal(self) -> Refusal {
        let reason = match &self {
            Self::NoProject => "no-project",
            Self::Refused(_) => "bad-request",
            Self::Cancelled | Self::Failed(_) => "failed",
        };
        refusals::of_voice(reason, self.message())
    }
}

pub(crate) struct Voices {
    store: VoiceStore,
    files: VoiceFiles,
    tools: Tools,
    /// The program with the model: one that calls `run_as_export_worker` first.
    worker: PathBuf,
    analyses: Arc<Analyses>,
    state: Arc<Hub<VoicesState>>,
    cloning: Mutex<Option<Cancel>>,
}

pub(crate) struct Start<'a> {
    pub data_folder: &'a Path,
    pub model_address: Option<String>,
    pub tools: Tools,
    pub worker: PathBuf,
    pub analyses: Arc<Analyses>,
    pub plugins: &'a Plugins,
    pub order: &'a Arc<Order>,
}

/// Runs what blocks, and stops it with the token.
async fn on_a_thread<T: Send + 'static>(
    token: CancellationToken,
    cancel: Cancel,
    work: impl FnOnce(&Cancel) -> Result<T, NoVoice> + Send + 'static,
) -> Result<T, NoVoice> {
    let heard = cancel.clone();
    let mut working = tokio::task::spawn_blocking(move || work(&heard));
    let done = tokio::select! {
        done = &mut working => done,
        () = token.cancelled() => {
            cancel.cancel();
            working.await
        }
    };
    done.unwrap_or_else(|_| Err(NoVoice::Failed("The voice stopped after an error.".into())))
}

impl Voices {
    pub fn start(start: Start<'_>) -> Arc<Self> {
        let store = VoiceStore::new(start.data_folder.join("voices"));
        let state = VoicesState {
            voices: store.list(),
            clone: None,
        };
        let folder = start.data_folder.join("models/reverb");
        let voices = Arc::new(Self {
            store,
            files: VoiceFiles::new(folder, start.model_address),
            tools: start.tools,
            worker: start.worker,
            analyses: start.analyses,
            state: Hub::new(start.order, state),
            cloning: Mutex::default(),
        });
        if cfg!(target_os = "macos") {
            let tools = ReverbTools(Arc::clone(&voices));
            start.plugins.provide(PLUGIN, Arc::new(tools));
        }
        voices
    }

    pub fn state(&self) -> &Arc<Hub<VoicesState>> {
        &self.state
    }

    pub fn list(&self) -> Vec<VoiceInfo> {
        self.store.list()
    }

    /// Stops the clone that runs.
    pub fn cancel(&self) {
        if let Some(cancel) = &*self.cloning() {
            cancel.cancel();
        }
    }

    fn cloning(&self) -> MutexGuard<'_, Option<Cancel>> {
        self.cloning.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn look_again(&self) {
        let voices = self.store.list();
        self.state.update(|state| state.voices = voices);
    }

    fn remove(&self, id: &str) -> Result<(), Refusal> {
        let removed = self.store.remove(id);
        let removed = removed.map_err(|why| refusals::of_voice("failed", why))?;
        if !removed {
            let message = format!("There's no cloned voice \"{id}\".");
            return Err(refusals::of_voice("unknown-voice", message));
        }
        self.look_again();
        Ok(())
    }

    /// Takes the one place there is for a clone.
    fn begin(&self, name: &str) -> Result<(String, Cancel), Refusal> {
        let mut cloning = self.cloning();
        if cloning.is_some() {
            let message = "A voice is being cloned already: wait for it, or cancel it.";
            return Err(refusals::of_voice("busy", message));
        }
        let (id, cancel) = (Uuid::new_v4().to_string(), Cancel::default());
        *cloning = Some(cancel.clone());
        let job = VoiceJob {
            id: id.clone(),
            name: name.to_owned(),
            phase: VoicePhase::Running,
            status: Some("Starting…".to_owned()),
            error: None,
            voice: None,
        };
        self.state.update(|state| state.clone = Some(job));
        Ok((id, cancel))
    }

    fn clone_from(&self, from: &Recording, cancel: &Cancel) -> Result<VoiceInfo, NoVoice> {
        let mut status = |status: String| {
            self.change_clone(|job| job.status = Some(status));
        };
        let learned = self.learn(from, cancel, &mut status);
        *self.cloning() = None;
        self.look_again();
        self.change_clone(|job| {
            job.status = None;
            match &learned {
                Ok(voice) => {
                    job.phase = VoicePhase::Done;
                    job.voice = Some(voice.clone());
                }
                Err(NoVoice::Cancelled) => job.phase = VoicePhase::Cancelled,
                Err(error) => {
                    job.phase = VoicePhase::Failed;
                    job.error = Some(error.clone().message());
                }
            }
        });
        learned
    }

    fn change_clone(&self, change: impl FnOnce(&mut VoiceJob)) {
        self.state.update(|state| {
            if let Some(job) = &mut state.clone {
                change(job);
            }
        });
    }

    /// Clones a voice in the turn of an agent, which asked the user before.
    pub async fn clone_in_turn(
        self: Arc<Self>,
        asked: CloneVoice,
        open: Option<&ShownProject>,
        turn: CancellationToken,
    ) -> Result<VoiceInfo, Refusal> {
        let from = check(asked, open)?;
        let (_, cancel) = self.begin(&from.name)?;
        let cloned = on_a_thread(turn, cancel, move |cancel| self.clone_from(&from, cancel));
        cloned.await.map_err(NoVoice::into_refusal)
    }
}

fn check(asked: CloneVoice, open: Option<&ShownProject>) -> Result<Recording, Refusal> {
    if cfg!(not(target_os = "macos")) {
        return Err(refusals::of_voice("failed", NEEDS_A_MAC));
    }
    Recording::check(asked, open).map_err(NoVoice::into_refusal)
}

pub(crate) fn clone(core: &Arc<Core>, asked: CloneVoice) -> Answer<VoiceStarted> {
    let (voices, shown) = (Arc::clone(&core.voices), Arc::clone(&core.shown));
    core.off_the_loop(move || {
        let from = check(asked, shown.project().as_ref())?;
        let (job_id, cancel) = voices.begin(&from.name)?;
        std::thread::spawn(move || voices.clone_from(&from, &cancel));
        Ok(VoiceStarted { job_id })
    })
}

pub(crate) fn remove(core: &Arc<Core>, id: String) -> Answer<()> {
    let voices = Arc::clone(&core.voices);
    core.off_the_loop(move || voices.remove(&id))
}
