use std::path::PathBuf;
use std::sync::Arc;

use uncut_agent::hosts::Formats;
use uncut_core::plan::{NewSize, Plan, resize_canvas};
use uncut_engine::Outlines;
use uncut_model::Project;
use uncut_protocol::Answer;

use super::client::LateClient;

impl Formats for LateClient {
    fn resized(&self, project: &Arc<Project>, size: NewSize) -> Plan {
        resize_canvas(project, size, &mut Outlines::default())
    }

    fn copy(&self, opening: u64, label: String, size: NewSize) -> Answer<PathBuf> {
        self.with_core(async move |core| {
            let copying = core
                .project
                .ask(move |desk| desk.copy_beside(opening, label, size));
            copying.await
        })
    }
}
