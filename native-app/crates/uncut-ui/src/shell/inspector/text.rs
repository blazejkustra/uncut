//! The sections of a text.

use gpui::{
    AnyElement, App, InteractiveElement as _, IntoElement as _, ParentElement as _, Styled as _,
    Window, div, px,
};
use serde_json::Value as Json;
use uncut_core::text::Align;
use uncut_model::JsonField as _;

use super::rows::{Items, row};
use super::section::Section;
use crate::assets::Icon;
use crate::parts::{Button, Switch};
use crate::theme;
use crate::timeline::board::Clip;
use crate::timeline::plan::{
    self, Around, Letters, set_animation, set_around, set_style, switch_around,
};
use crate::values::{Slot, Value, animation, text_look};

pub const LOOKS: [(&str, &str); 16] = [
    ("text.title", "Title"),
    ("text.big-title", "Big title"),
    ("text.header", "Header"),
    ("text.kicker", "Kicker"),
    ("text.kicker-title", "Kicker and title"),
    ("text.lower-third", "Lower third"),
    ("text.caption", "Caption"),
    ("text.captions", "Captions"),
    ("text.quote", "Quote"),
    ("text.highlight", "Highlight"),
    ("text.boxed-label", "Boxed label"),
    ("text.mono-label", "Mono label"),
    ("text.chapter", "Chapter number"),
    ("text.footnote", "Footnote"),
    ("text.outline", "Outline"),
    ("text.stroke-title", "Stroked title"),
];

const WEIGHTS: [(f64, &str); 9] = [
    (100.0, "Thin"),
    (200.0, "Extra light"),
    (300.0, "Light"),
    (400.0, "Regular"),
    (500.0, "Medium"),
    (600.0, "Semibold"),
    (700.0, "Bold"),
    (800.0, "Heavy"),
    (900.0, "Black"),
];

pub const MOVES: [(&str, &str); 11] = [
    ("move.fade", "Fade"),
    ("move.rise", "Rise"),
    ("move.slide-left", "Slide"),
    ("move.wipe", "Wipe"),
    ("move.word-by-word", "Word by word"),
    ("move.typewriter", "Typewriter"),
    ("move.zoom", "Zoom"),
    ("move.bounce", "Bounce"),
    ("move.blur", "Blur"),
    ("move.scale", "Scale"),
    ("move.pop", "Pop"),
];

pub const LOOPS: [(&str, &str); 2] = [("move.pulse", "Pulse"), ("move.wiggle", "Wiggle")];

/// These go word by word or letter by letter, so only a text can have them.
const MOVES_OF_LETTERS: [&str; 2] = ["move.word-by-word", "move.typewriter"];

fn moves_of(slot: Slot, is_text: bool) -> Vec<(&'static str, &'static str)> {
    let moves = match slot {
        Slot::Loop => &LOOPS[..],
        _ => &MOVES,
    };
    let moves = moves.iter().copied();
    moves
        .filter(|(id, _)| is_text || !MOVES_OF_LETTERS.contains(id))
        .collect()
}

pub fn style_text<'a>(clip: &'a crate::timeline::board::Clip, key: &str) -> Option<&'a str> {
    clip.item.style.as_ref()?.get(key)?.as_str()
}

impl<'a> Items<'a> {
    /// The text, or those that came with one look, as a kicker with its title, from the top.
    pub fn texts_of_one_look(&self) -> Vec<&'a Clip> {
        let texts = self.ids.iter().filter_map(|id| self.board.clip(id));
        let mut texts: Vec<_> = texts.collect();
        let is_with_lead = |clip: &&Clip| {
            clip.item.group.is_some()
                && clip.item.group == self.lead.item.group
                && clip.start == self.lead.start
        };
        if texts.len() > 1 && !texts.iter().all(is_with_lead) {
            return Vec::new();
        }
        let top = |clip: &Clip| {
            let place = clip.item.transform.as_ref();
            place.and_then(|place| place.y).unwrap_or(0.0)
        };
        texts.sort_by(|a, b| top(a).total_cmp(&top(b)));
        texts
    }
}

