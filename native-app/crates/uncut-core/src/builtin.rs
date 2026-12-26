//! The manifests the app is built with. A plugin's modules are never among them.

use std::sync::LazyLock;

use serde_json::Value;
use uncut_compat::json;

macro_rules! manifests {
    ($($name:literal,)*) => {
        [$(include_str!(concat!("../../../../spec/modules/builtin/", $name, ".json")),)*]
    };
}

const COMPONENTS: [&str; 25] = manifests![
    "component.shape",
    "component.lower-third",
    "component.callout",
    "component.progress-bar",
    "component.countdown",
    "component.subscribe",
    "component.sticker",
    "component.image-frame",
    "component.quote",
    "component.before-after",
    "component.social-button",
    "component.follow",
    "component.follow-card",
    "component.checklist",
    "component.steps",
    "component.rating",
    "component.price-tag",
    "component.map-pin",
    "component.end-card",
    "component.device-frame",
    "component.code-block",
    "component.terminal",
    "component.chart",
    "component.agent-log",
    "component.compare-table",
];

const TEXT_LOOKS: [&str; 16] = manifests![
    "text.title",
    "text.header",
    "text.lower-third",
    "text.footnote",
    "text.mono-label",
    "text.captions",
    "text.big-title",
    "text.kicker-title",
    "text.kicker",
    "text.highlight",
    "text.caption",
    "text.stroke-title",
    "text.outline",
    "text.boxed-label",
    "text.quote",
    "text.chapter",
];

/// The components with a drawing of their own. `component.solid` fills the canvas and
/// `component.zoom-pan` draws nothing.
pub static DRAWN_COMPONENTS: LazyLock<Vec<Value>> = LazyLock::new(|| read(&COMPONENTS));
pub static TEXT_LOOK_MANIFESTS: LazyLock<Vec<Value>> = LazyLock::new(|| read(&TEXT_LOOKS));

fn read(manifests: &[&str]) -> Vec<Value> {
    manifests
        .iter()
        .map(|text| json::parse(text).expect("the app's own manifests are JSON"))
        .collect()
}

/// The name of a drawn component, as it reads inside a sentence.
pub fn component_name(id: &str) -> Option<String> {
    let manifest = DRAWN_COMPONENTS
        .iter()
        .find(|manifest| manifest["id"] == id)?;
    Some(manifest["name"].as_str()?.to_lowercase())
}
