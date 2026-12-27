//! What a tile of the library says of the small copy of its footage.

use gpui::{
    App, InteractiveElement as _, IntoElement, ParentElement as _, Role, SharedString,
    StatefulInteractiveElement as _, Styled as _, div, px,
};
use uncut_model::Media;
use uncut_protocol::{ProxyPhase, ProxyState, ProxyWait};

use crate::copies::percent;
use crate::desk::Models;
use crate::parts::{Look as _, Tip, words};
use crate::preferences::preferences;
use crate::theme;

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
pub fn badge(models: &Models, media: &Media, cx: &App) -> Option<impl IntoElement + use<>> {
    let copy = models.copies.read(cx).small(&media.id)?;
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
