use serde_json::Value;
use uncut_compat::json;
use uncut_compat::number::round;
use uncut_model::{Canvas, Item, Object, Theme};

use super::style_of;
use crate::text::{TextDecor, TextPlacement, look_of, safe_margin};

/// The longest line that reads well.
/// The usual captions are 74 pixels large on a picture 1080 pixels wide.
const ON_A_PHONE: f64 = 1.52;
const LINE_LENGTH: f64 = 32.0;
/// No line is made shorter than this: a longer word breaks inside it.
const LEAST_LINE_LENGTH: f64 = 4.0;
const CARD_SECONDS: f64 = 3.0;
const PAUSE_SECONDS: f64 = 0.3;

/// The width of an average letter, in em.
const LETTER_WIDTH: f64 = 0.58;
const MONO_LETTER_WIDTH: f64 = 0.62;
const CAPITALS_EXTRA: f64 = 0.1;
const BOLD_EXTRA: f64 = 0.03;
const BOLD_WEIGHT: f64 = 700.0;

/// How words become cards.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CaptionSettings {
    /// Letters and spaces in a line.
    pub line_length: usize,
    /// 1 or 2.
    pub lines: usize,
    /// Of the longest card.
    pub seconds: f64,
    /// Words in a line. None without a limit.
    pub words: Option<usize>,
    /// A silence this long, in seconds, starts a new card.
    pub pause: f64,
}

impl CaptionSettings {
    pub fn new(item: &Item, canvas: &Canvas, theme: Option<&Theme>) -> Self {
        let lines = item.lines.as_ref();
        let line_length = lines
            .and_then(|lines| lines.max_chars)
            .map(|length| length.clamp(LEAST_LINE_LENGTH, 200.0))
            .unwrap_or_else(|| automatic_line_length(item, canvas, theme));
        let words = lines.and_then(|lines| lines.max_words);
        let seconds = lines.and_then(|lines| lines.max_seconds);
        let pause = lines.and_then(|lines| lines.pause);
        Self {
            line_length: round(line_length) as usize,
            lines: line_count(item),
            seconds: seconds.map_or(CARD_SECONDS, |seconds| seconds.clamp(0.3, 30.0)),
            words: words
                .filter(|words| *words >= 1.0)
                .map(|words| round(words) as usize),
            pause: pause.map_or(PAUSE_SECONDS, |pause| pause.clamp(0.0, 10.0)),
        }
    }
}

/// The height that the sizes of new captions are shares of. A picture that is no wider than high is
/// watched on a phone, where letters have to be larger.
pub(crate) fn caption_height(canvas: &Canvas) -> f64 {
    match canvas.width <= canvas.height {
        true => canvas.width * ON_A_PHONE,
        false => canvas.height,
    }
}

/// The lines of a full card.
pub(super) fn line_count(item: &Item) -> usize {
    let lines = item.lines.as_ref().and_then(|lines| lines.max_lines);
    if lines == Some(1.0) { 1 } else { 2 }
}

/// How many letters surely fit in a line of the captions' box, up to a readable length.
pub fn automatic_line_length(item: &Item, canvas: &Canvas, theme: Option<&Theme>) -> f64 {
    let style = style_of(item);
    let look = look_of(Some(&style));
    let place = TextPlacement::new(item.transform.as_ref(), Some(&style), canvas, theme);
    let width = place
        .w
        .unwrap_or_else(|| canvas.width - place.x - safe_margin(canvas, theme));
    let decor = TextDecor::new(Some(&style), look, place.size);
    let padding = decor.background.and_then(|background| background.padding);
    let stroke = decor.stroke.map_or(0.0, |stroke| stroke.width);
    let inner = width - 2.0 * padding.unwrap_or(0.0).max(0.0) - 2.0 * stroke;
    let fitting = (inner / (place.size * letter_width(&style, look))).floor();
    fitting.clamp(LEAST_LINE_LENGTH, LINE_LENGTH)
}

fn letter_width(style: &Object, look: &crate::text::TextLook) -> f64 {
    let own = |key: &str| style.get(key).filter(|value| !value.is_null());
    let is_mono =
        own("font").map_or_else(|| is_mono(&look.font), |font| is_mono(&json::to_text(font)));
    let is_uppercase = own("uppercase").map_or(look.uppercase, json::is_truthy);
    let weight = own("weight").map_or(look.weight, json::to_number);
    let tracking = own("tracking").map_or(look.tracking, json::to_number);
    let extra = |applies: bool, width: f64| if applies { width } else { 0.0 };
    (if is_mono {
        MONO_LETTER_WIDTH
    } else {
        LETTER_WIDTH
    }) + extra(is_uppercase, CAPITALS_EXTRA)
        + extra(weight >= BOLD_WEIGHT, BOLD_EXTRA)
        + tracking.max(0.0)
}

fn is_mono(font: &str) -> bool {
    font.to_ascii_lowercase().contains("mono")
}

/// Whether the word being said is filled together with those before it.
pub(super) fn is_karaoke(item: &Item) -> bool {
    let karaoke = item.style.as_ref().and_then(|style| style.get("karaoke"));
    karaoke == Some(&Value::Bool(true))
}
