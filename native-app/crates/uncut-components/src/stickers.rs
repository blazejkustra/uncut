//! The stickers: emoji and Uncut's own drawings, and how they are searched.

use std::collections::HashMap;
use std::sync::LazyLock;

use serde::Deserialize;
use uncut_model::Object;
use uncut_scene::Node;
use uncut_scene::kurbo::{BezPath, Shape as _};

use crate::glyphs::svg_color;
use crate::marks::{self, HEIGHT};
use crate::parts::{Css, MIDDLE, Posed, WHITE, drawing};
use crate::words::{ASCENT, DESCENT, Words, baseline};

/// The sections of the stickers, in the order they are shown.
pub const STICKER_GROUPS: [&str; 7] = [
    "Reactions",
    "Arrows & marks",
    "Shapes & bursts",
    "Bubbles",
    "Badges",
    "Social",
    "Emoji",
];
/// The last emoji that is a reaction.
const LAST_REACTION: &str = "💯";
const MOST_LETTERS: usize = 24;
/// The least width of a mark's box against its height.
const NARROWEST: f64 = 0.2;
/// How the drawings say that a line draws itself.
const DRAWS_ITSELF: &str = r#" pathLength="1" stroke-dasharray="1 1" stroke-dashoffset="{{d}}""#;

#[derive(Deserialize)]
struct Set {
    art: Vec<Art>,
    emoji: Vec<(String, String, String)>,
}

#[derive(Deserialize)]
struct Art {
    id: String,
    name: String,
    keywords: String,
    group: String,
    color: Option<String>,
    text: Option<ArtText>,
    enter: Option<String>,
    /// A picture in a box of 200 by 200. Marks have none.
    body: Option<String>,
}

#[derive(Deserialize)]
struct ArtText {
    value: String,
    size: f64,
    /// The widest it may get.
    max: f64,
    /// Its middle.
    x: f64,
    y: f64,
    fill: String,
    /// Degrees about the middle of the drawing.
    turn: f64,
}

/// One sticker of the set.
#[derive(Clone, Debug, PartialEq)]
pub struct Sticker {
    /// "emoji:🔥" or "art:burst".
    pub key: String,
    pub name: String,
    pub keywords: Vec<String>,
    pub group: String,
    pub look: StickerLook,
    enter: String,
}

#[derive(Clone, Debug, PartialEq)]
pub enum StickerLook {
    Emoji(String),
    /// The id of a drawing.
    Art(String),
}

struct Known {
    art: HashMap<String, Art>,
    all: Vec<Sticker>,
}

static KNOWN: LazyLock<Known> = LazyLock::new(|| {
    let set: Set = serde_json::from_str(include_str!("../assets/stickers.json"))
        .expect("the app's own stickers are JSON");
    let words = |text: &str| text.split(' ').map(str::to_owned).collect();
    let mut all: Vec<Sticker> = Vec::new();
    for art in &set.art {
        all.push(Sticker {
            key: format!("art:{}", art.id),
            name: art.name.clone(),
            keywords: words(&art.keywords),
            group: art.group.clone(),
            look: StickerLook::Art(art.id.clone()),
            enter: art.enter.clone().unwrap_or_else(|| "pop".to_owned()),
        });
    }
    let mut group = STICKER_GROUPS[0];
    for (emoji, name, keywords) in set.emoji {
        all.push(Sticker {
            key: format!("emoji:{emoji}"),
            name,
            keywords: words(&keywords),
            group: group.to_owned(),
            look: StickerLook::Emoji(emoji.clone()),
            enter: "pop".to_owned(),
        });
        if emoji == LAST_REACTION {
            group = STICKER_GROUPS[6];
        }
    }
    let art = set.art.into_iter().map(|art| (art.id.clone(), art));
    Known {
        art: art.collect(),
        all,
    }
});

/// All of them: the drawings first, then the emoji.
pub fn stickers() -> &'static [Sticker] {
    &KNOWN.all
}

/// Every word of the query starts a word of the name, a keyword or the section, or is the emoji.
/// Matches of the name come first.
pub fn search_stickers(query: &str) -> Vec<&'static Sticker> {
    let query = query.to_lowercase();
    let terms: Vec<&str> = query
        .split(|letter: char| letter.is_whitespace() || letter == '-')
        .filter(|term| !term.is_empty())
        .collect();
    let scored = stickers().iter().filter_map(|sticker| {
        let scores: Option<Vec<u32>> = terms.iter().map(|term| sticker.score(term)).collect();
        Some((scores?.iter().sum::<u32>(), sticker))
    });
    let mut scored: Vec<_> = scored.collect();
    scored.sort_by_key(|(score, _)| std::cmp::Reverse(*score));
    scored.into_iter().map(|(_, sticker)| sticker).collect()
}

