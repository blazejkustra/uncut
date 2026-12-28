use uncut_compat::json;
use uncut_model::{Canvas, CaptionMode, Frame, Item, ItemType, Object, Project, Theme, Transform};

use super::cards::Card;
use super::settings::{is_karaoke, line_count};
use super::{ShownCards, style_of};
use crate::moves::Motion;
use crate::text::{TextDecor, TextPlacement, look_of, safe_margin};

/// Keeps a "]" of a word apart from the "]]" that ends an accent.
const APART: &str = "]\u{200B}";
/// The letters of a second language, as a part of the first one's.
const SECOND_SIZE: f64 = 0.7;
/// Between the two languages, as a part of the letters' size.
const GAP: f64 = 0.35;

/// Where the cards of a captions item are, in canvas pixels. A card with fewer lines ends at the
/// same bottom.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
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

/// The cards at a frame as the text items to draw, one for each language that is in the picture.
/// They have the captions' id.
pub(crate) fn cards_at(
    project: &Project,
    item: &Item,
    shown: &[ShownCards],
    frame: Frame,
) -> Vec<(Item, Motion)> {
    let place = caption_box(item, &project.canvas, project.theme.as_ref());
    let style = style_of(item);
    let rows = match shown {
        [_, second] => {
            let lines = second.cards.at(frame).map_or(0, |card| card.lines.len());
            two_rows(&place, item, &style, safe_top(project), lines)
        }
        _ => [Row::new(place, style), Row::default()],
    };
    let motion = caption_motion(project, item, frame);
    let drawn = shown.iter().zip(rows).filter_map(|(shown, row)| {
        let card = shown.cards.at(frame)?;
        let text = match shown.language {
            Some(_) => plain_text(card),
            None => text_at(item, card, frame),
        };
        let offset = row.place.bottom() - place.bottom();
        let motion = Motion {
            keyed_y: motion.keyed_y.map(|bottom| bottom + offset),
            ..motion.clone()
        };
        Some((text_item(item, card, &row, text), motion))
    });
    drawn.collect()
}

fn safe_top(project: &Project) -> f64 {
    safe_margin(&project.canvas, project.theme.as_ref())
}

/// Where the cards of a language are, and how they look.
#[derive(Default)]
struct Row {
    place: CaptionBox,
    style: Object,
}

impl Row {
    fn new(place: CaptionBox, style: Object) -> Self {
        Self { place, style }
    }
}

/// The place of the captions for two languages: the first moves up as far as the picture lets it,
/// the second is right below it, whatever its `lines` are now.
fn two_rows(place: &CaptionBox, item: &Item, style: &Object, top: f64, lines: usize) -> [Row; 2] {
    let line = |height: f64| height / line_count(item) as f64;
    let gap = place.size * GAP;
    let below = place.height * SECOND_SIZE + gap;
    let up = below.min(place.y - top).max(0.0);
    let first = CaptionBox {
        y: place.y - up,
        ..*place
    };
    let height = place.height * SECOND_SIZE;
    let second = CaptionBox {
        y: first.bottom() + gap
            - line(height) * line_count(item).saturating_sub(lines.max(1)) as f64,
        height,
        size: place.size * SECOND_SIZE,
        ..*place
    };
    let smaller = smaller(style, second.size);
    [Row::new(first, style.clone()), Row::new(second, smaller)]
}

/// The style for letters of a size, with what is drawn around them in proportion.
fn smaller(style: &Object, size: f64) -> Object {
    let mut style = style.clone();
    json::insert(&mut style, "size", json::number(size));
    for (part, measures) in [
        ("background", &["padding", "radius"][..]),
        ("stroke", &["width"]),
        ("shadow", &["x", "y", "blur"]),
    ] {
        let part = style.get_mut(part).and_then(|part| part.as_object_mut());
        for (_, own) in part
            .into_iter()
            .flatten()
            .filter(|(key, _)| measures.contains(&key.as_str()))
        {
            if let Some(measure) = own.as_f64() {
                *own = json::number(measure * SECOND_SIZE);
            }
        }
    }
    style
}

fn text_item(item: &Item, card: &Card, row: &Row, words: String) -> Item {
    let place = &row.place;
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
    text.text = Some(words);
    text.style = Some(row.style.clone());
    text.transform = Some(transform);
    text.anchor = Some("bottom".to_owned());
    text
}

/// A card without the word being said: a translation has no words at a time.
fn plain_text(card: &Card) -> String {
    card.line_texts().join("\n")
}

/// How the keys of captions move the card at a frame of the project.
fn caption_motion(project: &Project, item: &Item, frame: Frame) -> Motion {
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
