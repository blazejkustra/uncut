//! What the plugins that the user allowed add to the Titles.

use std::sync::Arc;

use gpui::{Context, Entity, Task};
use uncut_core::plan::PluginLooks;
use uncut_protocol::{Nothing, PluginContributions, PluginsContributions, call};

use super::catalogue::{Tile, looks_of, of_plugins};
use crate::session::Session;
use crate::setup::machine;

pub struct Extras {
    session: Entity<Session>,
    added: PluginContributions,
    pub tiles: Vec<Arc<Tile>>,
    pub looks: Arc<PluginLooks>,
    is_asked: bool,
    reading: Option<Task<()>>,
}

impl Extras {
    pub fn new(session: &Entity<Session>, cx: &mut Context<Self>) -> Self {
        cx.observe(&machine(cx), |this, _, cx| {
            if this.is_asked {
                this.read(cx);
            }
        })
        .detach();
        Self {
            session: session.clone(),
            added: PluginContributions::default(),
            tiles: Vec::new(),
            looks: Arc::default(),
            is_asked: false,
            reading: None,
        }
    }

    #[cfg(feature = "driver")]
    pub fn is_reading(&self) -> bool {
        self.reading.is_some()
    }

    pub fn read_once(&mut self, cx: &mut Context<Self>) {
        if !self.is_asked {
            self.is_asked = true;
            self.read(cx);
        }
    }

    fn read(&mut self, cx: &mut Context<Self>) {
        let asked = call::<PluginsContributions>(&self.session.read(cx).client, Nothing {});
        self.reading = Some(cx.spawn(async move |this, cx| {
            let answer = asked.await;
            this.update(cx, |this, cx| {
                this.reading = None;
                if let Ok(added) = answer
                    && added != this.added
                {
                    this.tiles = of_plugins(&added);
                    this.looks = Arc::new(looks_of(&added));
                    this.added = added;
                }
                cx.notify();
            })
            .ok();
        }));
    }
}