impl Sticker {
    /// In halves.
    fn score(&self, term: &str) -> Option<u32> {
        let begins = |text: &str, ends: &[char]| {
            let text = text.to_lowercase();
            let mut words =
                text.split(|letter: char| letter.is_whitespace() || ends.contains(&letter));
            words.any(|word| word.starts_with(term))
        };
        if matches!(&self.look, StickerLook::Emoji(emoji) if emoji == term) {
            Some(6)
        } else if begins(&self.name, &['-']) {
            Some(4)
        } else if self.keywords.iter().any(|word| word.starts_with(term)) {
            Some(2)
        } else if term.chars().count() >= 3 && begins(&self.group, &['&']) {
            Some(1)
        } else {
            None
        }
    }

    /// The props a new item gets.
    pub fn props(&self) -> Object {
        let (name, value, tilt) = match &self.look {
            StickerLook::Art(id) => ("art", id, 0),
            StickerLook::Emoji(emoji) => ("emoji", emoji, -8),
        };
        let mut props = Object::new();
        props.insert(name.to_owned(), value.as_str().into());
        props.insert("enter".to_owned(), self.enter.as_str().into());
        props.insert("tilt".to_owned(), tilt.into());
        props
    }
}

/// How a drawing looks at one moment.
pub struct ArtLook<'a> {
    pub color: Option<Css<'a>>,
    pub text: Option<&'a str>,
    /// How much of it is drawn: first its lines, then what comes after them.
    pub drawn: f64,
    /// How large it is shown.
    pub scale: f64,
}

/// A drawing in the middle of a box, or a mark that fills it. `None` when there is no such one.
pub fn art_node(id: &str, look: &ArtLook, [w, h]: [f64; 2]) -> Option<Node> {
    let art = KNOWN.art.get(id)?;
    let own = art.color.as_deref().map_or(WHITE, Css);
    let color = svg_color(look.color.unwrap_or(own).color());
    let drawn = look.drawn.clamp(0.0, 1.0);
    let lines = (drawn / 0.8).min(1.0);
    let Some(body) = &art.body else {
        let wide = (HEIGHT * w / h.max(1.0)).max(HEIGHT * NARROWEST);
        let mark = marks::stroke(id, wide)?;
        let body = mark_body(&mark, &color, lines);
        return Some(whole(&body, wide, [0.0, 0.0, w, h]));
    };
    let after = ((drawn - 0.7) / 0.3).clamp(0.0, 1.0);
    let body = drawn_so_far(body, lines)
        .replace("{{c}}", &color)
        .replace("{{f}}", &after.to_string());
    let side = w.min(h) * 0.92;
    let place = [(w - side) / 2.0, (h - side) / 2.0, side, side];
    let picture = whole(&body, HEIGHT, place);
    let Some(text) = &art.text else {
        return Some(picture);
    };
    let words = words_of(
        text,
        look.text.unwrap_or(&text.value),
        side / HEIGHT,
        look.scale,
    );
    let words = Node::group(vec![words])
        .at(place[0], place[1], side, side)
        .posed_there(MIDDLE, [1.0; 2], text.turn);
    Some(Node::group(vec![picture, words]).sized(w, h))
}

/// The words on a drawing, `k` canvas pixels for one of its own. Their middle is that of letters
/// as large as they are shown, which reach a whole number of pixels up and down.
fn words_of(text: &ArtText, own: &str, k: f64, scale: f64) -> Node {
    let shown: String = own.chars().take(MOST_LETTERS).collect();
    let size = text.size.min(text.max / width_of(&shown).max(0.5));
    let shown_by = k * scale.max(0.01);
    let [up, down] = [ASCENT, DESCENT].map(|reach| (reach * size * shown_by).round());
    let middle = (up - down) / 2.0 / shown_by;
    let top = text.y + middle - baseline(size, 1.0);
    let words = Words::new(shown, size, 900.0, Css(&text.fill).color());
    let words = words.line_height(1.0).like_in_drawings();
    Node {
        anchor: [0.5, 0.0],
        scale: [k; 2],
        ..words.at(text.x * k, top * k)
    }
}