impl Items<'_> {
    pub fn look_of_text(&self) -> Section {
        let look = self.select(
            "Look",
            LOOKS.map(|(_, name)| name),
            |clip| {
                let preset = style_text(clip, "preset");
                LOOKS.iter().position(|(id, _)| Some(*id) == preset)
            },
            |board, id, index| plan::set_look_of_text(board, id, LOOKS[index].0),
        );
        Section::new("Look", vec![look])
    }

    pub fn typography(&self, window: &Window, cx: &App) -> Section {
        let mut rows = self.font(window, cx);
        rows.extend([
            self.weight(),
            self.italic(),
            self.value(Value::TextSize, cx),
            self.value(Value::LetterSpacing, cx),
            self.value(Value::LineHeight, cx),
            self.letters(),
            self.align(),
        ]);
        Section::new("Typography", rows)
    }

    fn weight(&self) -> AnyElement {
        let board = self.board.clone();
        self.select(
            "Weight",
            WEIGHTS.map(|(_, name)| name),
            move |clip| {
                let own = clip
                    .item
                    .style
                    .as_ref()
                    .and_then(|it| it.get("weight")?.as_f64());
                let now = own.unwrap_or_else(|| text_look(&board, &clip.item).look.weight);
                WEIGHTS.iter().position(|(weight, _)| *weight == now)
            },
            |board, id, index| {
                let weight = plan::one("weight", WEIGHTS[index].0.to_value());
                set_style(board, id, weight, "Weight of the text")
            },
        )
    }

    fn italic(&self) -> AnyElement {
        self.switch(
            "Italic",
            |clip| {
                let style = clip.item.style.as_ref();
                style.and_then(|style| style.get("italic")) == Some(&Json::Bool(true))
            },
            |board, id, is_on| {
                let value = if is_on { Json::Bool(true) } else { Json::Null };
                set_style(board, id, plan::one("italic", value), "Italic")
            },
        )
    }

    fn letters(&self) -> AnyElement {
        let board = self.board.clone();
        self.select(
            "Letters",
            Letters::ALL.map(Letters::name),
            move |clip| {
                Letters::ALL
                    .iter()
                    .position(|it| *it == Letters::of(&board, clip))
            },
            |board, id, index| plan::set_letters(board, id, Letters::ALL[index]),
        )
    }

    fn align(&self) -> AnyElement {
        let board = self.board.clone();
        let now = self.all(move |clip| {
            let own = style_text(clip, "align").and_then(Align::parse);
            let look = text_look(&board, &clip.item).look.align;
            own.or(look).unwrap_or(Align::Left)
        });
        let button = |id: &'static str, icon, name: &'static str, align: Align| {
            let edit = self.edit(move |board, id| plan::set_align(board, id, align));
            Button::icon(id, icon, name)
                .height(theme::DENSE)
                .icon_size(14.0)
                .selected(now.is_same && now.first == align)
                .on_press(move |_, window, cx| edit(window, cx))
        };
        let buttons = div()
            .flex()
            .gap(px(2.0))
            .child(button(
                "align-left",
                Icon::AlignLeft,
                "Align left",
                Align::Left,
            ))
            .child(button(
                "align-center",
                Icon::AlignCenter,
                "Align centre",
                Align::Center,
            ))
            .child(button(
                "align-right",
                Icon::AlignRight,
                "Align right",
                Align::Right,
            ));
        row("Align", buttons)
    }

    pub fn fill(&self) -> Section {
        let board = self.board.clone();
        let colour = self.colour(
            "Colour",
            move |clip| {
                let own = style_text(clip, "color").map(str::to_string);
                own.unwrap_or_else(|| text_look(&board, &clip.item).look.color.clone())
            },
            |board, id, colour| {
                set_style(board, id, plan::one("color", colour), "Colour of the text")
            },
        );
        Section::new("Fill", vec![colour])
    }

    fn around(&self, around: Around, rows: impl FnOnce() -> Vec<AnyElement>) -> Section {
        let is_on = around.is_on(&text_look(self.board, self.item()));
        let edit = self.edit(move |board, id| switch_around(board, id, around, !is_on));
        let name = around.name();
        let switch = Switch::new((name, 1usize), name, is_on, move |_, window, cx| {
            edit(window, cx);
        });
        let rows = if is_on { rows() } else { Vec::new() };
        Section::new(name, rows).beside(switch)
    }

    fn colour_around(&self, name: &'static str, around: Around) -> AnyElement {
        let board = self.board.clone();
        self.colour(
            name,
            move |clip| {
                let decor = text_look(&board, &clip.item).decor;
                let colour = match around {
                    Around::Stroke => decor.stroke.and_then(|it| it.color),
                    Around::Shadow => decor.shadow.and_then(|it| it.color),
                    Around::Box => decor.background.map(|it| it.color),
                };
                colour.unwrap_or_else(|| "#000000".to_string())
            },
            move |board, id, colour| set_around(board, id, around, "color", colour.into()),
        )
    }

    pub fn decorations(&self, cx: &App) -> Vec<Section> {
        let stroke = self.around(Around::Stroke, || {
            vec![
                self.colour_around("Outline colour", Around::Stroke),
                self.value(Value::StrokeWidth, cx),
            ]
        });
        let shadow = self.around(Around::Shadow, || {
            vec![
                self.colour_around("Shadow colour", Around::Shadow),
                self.pair(Value::ShadowX, Value::ShadowY, cx),
                self.value(Value::ShadowBlur, cx),
                self.value(Value::ShadowOpacity, cx),
            ]
        });
        let background = self.around(Around::Box, || {
            vec![
                self.colour_around("Background colour", Around::Box),
                self.value(Value::BoxOpacity, cx),
                self.value(Value::BoxPadding, cx),
                self.value(Value::BoxRadius, cx),
                self.box_shape(),
            ]
        });
        vec![stroke, shadow, background]
    }

    fn box_shape(&self) -> AnyElement {
        let board = self.board.clone();
        self.select(
            "Around",
            ["The whole text", "Each line"],
            move |clip| {
                let decor = text_look(&board, &clip.item).decor;
                Some(usize::from(
                    decor.background.is_some_and(|it| it.around_lines),
                ))
            },
            |board, id, index| {
                let wrap = if index == 0 { "box" } else { "lines" };
                set_around(board, id, Around::Box, "wrap", wrap.into())
            },
        )
    }

    pub fn animations(&self, cx: &App) -> Section {
        let mut rows = Vec::new();
        let is_text = self.item().text.is_some();
        for (slot, name) in [(Slot::In, "In"), (Slot::Out, "Out"), (Slot::Loop, "Loop")] {
            let moves = moves_of(slot, is_text);
            let offered = moves.clone();
            let names = moves.clone().into_iter().map(|(_, name)| name);
            let names = std::iter::once("None").chain(names);
            rows.push(self.select(
                name,
                names,
                move |clip| match animation(&clip.item, slot) {
                    None => Some(0),
                    Some(now) => {
                        let mut all = offered.iter();
                        all.position(|(id, _)| *id == now.module).map(|it| it + 1)
                    }
                },
                move |board, id, index| {
                    let module = index.checked_sub(1).map(|index| moves[index].0);
                    set_animation(board, id, slot, module, None)
                },
            ));
            if animation(self.item(), slot).is_some() {
                rows.push(self.value(Value::AnimationLength(slot), cx));
                rows.extend(self.move_options(slot, cx));
            }
        }
        Section::new("Animation", rows)
    }

    pub fn text_layout(&self, cx: &App) -> Section {
        let mut rows = vec![
            self.pair(Value::X, Value::Y, cx),
            self.value(Value::Width, cx),
            self.value(Value::Rotation, cx),
            self.value(Value::Opacity, cx),
            self.alignment(),
        ];
        rows.extend(self.layer());
        rows.extend(self.keys(cx));
        rows.extend(self.fit_to_video());
        Section::new("Layout", rows)
    }
}

/// Names the section of what a text says.
/// The fields, each with its accent. One alone has it beside the title.
pub fn content(mut fields: Vec<(AnyElement, Option<Button>)>) -> Option<Section> {
    if fields.len() == 1 {
        let (field, accent) = fields.remove(0);
        let content = Section::new("Content", vec![div().child(field).into_any_element()]);
        return Some(match accent {
            Some(accent) => content.beside(accent),
            None => content,
        });
    }
    let rows = fields
        .into_iter()
        .enumerate()
        .map(|(index, (field, accent))| {
            let row = div().id(index).flex().items_center().gap(px(4.0));
            let field = div().flex_1().min_w_0().child(field);
            row.child(field).children(accent).into_any_element()
        });
    let rows: Vec<_> = rows.collect();
    (!rows.is_empty()).then(|| Section::new("Content", rows))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_look_and_move_has_a_module() {
        let modules = crate::values::effects::builtin();
        for (id, _) in LOOKS {
            assert!(modules.get(id).is_some(), "{id}");
        }
        for (id, _) in MOVES.iter().chain(&LOOPS) {
            assert!(modules.get(id).is_some(), "{id}");
        }
    }
}
