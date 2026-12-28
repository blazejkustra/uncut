//! Captions: the words of a transcript in cards, over the clips that play them.

mod agent;
mod cards;
mod cover;
mod drawn;
mod edit;
mod kept;
mod lines;
mod make;
mod pieces;
mod settings;
mod sources;
mod styles;
mod translate;
mod translated;

pub use agent::expand_captions;
pub(crate) use cards::without_marks;
pub use cards::{Card, CardWord, Cards};
pub(crate) use cover::with_covering_captions;
pub(crate) use drawn::cards_at;
pub use drawn::{CaptionBox, caption_box};
pub(crate) use edit::on_one_line;
pub use edit::{CaptionsEdit, CardBreak, ListedCard, WordFix};
pub(crate) use kept::{cards_within, with_kept_cards};
pub use make::{CaptionsRequest, MadeCaptions, RemadePieces};
pub(crate) use settings::caption_height;
pub use settings::{CaptionSettings, automatic_line_length};
pub(crate) use sources::without_media;
pub use styles::{CAPTION_STYLES, CaptionStyle, Highlight};
pub use translate::{
    LanguagePlace, TranslationCard, TranslationState, checked_language, language_name,
    reading_letters, with_languages,
};
pub use translated::{SPOKEN, ShownCards, shown_languages, translation_of};

use serde_json::Value;
use uncut_compat::json;
use uncut_model::{CaptionMode, Item, ItemType, Object};

use crate::plan::Desk;

/// The look of captions whose style names none.
pub const DEFAULT_LOOK: &str = "text.caption";

/// The ways words show, in the order they are offered.
pub const MODES: [CaptionMode; 3] = [CaptionMode::Line, CaptionMode::Word, CaptionMode::Single];

pub fn mode_name(mode: CaptionMode) -> &'static str {
    match mode {
        CaptionMode::Line => "Line by line",
        CaptionMode::Word => "Word by word",
        CaptionMode::Single => "One word at a time",
    }
}

fn check_mode(mode: &str) -> Result<CaptionMode, String> {
    let mode = MODES.into_iter().find(|known| known.to_string() == mode);
    mode.ok_or_else(|| {
        let known = MODES.map(|mode| mode.to_string());
        format!("mode must be one of {}.", known.join(", "))
    })
}

fn on_captions<'a>(desk: &'a Desk, item: &str) -> Result<&'a Item, String> {
    let spot = desk.find(item);
    let spot = spot.filter(|spot| spot.item.item_type == ItemType::Captions);
    match spot {
        Some(spot) => Ok(spot.item),
        None => Err(format!("\"{item}\" isn't a captions item.")),
    }
}

/// The style of the cards.
fn style_of(item: &Item) -> Object {
    let mut style = Object::new();
    json::insert(&mut style, "preset", Value::from(DEFAULT_LOOK));
    for (key, value) in item.style.iter().flatten() {
        json::insert(&mut style, key, value.clone());
    }
    style
}
