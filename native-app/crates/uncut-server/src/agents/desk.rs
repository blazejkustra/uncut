use std::path::Path;
use std::sync::Arc;

use uncut_agent::hosts::{ProjectDesk, ProjectView, ProjectWork};

use crate::refusals;
use crate::service::{ProjectThread, Shown, ShownProject};

/// The open project for the agents.
pub(super) struct OpenProject {
    shown: Arc<Shown>,
    thread: ProjectThread,
}

impl OpenProject {
    pub fn new(shown: Arc<Shown>, thread: ProjectThread) -> Self {
        Self { shown, thread }
    }
}

impl ProjectDesk for OpenProject {
    fn shown(&self) -> Option<ProjectView> {
        self.shown.project().map(view_of)
    }

    fn beside(&self, folder: &Path) -> Result<ProjectView, String> {
        let folder = folder.to_path_buf();
        let looked = self
            .thread
            .ask_and_wait(move |desk| desk.look_beside(&folder));
        let looked = looked.unwrap_or_else(|| Err(refusals::stopped()));
        looked.map(view_of).map_err(|refusal| refusal.message)
    }

    fn remove(&self, folder: &Path, turn: &str) -> Result<(), String> {
        let (folder, turn) = (folder.to_path_buf(), turn.to_string());
        let removed = self
            .thread
            .ask_and_wait(move |desk| desk.remove_beside(&folder, &turn));
        let removed = removed.unwrap_or_else(|| Err(refusals::stopped()));
        removed.map_err(|refusal| refusal.message)
    }

    fn work(&self, opening: u64, work: ProjectWork) -> bool {
        let done = self
            .thread
            .ask_and_wait(move |desk| desk.with_session(opening, work).is_ok());
        done.unwrap_or_default()
    }
}

fn view_of(project: ShownProject) -> ProjectView {
    ProjectView {
        opening: project.opening,
        folder: project.folder,
        revision: project.revision,
        project: project.project,
    }
}
