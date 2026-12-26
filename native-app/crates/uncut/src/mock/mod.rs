//! Stands in for the service layer, the player and the media until they are connected. Its projects
//! live in memory, and its pictures are drawings.

mod agent;
mod artwork;
mod client;
mod exports;
mod player;
mod sample;

use std::rc::Rc;
use std::sync::Arc;

use uncut_ui::host::Outside;

pub use agent::Scene;
pub use sample::Start;

/// What goes wrong, to see what the interface says about it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fault {
    /// The disk is full before an export is done.
    Export,
}

impl Fault {
    pub fn named(name: &str) -> Option<Self> {
        match name {
            "export" => Some(Self::Export),
            _ => None,
        }
    }
}

use crate::host::{MacHost, Screen};

/// What one window works with.
pub fn connect(start: Start, scene: Scene, fault: Option<Fault>) -> Outside {
    let drawings = Arc::new(artwork::Drawings::default());
    let screen = Screen::default();
    let memory = client::Memory::new(start, fault);
    Outside {
        agents: Arc::new(agent::Actors::new(scene, memory.clone())),
        client: Arc::new(memory),
        modules: Arc::new(client::modules()),
        artwork: drawings.clone(),
        host: Rc::new(MacHost::new(screen.clone())),
        player: Box::new(move |tell| Arc::new(player::Clock::new(drawings, screen, tell))),
    }
}
