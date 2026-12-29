//! What a generated media was made from, to make another one or to change its words first.

use gpui::{Context, Window};
use gpui_kit::component::input::RopeExt as _;
use serde::de::DeserializeOwned;
use uncut_model::{Media, MediaKind};
use uncut_protocol::{GenerateKind, GenerateRequest};

use super::Generate;
use crate::menus::Ask;

/// Nothing for a media that wasn't generated.
pub fn draft_of(media: &Media) -> Option<GenerateRequest> {
    let source = media.source.as_ref()?;
    let is_generated = source.module.starts_with("generate.");
    is_generated.then(|| GenerateRequest {
        generator: source.module.clone(),
        prompt: kept(media, "prompt").unwrap_or_default(),
        kind: kept(media, "kind").or_else(|| Some(kind_of(media))),
        size: kept(media, "size"),
        seconds: kept(media, "seconds"),
        name: None,
        options: kept(media, "options"),
        place_at: None,
    })
}

fn kept<T: DeserializeOwned>(media: &Media, key: &str) -> Option<T> {
    let value = media.source.as_ref()?.extra.get(key)?;
    serde_json::from_value(value.clone()).ok()
}

fn kind_of(media: &Media) -> GenerateKind {
    match media.kind {
        MediaKind::Image => GenerateKind::Image,
        MediaKind::Video => GenerateKind::Video,
        MediaKind::Audio => GenerateKind::Audio,
    }
}

impl Generate {
    pub(super) fn answer(&mut self, ask: &Ask, window: &mut Window, cx: &mut Context<Self>) {
        match ask {
            Ask::MakeAgain(draft) => {
                let request = draft.as_ref().clone();
                self.making
                    .update(cx, |making, cx| making.start(request, cx));
            }
            Ask::EditPrompt(draft) => self.take_up(draft, window, cx),
            _ => {}
        }
    }

    /// Fills the form as it was for this one.
    fn take_up(&mut self, draft: &GenerateRequest, window: &mut Window, cx: &mut Context<Self>) {
        self.kind = draft.kind.unwrap_or(self.kind);
        self.choose(draft.generator.clone(), window, cx);
        self.size = draft.size.clone();
        self.seconds = draft.seconds;
        self.options = draft.options.clone().unwrap_or_default();
        self.prompt.update(cx, |prompt, cx| {
            prompt.set_value(draft.prompt.clone(), window, cx);
            let end = prompt.text().offset_to_position(prompt.text().len());
            prompt.set_cursor_position(end, window, cx);
        });
    }
}
