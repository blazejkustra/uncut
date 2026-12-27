//! The copies of footage that play in its place: small ones, and backwards ones.

use gpui::{Context, Entity, Window};
use tokio::sync::mpsc;
use uncut_core::Playing;
use uncut_core::source::reversed_range;
use uncut_model::Project;
use uncut_protocol::{
    Nothing, ProxyPhase, ProxyState, ProxyStates, ProxyWait, ReversedPart, Subscription, subscribe,
};

use crate::preferences::on_preferences;
use crate::session::Session;

pub struct Copies {
    states: Vec<ProxyState>,
    _subscription: Subscription,
}

impl Copies {
    pub fn new(session: &Entity<Session>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let client = session.read(cx).client.clone();
        let (send, mut receive) = mpsc::unbounded_channel();
        let subscription = subscribe::<ProxyStates>(&client, Nothing {}, move |update| {
            send.send(update).ok();
        });
        cx.spawn_in(window, async move |this, cx| {
            while let Some(Ok(states)) = receive.recv().await {
                if this.update(cx, |this, cx| this.take(states, cx)).is_err() {
                    break;
                }
            }
        })
        .detach();
        on_preferences(cx, |_, cx| cx.notify());
        Self {
            states: Vec::new(),
            _subscription: subscription,
        }
    }

    fn take(&mut self, mut states: Vec<ProxyState>, cx: &mut Context<Self>) {
        states.retain(|copy| copy.vision.is_none());
        if self.states != states {
            self.states = states;
            cx.notify();
        }
    }

    pub fn small(&self, media: &str) -> Option<&ProxyState> {
        let mut states = self.states.iter();
        states.find(|copy| copy.media_id == media && copy.reverse.is_none())
    }

    /// Why a backwards clip doesn't show yet.
    pub fn lacks_backwards(&self, project: &Project, playing: &Playing) -> Option<String> {
        let track = &playing.track;
        let place = track.items.iter().position(|it| it.id == playing.item.id)?;
        let range = reversed_range(project, track, place)?;
        let part = ReversedPart {
            from: range.from,
            to: range.to,
        };
        let media = playing.item.media.as_ref()?;
        let mut states = self.states.iter();
        let copy = states.find(|copy| copy.media_id == *media && copy.reverse == Some(part))?;
        match (copy.phase, copy.waiting) {
            (ProxyPhase::Done, _) => None,
            (ProxyPhase::Failed, _) => {
                let why = copy.error.as_deref().unwrap_or("nobody knows why");
                Some(format!("The clip couldn't be turned backwards: {why}"))
            }
            (_, Some(ProxyWait::Export)) => {
                Some("The clip is turned backwards after the export".to_string())
            }
            _ => Some(format!("Turning the clip backwards… {} %", percent(copy))),
        }
    }
}

pub fn percent(copy: &ProxyState) -> f64 {
    (copy.progress.unwrap_or(0.0) * 100.0).round()
}
