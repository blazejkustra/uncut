//! What the agents need of the rest of Uncut. The service layer has it, tests give their own.

mod exports;
mod formats;
mod frames;
mod generate;
mod graphics;
mod media;
mod traits;
mod workshop;

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use uncut_model::Project;
use uncut_protocol::Client;
use uncut_protocol::agent::TurnStatus;
use uncut_store::EditingSession;

pub use exports::*;
pub use formats::*;
pub use frames::*;
pub use generate::*;
pub use graphics::*;
pub use media::*;
pub use traits::*;
pub use workshop::*;

/// The open project at a moment.
#[derive(Clone, Debug)]
pub struct ProjectView {
    /// Another one each time a project is opened.
    pub opening: u64,
    pub folder: PathBuf,
    pub revision: i64,
    pub project: Arc<Project>,
}

pub type ProjectWork = Box<dyn FnOnce(&mut EditingSession) + Send>;

/// The open project. What changes it goes through the one thread that may.
pub trait ProjectDesk: Send + Sync {
    /// Without waiting.
    fn shown(&self) -> Option<ProjectView>;

    /// A copy beside the open project, as it is now. Its number works wherever one of the open
    /// project does. An error is a sentence for the agent.
    fn beside(&self, folder: &Path) -> Result<ProjectView, String>;

    /// Deletes a copy, unless something but this turn has changed it.
    fn remove(&self, folder: &Path, turn: &str) -> Result<(), String>;

    /// Works on the project after the edits asked before, and waits for it. False when that opening
    /// is over: nothing was done.
    fn work(&self, opening: u64, work: ProjectWork) -> bool;
}

/// Works on the project and gives what came of it. None when that opening is over.
pub fn on_project<T: Send + 'static>(
    desk: &dyn ProjectDesk,
    opening: u64,
    work: impl FnOnce(&mut EditingSession) -> T + Send + 'static,
) -> Option<T> {
    let done = Arc::new(Mutex::new(None));
    let result = Arc::clone(&done);
    let work = move |session: &mut EditingSession| {
        let value = work(session);
        *result.lock().unwrap_or_else(PoisonError::into_inner) = Some(value);
    };
    if !desk.work(opening, Box::new(work)) {
        return None;
    }
    done.lock().unwrap_or_else(PoisonError::into_inner).take()
}

#[derive(Clone)]
pub struct Hosts {
    pub desk: Arc<dyn ProjectDesk>,
    /// Everything that is one of Uncut's methods goes through it.
    pub client: Arc<dyn Client>,
    pub frames: Option<Arc<dyn FrameRenderer>>,
    pub graphics: Option<Arc<dyn GraphicChecker>>,
    pub analyzer: Option<Arc<dyn Analyzer>>,
    pub generators: Option<Arc<dyn Generators>>,
    pub media: Option<Arc<dyn MediaDesk>>,
    pub exports: Option<Arc<dyn ExportDesk>>,
    pub formats: Option<Arc<dyn Formats>>,
    pub skills: Option<Arc<dyn InstalledSkills>>,
    pub workshop: Option<Arc<dyn Workshop>>,
    /// Hears of each turn that is over.
    pub turn_ended: Option<TellTurnEnd>,
}

pub type TellTurnEnd = Arc<dyn Fn(&TurnEnd<'_>) + Send + Sync>;

/// A turn that is over, in numbers.
#[derive(Clone, Copy, Debug)]
pub struct TurnEnd<'a> {
    pub status: TurnStatus,
    pub error: Option<&'a str>,
    pub lasted: Duration,
    pub edits: usize,
    pub steps: usize,
}

impl Hosts {
    /// Without what draws, measures and generates, and without skills.
    pub fn new(desk: Arc<dyn ProjectDesk>, client: Arc<dyn Client>) -> Self {
        Self {
            desk,
            client,
            frames: None,
            graphics: None,
            analyzer: None,
            generators: None,
            media: None,
            exports: None,
            formats: None,
            skills: None,
            workshop: None,
            turn_ended: None,
        }
    }
}