fn whole(body: &str, wide: f64, place: [f64; 4]) -> Node {
    drawing(
        format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {wide} {HEIGHT}">{body}</svg>"#
        ),
        place,
    )
}

fn mark_body(mark: &marks::Stroke, color: &str, lines: f64) -> String {
    let ends = if mark.is_round {
        r#"stroke-linecap="round" stroke-linejoin="round""#
    } else {
        r#"stroke-linecap="butt""#
    };
    let data = &mark.data;
    format!(
        r#"<path d="{data}" fill="none" stroke="{color}" stroke-opacity="{}" stroke-width="{}" {ends}{}/>"#,
        mark.opacity,
        mark.width,
        dash(data, lines)
    )
}

/// The lines that draw themselves, up to this share of their length.
fn drawn_so_far(body: &str, lines: f64) -> String {
    let mut done = String::with_capacity(body.len());
    let mut pieces = body.split(DRAWS_ITSELF).peekable();
    while let Some(piece) = pieces.next() {
        done.push_str(piece);
        if pieces.peek().is_some() {
            done.push_str(&dash(last_path(piece), lines));
        }
    }
    done
}

/// The data of the last path in a piece of markup.
fn last_path(markup: &str) -> &str {
    let data = markup.rsplit_once(" d=\"").map_or("", |(_, rest)| rest);
    data.split('"').next().unwrap_or_default()
}

fn dash(data: &str, lines: f64) -> String {
    if lines >= 1.0 {
        return String::new();
    }
    let length = BezPath::from_svg(data).map_or(0.0, |path| path.perimeter(0.1));
    let left = length * (1.0 - lines);
    format!(r#" stroke-dasharray="{length} {length}" stroke-dashoffset="{left}""#)
}

/// About how wide words are in the heaviest weight, in em.
fn width_of(text: &str) -> f64 {
    let width = |letter: char| match letter {
        'W' | 'M' => 0.98,
        'm' | 'w' => 0.86,
        'A'..='Z' | '%' => 0.74,
        '0'..='9' | '$' | '€' | '£' => 0.64,
        'a'..='z' => 0.58,
        ' ' => 0.26,
        _ => 0.4,
    };
    text.chars().map(width).sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(query: &str) -> Vec<&'static str> {
        let found = search_stickers(query).into_iter();
        found.map(|sticker| sticker.name.as_str()).collect()
    }

    #[test]
    fn a_search_looks_at_names_keywords_sections_and_emoji() {
        assert_eq!(search_stickers("").len(), stickers().len());
        assert_eq!(names("🔥"), ["fire"]);
        assert_eq!(names("underline")[..2], ["Underline", "Double underline"]);
        assert!(names("lol").contains(&"laughing"));
        assert!(names("badges").len() > 2);
        assert!(names("nothing-like-this").is_empty());
    }

    fn markup_in(node: &Node) -> Option<&str> {
        match &node.content {
            uncut_scene::NodeContent::Svg { markup } => Some(markup),
            uncut_scene::NodeContent::Group { children, .. } => children.iter().find_map(markup_in),
            _ => None,
        }
    }

    #[test]
    fn every_drawing_can_be_drawn() {
        let look = |drawn| ArtLook {
            color: None,
            text: Some("<&>"),
            drawn,
            scale: 1.0,
        };
        for id in KNOWN.art.keys() {
            for drawn in [0.0, 0.4, 1.0] {
                let node = art_node(id, &look(drawn), [300.0, 200.0]).expect(id);
                let markup = markup_in(&node).expect(id);
                assert!(
                    !markup.contains("{{") && !markup.contains("<text"),
                    "{id}: {markup}"
                );
                let fonts = uncut_scene::Fonts::load(&[]);
                uncut_scene::Drawing::read(markup, &fonts).expect(id);
            }
        }
    }

    #[test]
    fn a_new_sticker_enters_as_its_drawing_says() {
        let underline = search_stickers("underline")[0].props();
        assert_eq!(underline["enter"], "draw");
        assert_eq!(underline["tilt"], 0);
        let fire = search_stickers("🔥")[0].props();
        assert_eq!(fire["emoji"], "🔥");
        assert_eq!(fire["tilt"], -8);
    }
}
