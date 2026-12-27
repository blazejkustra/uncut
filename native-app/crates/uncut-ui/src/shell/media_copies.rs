//! The small copies of footage that play in its place, and what a tile of the library says of them.

use gpui::{
    App, Context, Entity, InteractiveElement as _, IntoElement, ParentElement as _, Role,
    SharedString, StatefulInteractiveElement as _, Styled as _, Window, div, px,
};
use tokio::sync::mpsc;
use uncut_model::Media;
use uncut_protocol::{
    Nothing, ProxyPhase, ProxyState, ProxyStates, ProxyWait, Subscription, subscribe,
};

use crate::parts::{Look as _, Tip, words};
use crate::preferences::{on_preferences, preferences};
use crate::session::Session;
use crate::theme;

pub struct Copies {
    small: Vec<ProxyState>,
    _states: Subscription,
}

impl Copies {
    pub fn new(session: &Entity<Session>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let client = session.read(cx).client.clone();
        let (send, mut receive) = mpsc::unbounded_channel();
        let states = subscribe::<ProxyStates>(&client, Nothing {}, move |update| {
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
            small: Vec::new(),
            _states: states,
        }
    }

    fn take(&mut self, mut states: Vec<ProxyState>, cx: &mut Context<Self>) {
        states.retain(|copy| copy.reverse.is_none() && copy.vision.is_none());
        if self.small != states {
            self.small = states;
            cx.notify();
        }
    }
}

fn percent(copy: &ProxyState) -> f64 {
    (copy.progress.unwrap_or(0.0) * 100.0).round()
}

fn in_short(copy: &ProxyState) -> Option<String> {
    match copy.phase {
        ProxyPhase::Queued => Some("Proxy waits".to_string()),
        ProxyPhase::Running => Some(format!("Proxy {} %", percent(copy))),
        ProxyPhase::Done => Some("Proxy".to_string()),
        ProxyPhase::Failed => None,
    }
}

fn in_words(copy: &ProxyState, uses_proxies: bool) -> &'static str {
    match (copy.phase, copy.waiting) {
        (ProxyPhase::Done, _) if uses_proxies => {
            "The preview plays a proxy of this file. Exports use the original."
        }
        (ProxyPhase::Done, _) => "The proxy is made. The preview plays the original (Settings).",
        (ProxyPhase::Queued, Some(ProxyWait::Export)) => {
            "The proxy waits for the export to finish."
        }
        (ProxyPhase::Queued, None) => "The proxy waits for its turn.",
        _ => "Making a proxy for the preview.",
    }
}

/// Lies in a corner of the tile of a media that has a small copy or gets one.
pub fn badge(copies: &Entity<Copies>, media: &Media, cx: &App) -> Option<impl IntoElement + use<>> {
    let mut small = copies.read(cx).small.iter();
    let copy = small.find(|copy| copy.media_id == media.id)?;
    let text = in_short(copy)?;
    let title = SharedString::from(in_words(copy, preferences(cx).uses_proxies));
    let colour = match copy.phase {
        ProxyPhase::Done => theme::TEXT,
        _ => theme::TEXT_2,
    };
    Some(
        div()
            .id(SharedString::from(format!("copy-{}", media.id)))
            .role(Role::Status)
            .aria_label(format!("{text}. {title}"))
            .tooltip(Tip::view(title, SharedString::default(), None))
            .absolute()
            .top(px(4.0))
            .right(px(4.0))
            .px(px(4.0))
            .py(px(1.0))
            .rounded(theme::RADIUS_CLIP)
            .bg(theme::faded(0x000000, 0.65))
            .child(words(text, theme::TINY, colour).figures()),
    )
}
