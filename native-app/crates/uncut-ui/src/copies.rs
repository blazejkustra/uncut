//! The copies of footage that play in its place: small ones, and backwards ones.

use gpui::{Context, Entity, SharedString, Window};
use tokio::sync::mpsc;
use uncut_core::Playing;
use uncut_core::source::reversed_range;
use uncut_model::{Id, Project};
use uncut_protocol::{
    Nothing, ProxyPhase, ProxyState, ProxyStates, ProxyWait, ReversedPart, Subscription, subscribe,
};

use crate::preferences::on_preferences;
use crate::session::Session;

/// Why the picture at the playhead isn't whole.
#[derive(Clone, PartialEq)]
pub struct Note {
    pub text: SharedString,
    pub is_trouble: bool,
    /// The graphic it is about, which can be made again.
    pub ended: Option<Id>,
}

impl Note {
    pub fn trouble(text: impl Into<SharedString>) -> Self {
        Self {
            text: text.into(),
            is_trouble: true,
            ended: None,
        }
    }

    fn progress(text: impl Into<SharedString>) -> Self {
        Self {
            text: text.into(),
            is_trouble: false,
            ended: None,
        }
    }
}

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
    pub fn lacks_backwards(&self, project: &Project, playing: &Playing) -> Option<Note> {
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
                let why = copy.error.as_deref();
                let why = why.unwrap_or("The clip couldn't be reversed.");
                Some(Note::trouble(why.to_owned()))
            }
            (_, Some(ProxyWait::Export)) => Some(Note::progress(
                "The clip is turned backwards after the export",
            )),
            _ => {
                let done = percent(copy);
                Some(Note::progress(format!(
                    "Turning the clip backwards… {done} %"
                )))
            }
        }
    }
}

pub fn percent(copy: &ProxyState) -> f64 {
    (copy.progress.unwrap_or(0.0) * 100.0).round()
}
