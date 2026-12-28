//! The sections of captions: how words show, the cards, the styles and the word being said.

mod cards;
mod gallery;
mod languages;
mod translations;

use gpui::{
    AnyElement, App, IntoElement as _, ParentElement as _, SharedString, Styled as _, Window, div,
    px,
};
use uncut_core::captions::{CaptionSettings, CaptionsEdit, Highlight, MODES, mode_name};
use uncut_model::{CaptionMode, Id, Item};

use super::rows::{Items, kept, note, row};
use super::section::Section;
use crate::assets::Icon;
use crate::desk::Models;
use crate::parts::{Button, ColourField, NumberField, Select, Switch};
use crate::theme;
use crate::timeline::board::{Board, Clip};
use crate::timeline::plan::{edit_captions, for_all, highlight_captions, set_caption_lines};
use crate::values::{Keep, apply, change, named, offered};

pub use self::cards::CaptionCards;
pub use self::gallery::Gallery;
pub use self::translations::Translations;

const FIELD: f32 = 72.0;
/// What the box of the word being said starts with.
const BOX: &str = "#7C5CFF";
const USUAL_ACCENT: &str = "accent";
const NEEDS_WORDS: &str = "Only when words show one by one";

fn mode_of(item: &Item) -> CaptionMode {
    item.mode.unwrap_or(CaptionMode::Line)
}

fn style_text(clip: &Clip, key: &str) -> Option<String> {
    let value = clip.item.style.as_ref()?.get(key)?;
    value.as_str().map(str::to_string)
}

fn is_karaoke(clip: &Clip) -> bool {
    let style = clip.item.style.as_ref();
    style.and_then(|style| style.get("karaoke")?.as_bool()) == Some(true)
}

fn highlight_all(
    models: &Models,
    ids: &[Id],
    keep: Keep,
    highlight: &Highlight,
    window: &mut Window,
    cx: &mut App,
) {
    let planned = |board: &Board, _| {
        for_all(board, ids, |board, id| {
            highlight_captions(board, id, highlight)
        })
    };
    apply(models, keep, planned, window, cx);
}

/// A number of the cards.
struct Line {
    key: &'static str,
    name: &'static str,
    step: f64,
    range: (f64, f64),
}

const LETTERS: Line = Line {
    key: "maxChars",
    name: "Letters in a line",
    step: 1.0,
    range: (4.0, 200.0),
};
const SECONDS: Line = Line {
    key: "maxSeconds",
    name: "Longest card",
    step: 0.5,
    range: (0.5, 30.0),
};
const PAUSE: Line = Line {
    key: "pause",
    name: "New card after a pause of",
    step: 0.1,
    range: (0.0, 10.0),
};

