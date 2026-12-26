use std::sync::Arc;

use uncut_agent::hosts::{ProjectDesk, ProjectView, ProjectWork};

use crate::service::{ProjectThread, Shown};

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
        self.shown.project().map(|open| ProjectView {
            opening: open.opening,
            folder: open.folder,
            revision: open.revision,
            project: open.project,
        })
    }

    fn work(&self, opening: u64, work: ProjectWork) -> bool {
        let done = self
            .thread
            .ask_and_wait(move |desk| desk.work_in(opening, work));
        done.unwrap_or_default()
    }
}
