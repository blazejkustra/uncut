//! Captions: the words of a transcript in cards, over the clips that play them.

mod cards;
mod drawn;
mod settings;

pub use cards::{Card, CardWord, Cards};
pub use drawn::{CaptionBox, caption_at, caption_box};
pub use settings::{CaptionSettings, automatic_line_length};

use serde_json::Value;
use uncut_compat::json;
use uncut_model::{Item, Object};

/// The look of captions whose style names none.
const DEFAULT_LOOK: &str = "text.caption";

/// The style of the cards.
fn style_of(item: &Item) -> Object {
    let mut style = Object::new();
    json::insert(&mut style, "preset", Value::from(DEFAULT_LOOK));
    for (key, value) in item.style.iter().flatten() {
        json::insert(&mut style, key, value.clone());
    }
    style
}
