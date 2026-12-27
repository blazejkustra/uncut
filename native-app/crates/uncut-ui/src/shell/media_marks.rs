//! What a tile of the library says of where its media comes from: HDR footage, and what was
//! generated.

use gpui::{
    AnyElement, InteractiveElement as _, IntoElement, ParentElement as _, Role, SharedString,
    StatefulInteractiveElement as _, Styled as _, div, px,
};
use uncut_model::Media;

use crate::assets::Icon;
use crate::parts::{Tip, icon, words};
use crate::theme;

const HDR: [(&str, &str); 2] = [("arib-std-b67", "HLG"), ("smpte2084", "PQ")];

fn hdr_of(media: &Media) -> Option<&'static str> {
    let colour = media.probe.as_ref()?.colour.as_ref()?;
    let transfer = colour.transfer.as_deref()?;
    let found = HDR.iter().find(|(name, _)| *name == transfer);
    found.map(|(_, kind)| *kind)
}

fn badge(id: String, title: SharedString, content: impl IntoElement) -> AnyElement {
    div()
        .id(SharedString::from(id))
        .role(Role::Note)
        .aria_label(title.clone())
        .tooltip(Tip::view(title, SharedString::default(), None))
        .min_w_0()
        .flex()
        .items_center()
        .gap(px(3.0))
        .px(px(4.0))
        .py(px(1.0))
        .rounded(theme::RADIUS_CLIP)
        .bg(theme::faded(0x000000, 0.65))
        .child(content)
        .into_any_element()
}

/// In a row, for a corner of the tile or beside a name. `credit` names the model that made it and
/// its lab.
pub fn marks(media: &Media, credit: Option<&str>) -> Vec<AnyElement> {
    let hdr = hdr_of(media).map(|kind| {
        let title = format!("HDR ({kind}): tone-mapped to SDR in the preview and the export");
        let text = words("HDR", theme::TINY, theme::TEXT).font_weight(theme::MEDIUM);
        badge(format!("hdr-{}", media.id), title.into(), text)
    });
    let made = credit.map(|credit| {
        let model = credit.split(", ").next().unwrap_or(credit).to_string();
        let content = div()
            .min_w_0()
            .flex()
            .items_center()
            .gap(px(3.0))
            .child(icon(Icon::Generate, 10.0, theme::TEXT))
            .child(words(model, theme::TINY, theme::TEXT).truncate());
        let title = format!("Generated with {credit}");
        badge(format!("made-{}", media.id), title.into(), content)
    });
    hdr.into_iter().chain(made).collect()
}
