//! The looks and shaders of the plugins that the user allowed, after the app's own.

use std::sync::{Mutex, PoisonError};

use gpui::{Context, Task};
use uncut_core::plan::agent::ShaderDef;
use uncut_protocol::{Nothing, PluginContributions, PluginsContributions, call};

use super::{EffectLibrary, Group};
use crate::timeline::applied::Applied;
use crate::timeline::plan::OwnLook;

static LOOKS: Mutex<Vec<&'static OwnLook>> = Mutex::new(Vec::new());
static SHADERS: Mutex<Vec<&'static ShaderDef>> = Mutex::new(Vec::new());

/// Tiles and drags hold them like the app's own, so each version of one stays until the app quits.
fn keep<T: PartialEq>(kept: &Mutex<Vec<&'static T>>, new: T) -> &'static T {
    let mut kept = kept.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(known) = kept.iter().find(|known| ***known == new) {
        return known;
    }
    let new: &'static T = Box::leak(Box::new(new));
    kept.push(new);
    new
}

fn tiles(added: PluginContributions) -> Vec<(Group, Applied)> {
    let looks = added.filters.unwrap_or_default().into_iter().map(|look| {
        let look = OwnLook {
            id: look.id,
            name: look.name,
            numbers: look.look,
        };
        (Group::Looks, Applied::OwnLook(keep(&LOOKS, look)))
    });
    let shaders = added.shaders.unwrap_or_default().into_iter().map(|shader| {
        let shader = ShaderDef {
            id: shader.id,
            name: shader.name,
            description: shader.description,
            params: shader.params,
            wgsl: shader.wgsl,
        };
        (Group::Shaders, Applied::Shader(keep(&SHADERS, shader)))
    });
    looks.chain(shaders).collect()
}

#[derive(Default)]
pub(super) struct OfPlugins {
    count: usize,
    known: PluginContributions,
    is_asked: bool,
    reading: Option<Task<()>>,
}

impl OfPlugins {
    #[cfg(feature = "driver")]
    pub fn is_reading(&self) -> bool {
        self.reading.is_some()
    }
}

impl EffectLibrary {
    pub(super) fn read_plugins_once(&mut self, cx: &mut Context<Self>) {
        if !self.of_plugins.is_asked {
            self.of_plugins.is_asked = true;
            self.read_plugins(cx);
        }
    }

    pub(super) fn read_plugins_again(&mut self, cx: &mut Context<Self>) {
        if self.of_plugins.is_asked {
            self.read_plugins(cx);
        }
    }

    fn read_plugins(&mut self, cx: &mut Context<Self>) {
        let asked = call::<PluginsContributions>(&self.models.session.read(cx).client, Nothing {});
        self.of_plugins.reading = Some(cx.spawn(async move |this, cx| {
            let answer = asked.await;
            this.update(cx, |this, cx| {
                this.of_plugins.reading = None;
                if let Ok(added) = answer {
                    this.show_plugins(added, cx);
                }
            })
            .ok();
        }));
    }

    fn show_plugins(&mut self, added: PluginContributions, cx: &mut Context<Self>) {
        if added == self.of_plugins.known {
            return;
        }
        self.of_plugins.known = added.clone();
        let own = self.tiles.len() - self.of_plugins.count;
        self.tiles.truncate(own);
        self.tiles.extend(tiles(added));
        self.of_plugins.count = self.tiles.len() - own;
        self.playing = None;
        self.samples
            .update(cx, |samples, cx| samples.forget_from(own, cx));
        cx.notify();
    }
}
