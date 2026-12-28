use uncut_compat::json;
use uncut_model::{Canvas, CaptionMode, Frame, Item, ItemType, Project, Theme, Transform};

use super::cards::{Card, Cards};
use super::settings::{is_karaoke, line_count};
use super::style_of;
use crate::moves::Motion;
use crate::text::{TextDecor, TextPlacement, look_of};

/// Keeps a "]" of a word apart from the "]]" that ends an accent.
const APART: &str = "]\u{200B}";

/// Where the cards of a captions item are, in canvas pixels. A card with fewer lines ends at the
/// same bottom.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CaptionBox {
    pub x: f64,
    /// The top of a full card.
    pub y: f64,
    pub w: Option<f64>,
    /// Of a full card.
    pub height: f64,
    /// Of the letters.
    pub size: f64,
}

impl CaptionBox {
    pub fn bottom(&self) -> f64 {
        self.y + self.height
    }
}

pub fn caption_box(item: &Item, canvas: &Canvas, theme: Option<&Theme>) -> CaptionBox {
    let style = style_of(item);
    let look = look_of(Some(&style));
    let place = TextPlacement::new(item.transform.as_ref(), Some(&style), canvas, theme);
    let line_height = style.get("lineHeight").and_then(|height| height.as_f64());
    let decor = TextDecor::new(Some(&style), look, place.size);
    let background = decor.background.filter(|box_| !box_.around_lines);
    let padding = background.and_then(|background| background.padding);
    let lines = line_count(item) as f64 * place.size * line_height.unwrap_or(look.line_height);
    CaptionBox {
        x: place.x,
        y: place.y,
        w: place.w,
        height: lines + padding.unwrap_or(0.0).max(0.0),
        size: place.size,
    }
}

/// The card at a frame as the text item to draw. It has the captions' id.
pub fn caption_at(project: &Project, item: &Item, cards: &Cards, frame: Frame) -> Option<Item> {
    let card = cards.at(frame)?;
    let place = caption_box(item, &project.canvas, project.theme.as_ref());
    let mut transform = item.transform.clone().unwrap_or(Transform::new());
    transform.x = Some(place.x);
    transform.y = Some(place.bottom());
    transform.w = place.w.or(transform.w);
    for (key, value) in [
        ("height", place.height),
        ("bottom", place.bottom()),
        ("size", place.size),
    ] {
        json::insert(&mut transform.extra, key, json::number(value));
    }
    let mut text = Item::new(item.id.clone(), ItemType::Text, card.to - card.from);
    text.name = item.name.clone().filter(|name| !name.is_empty());
    text.start = Some(card.from);
    text.text = Some(text_at(item, card, frame));
    text.style = Some(style_of(item));
    text.transform = Some(transform);
    text.anchor = Some("bottom".to_owned());
    Some(text)
}

/// How the keys of captions move the card at a frame of the project.
pub(crate) fn caption_motion(project: &Project, item: &Item, frame: Frame) -> Motion {
    let mut motion = Motion::default();
    if item.keys.is_none() {
        return motion;
    }
    let local = frame - item.start.unwrap_or(0.0);
    let local = local.min(item.duration - 1.0).max(0.0);
    motion.apply_keys(item, local, project.canvas.fps);
    let height = caption_box(item, &project.canvas, project.theme.as_ref()).height;
    motion.keyed_y = motion.keyed_y.map(|top| top + height);
    motion
}

fn text_at(item: &Item, card: &Card, frame: Frame) -> String {
    let said = card.word_at(frame);
    let accent = match item.mode {
        Some(CaptionMode::Single) => return card.words[said].text.clone(),
        Some(CaptionMode::Word) if is_karaoke(item) => Accent::Until(said),
        Some(CaptionMode::Word) => Accent::Only(said),
        Some(CaptionMode::Line) | None => Accent::Nothing,
    };
    let mut words = card.words.iter().enumerate();
    let lines = card.lines.iter().map(|count| {
        let line = words.by_ref().take(*count);
        accent.line(
            &line
                .map(|(index, word)| (index, &*word.text))
                .collect::<Vec<_>>(),
        )
    });
    lines.collect::<Vec<_>>().join("\n")
}

/// Which words of a card stand out.
#[derive(Clone, Copy)]
enum Accent {
    Nothing,
    Only(usize),
    /// Every word up to this one, as one run on each line.
    Until(usize),
}

impl Accent {
    fn is_on(self, word: usize) -> bool {
        match self {
            Self::Nothing => false,
            Self::Only(said) => word == said,
            Self::Until(said) => word <= said,
        }
    }

    /// The words of a line with their marks. In a line with a run every "]" is kept apart, as the
    /// TypeScript app does.
    fn line(self, words: &[(usize, &str)]) -> String {
        let has_run = matches!(self, Self::Until(_)) && words.iter().any(|word| self.is_on(word.0));
        let runs = words.chunk_by(|a, b| self.is_on(a.0) == self.is_on(b.0));
        let runs = runs.map(|run| {
            let texts = run.iter().map(|(_, text)| *text);
            let text = texts.collect::<Vec<_>>().join(" ");
            if self.is_on(run[0].0) {
                format!("[[{}]]", text.replace(']', APART))
            } else if has_run {
                text.replace(']', APART)
            } else {
                text
            }
        });
        runs.collect::<Vec<_>>().join(" ")
    }
}
