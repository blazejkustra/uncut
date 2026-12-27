//! Stands in for the service layer, the player and the media in tests that need odd states. Its
//! projects live in memory, and its pictures are drawings.

mod agent;
mod artwork;
mod client;
mod ear;
mod exports;
mod imports;
mod late;
mod player;
mod sample;
mod setup;
mod sounds;
mod updates;

use std::rc::Rc;
use std::sync::Arc;

use uncut_ui::host::Outside;

pub use agent::Scene;
pub use sample::Start;
pub use setup::{Condition, Mac};
pub use updates::updates;

/// What goes wrong, to see what the interface says about it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fault {
    /// The disk is full before an export is done.
    Export,
    /// The disk is full when the first files come in.
    Import,
    /// The first edit can't be written.
    Save,
    /// Something else broke `project.json` when the first edit is made. The second one mends it.
    File,
    /// The folder of the last project is gone.
    Open,
    /// Something else broke `project.json` of the last project while it was closed.
    Broken,
    /// The list of projects can't be read the first time.
    Recents,
    /// Opening, listing and editing projects takes seconds.
    Slow,
}

impl Fault {
    pub fn named(name: &str) -> Option<Self> {
        match name {
            "export" => Some(Self::Export),
            "import" => Some(Self::Import),
            "save" => Some(Self::Save),
            "file" => Some(Self::File),
            "open" => Some(Self::Open),
            "broken" => Some(Self::Broken),
            "recents" => Some(Self::Recents),
            "slow" => Some(Self::Slow),
            _ => None,
        }
    }
}

use crate::host::{MacHost, Screen};

/// What one window works with.
pub fn connect(start: Start, scene: Scene, faults: Vec<Fault>) -> Outside {
    let drawings = Arc::new(artwork::Drawings::default());
    let screen = Screen::default();
    let memory = client::Memory::new(start, faults);
    Outside {
        agents: Arc::new(agent::Actors::new(scene, memory.clone())),
        client: Arc::new(memory),
        modules: Arc::new(client::modules()),
        artwork: drawings.clone(),
        host: Rc::new(MacHost::new(false)),
        ear: Arc::new(ear::Clock::default()),
        studio: crate::real::recording::studio(&std::env::temp_dir()),
        player: Box::new(move |tell| Arc::new(player::Clock::new(drawings, screen, tell))),
        elsewhere: None,
        came_forward: Box::new(|| ()),
        kept: Box::new(()),
    }
}