impl Items<'_> {
    pub fn caption_sections(&self) -> Vec<Section> {
        vec![self.speaking_word(), self.caption_cards()]
    }

    fn mode(&self) -> AnyElement {
        self.select(
            "Words show",
            MODES.map(mode_name),
            |clip| MODES.iter().position(|mode| *mode == mode_of(&clip.item)),
            |board, id, index| {
                let edit = CaptionsEdit {
                    mode: Some(MODES[index].to_string()),
                    ..CaptionsEdit::default()
                };
                edit_captions(board, id, &edit)
            },
        )
    }

    fn line(&self, line: &'static Line, now: f64, shown: String, is_own: bool) -> AnyElement {
        let (models, ids) = (self.models.clone(), self.ids.clone());
        let field = NumberField::new(line.key, line.name, now, shown, move |to, window, cx| {
            let planned = |board: &Board, value: f64, _| {
                for_all(board, &ids, |board, id| {
                    set_caption_lines(board, id, line.key, Some(value))
                })
            };
            change(&models, to, planned, window, cx);
        })
        .step(line.step)
        .range(line.range.0, line.range.1)
        .without_label()
        .width(FIELD)
        .disabled(self.locked.clone());
        let back = self.edit(move |board, id| set_caption_lines(board, id, line.key, None));
        let reset = is_own.then(|| {
            Button::icon(
                SharedString::from(format!("reset-{}", line.key)),
                Icon::Reset,
                format!("{}: back to automatic", line.name),
            )
            .height(theme::DENSE)
            .icon_size(12.0)
            .disabled(self.locked.clone())
            .on_press(move |_, window, cx| back(window, cx))
        });
        let control = div()
            .flex()
            .items_center()
            .gap(px(2.0))
            .children(reset)
            .child(field);
        row(line.name, control)
    }

    fn caption_cards(&self) -> Section {
        let project = &self.board.project;
        let item = self.item();
        let settings = CaptionSettings::new(item, &project.canvas, project.theme.as_ref());
        let own = item.lines.as_ref();
        let letters = settings.line_length as f64;
        let has_own_letters = own.is_some_and(|lines| lines.max_chars.is_some());
        let lines = self.select(
            "Lines",
            ["1 line", "2 lines"],
            {
                let project = project.clone();
                move |clip| {
                    let theme = project.theme.as_ref();
                    let settings = CaptionSettings::new(&clip.item, &project.canvas, theme);
                    Some(settings.lines - 1)
                }
            },
            |board, id, index| set_caption_lines(board, id, "maxLines", Some(index as f64 + 1.0)),
        );
        let fillers = self.switch(
            "Hide fillers such as um",
            |clip| clip.item.hide_fillers == Some(true),
            |board, id, is_on| {
                let edit = CaptionsEdit {
                    hide_fillers: Some(is_on),
                    ..CaptionsEdit::default()
                };
                edit_captions(board, id, &edit)
            },
        );
        let mut rows = vec![
            self.mode(),
            lines,
            self.line(&LETTERS, letters, letters.to_string(), has_own_letters),
            self.line(
                &SECONDS,
                settings.seconds,
                format!("{} s", settings.seconds),
                own.is_some_and(|lines| lines.max_seconds.is_some()),
            ),
            self.line(
                &PAUSE,
                settings.pause,
                format!("{} s", settings.pause),
                own.is_some_and(|lines| lines.pause.is_some()),
            ),
            fillers,
        ];
        if !self.board.desk().captions_cover_main(item) {
            rows.extend(self.cover());
        }
        Section::new("Cards", rows)
    }

    /// The edit has grown past its captions.
    fn cover(&self) -> [AnyElement; 2] {
        let edit = self.edit(|board, id| {
            let edit = CaptionsEdit {
                cover: true,
                ..CaptionsEdit::default()
            };
            edit_captions(board, id, &edit)
        });
        let cover = Button::secondary("cover-main", "Cover the whole edit")
            .height(theme::DENSE)
            .size(theme::SMALL)
            .disabled(self.locked.clone())
            .on_press(move |_, window, cx| edit(window, cx));
        [
            note("The edit is longer than these captions."),
            cover.into_any_element(),
        ]
    }

    /// How the word being said stands out.
    fn speaking_word(&self) -> Section {
        let shows_words = self.all(|clip| mode_of(&clip.item) != CaptionMode::Line);
        let why = (!shows_words.first).then_some(NEEDS_WORDS.to_string());
        let locked = self.locked.clone().or(why);
        let colour = self.highlight_colour("Colour of the word", "accent", USUAL_ACCENT, &locked);
        let fill = self.all(is_karaoke);
        let (models, ids) = (self.models.clone(), self.ids.clone());
        let fill = Select::new(
            "caption-fill",
            "Fill",
            ["The word being said", "Every word up to it"],
            fill.is_same.then_some(usize::from(fill.first)),
            move |index, window, cx| {
                let highlight = Highlight {
                    karaoke: Some(index == 1),
                    ..Highlight::default()
                };
                highlight_all(&models, &ids, Keep::Edit, &highlight, window, cx);
            },
        )
        .otherwise("Mixed")
        .disabled(locked.clone());
        let has_box = self.all(|clip| style_text(clip, "accentBox").is_some());
        let is_boxed = has_box.first && has_box.is_same;
        let edit = self.edit(move |board, id| {
            let highlight = Highlight {
                accent_box: Some((!is_boxed).then(|| BOX.to_string())),
                ..Highlight::default()
            };
            highlight_captions(board, id, &highlight)
        });
        let boxed = Switch::new("caption-box", "Box behind the word", is_boxed, {
            move |_, window, cx| edit(window, cx)
        })
        .disabled(locked.clone());
        let mut rows = vec![colour, row("Fill", fill), row("Box behind the word", boxed)];
        if is_boxed {
            rows.push(self.highlight_colour("Colour of the box", "accentBox", BOX, &locked));
        }
        Section::new("Word being said", rows)
    }

    fn highlight_colour(
        &self,
        name: &'static str,
        key: &'static str,
        usual: &'static str,
        locked: &Option<String>,
    ) -> AnyElement {
        let project = &self.board.project;
        let now = self.all(|clip| style_text(clip, key).unwrap_or_else(|| usual.to_string()));
        let mut shown = named(project, &now.first);
        if !now.is_same {
            shown.name = "Mixed".into();
        }
        let (models, ids) = (self.models.clone(), self.ids.clone());
        let field = ColourField::new(
            name,
            name,
            shown,
            offered(project),
            move |paint, window, cx| {
                let (keep, colour) = kept(&paint);
                let colour = Some(Some(colour.to_string()));
                let highlight = match key {
                    "accent" => Highlight {
                        accent: colour,
                        ..Highlight::default()
                    },
                    _ => Highlight {
                        accent_box: colour,
                        ..Highlight::default()
                    },
                };
                highlight_all(&models, &ids, keep, &highlight, window, cx);
            },
        );
        row(name, field.disabled(locked.clone()))
    }
}
