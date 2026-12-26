//! Stands in for the service layer, the player and the media until they are connected. Its projects
//! live in memory, and its pictures are drawings.

mod artwork;
mod client;
mod links;
mod player;
mod sample;

use std::rc::Rc;
use std::sync::Arc;

use uncut_ui::host::Outside;

pub use sample::Start;

use crate::host::{MacHost, Screen};

/// What one window works with.
pub fn connect(start: Start) -> Outside {
    let drawings = Arc::new(artwork::Drawings::default());
    let screen = Screen::default();
    Outside {
        client: Arc::new(client::Memory::new(start)),
        modules: Arc::new(client::modules()),
        artwork: drawings.clone(),
        host: Rc::new(MacHost::new(screen.clone())),
        player: Box::new(move |tell| Arc::new(player::Clock::new(drawings, screen, tell))),
    }
}
