//! Who makes a model: the lab's name, and its mark in a small tile.

use gpui::{Context, IntoElement, ParentElement as _, Styled as _, div, px, svg};
use uncut_model::Media;
use uncut_protocol::{GeneratorInfo, KeyProvider};

use super::{Generate, draft_of};
use crate::making::{DRAWING, name_of, service_name};
use crate::parts::words;
use crate::theme;

const TILE: f32 = 24.0;
const MARK: f32 = 14.0;

pub fn lab_of(generator: &GeneratorInfo) -> String {
    let plugin = generator.plugin.as_ref();
    match generator.provider {
        Some(provider) => service_name(provider).to_string(),
        None if generator.id == DRAWING => "Claude Code".to_string(),
        None => plugin.map_or("Uncut", |plugin| &plugin.name).to_string(),
    }
}

fn mark_of(generator: &GeneratorInfo) -> Option<&'static str> {
    match generator.provider {
        Some(KeyProvider::OpenAi) => Some("marks/openai.svg"),
        Some(KeyProvider::Google) => Some("marks/google.svg"),
        Some(KeyProvider::ElevenLabs) => Some("marks/elevenlabs.svg"),
        None if generator.id == DRAWING => Some("marks/claude.svg"),
        _ => None,
    }
}

/// The mark, or the first letter of a lab that has none here.
pub fn mark(generator: &GeneratorInfo) -> impl IntoElement + use<> {
    let tile = div()
        .size(px(TILE))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .rounded(theme::RADIUS_CONTROL)
        .bg(theme::RAISED);
    match mark_of(generator) {
        Some(path) => tile.child(
            svg()
                .path(path)
                .size(px(MARK))
                .flex_none()
                .text_color(theme::TEXT),
        ),
        None => {
            let letter: String = lab_of(generator).chars().take(1).collect();
            let letter = words(letter.to_uppercase(), theme::SMALL, theme::TEXT);
            tile.child(letter.font_weight(theme::SEMIBOLD))
        }
    }
}

impl Generate {
    /// The model that made a media and its lab, "GPT Image, OpenAI". None for one that wasn't
    /// generated.
    pub fn credit(&self, media: &Media, cx: &mut Context<Self>) -> Option<String> {
        let draft = draft_of(media)?;
        self.making.update(cx, |making, cx| making.read_once(cx));
        let making = self.making.read(cx);
        let kind = draft.kind?;
        let mut all = making.of_kind(kind).into_iter();
        let found = all.find(|it| it.id == draft.generator);
        let credit = found.map(|it| format!("{}, {}", name_of(it, kind), lab_of(it)));
        Some(credit.unwrap_or(draft.generator))
    }
}
