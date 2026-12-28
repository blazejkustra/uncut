use std::path::PathBuf;

use uncut_protocol::{Answer, Export, ExportJob};

/// The exports, which the agents and the user share.
pub trait ExportDesk: Send + Sync {
    /// The newest last.
    fn jobs(&self) -> Vec<ExportJob>;
    /// The id of the job, which the user sees like one of their own.
    fn start(&self, opening: u64, asked: Export) -> Answer<String>;
    fn cancel(&self, job: &str);
    /// Where projects and exports go until the user chooses another folder.
    fn usual_folder(&self) -> PathBuf;
}
