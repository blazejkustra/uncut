//! The font of a text: a list to search, each family in its own letters.

use std::cell::OnceCell;
use std::ops::Range;
use std::rc::Rc;

use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, App, AppContext as _, Context, Entity, InteractiveElement as _, IntoElement,
    KeyDownEvent, ParentElement as _, Render, Role, ScrollStrategy, SharedString,
    StatefulInteractiveElement as _, Styled as _, UniformListScrollHandle, Window, div, px,
    uniform_list,
};
use gpui_kit::component::input::{InputEvent, InputState};
use serde_json::Value as Json;
use uncut_core::text::{SHIPPED_SANS, has_shipped_fonts};
use uncut_model::{Id, Project};

use super::rows::{Items, note, row};
use super::text::style_text;
use crate::assets::Icon;
use crate::desk::Models;
use crate::kits::offer;
use crate::parts::{Button, Popups, Scrollbar, TextField, icon, words};
use crate::preferences::{prefer, preferences};
use crate::theme;
use crate::timeline::board::Board;
use crate::timeline::plan::{for_all, one, set_style};
use crate::values::{Keep, apply};

const WIDTH: f32 = 280.0;
const ROW: f32 = 32.0;
const MOST_ROWS: f32 = 11.0;
const MOST_RECENT: usize = 5;
/// What every project has: a name, and what the style keeps of it.
const OWN: [(&str, Option<&str>); 7] = [
    ("As in the look", None),
    ("Sans", Some("sans")),
    ("Mono", Some("mono")),
    ("Inter", Some("Inter")),
    ("DM Sans", Some("DM Sans")),
    ("JetBrains Mono", Some("JetBrains Mono")),
    ("DM Mono", Some("DM Mono")),
];

#[derive(Clone, Debug, PartialEq)]
struct Font {
    name: SharedString,
    value: Option<SharedString>,
}

#[derive(Clone, Debug, PartialEq)]
enum Line {
    Heading(&'static str),
    Font(Font),
}

impl Font {
    fn family(name: &SharedString) -> Self {
        Self {
            name: name.clone(),
            value: Some(name.clone()),
        }
    }

    /// The family its name is set in. None for those that depend on the project.
    fn sample(&self) -> Option<SharedString> {
        let value = self.value.as_ref()?;
        (value != "sans" && value != "mono").then(|| value.clone())
    }

    fn fits(&self, query: &str) -> bool {
        self.name.to_lowercase().contains(query)
    }
}

fn own() -> impl Iterator<Item = Font> {
    OWN.into_iter().map(|(name, value)| Font {
        name: name.into(),
        value: value.map(SharedString::from),
    })
}

/// The families on this Mac that a project can name, in the order of the alphabet.
fn sorted(mut families: Vec<String>) -> Vec<SharedString> {
    let is_plain = |letter: char| letter.is_ascii_alphanumeric() || " _-".contains(letter);
    let is_own = |family: &str| OWN.iter().any(|(name, _)| *name == family);
    families.retain(|family| !is_own(family) && !family.is_empty() && family.chars().all(is_plain));
    families.sort_by_cached_key(|family| (family.to_lowercase(), family.clone()));
    families.dedup();
    families.into_iter().map(SharedString::from).collect()
}

/// Read once.
fn installed(cx: &App) -> Rc<Vec<SharedString>> {
    thread_local! {
        static INSTALLED: OnceCell<Rc<Vec<SharedString>>> = const { OnceCell::new() };
    }
    let read = || Rc::new(sorted(cx.text_system().all_font_names()));
    INSTALLED.with(|installed| installed.get_or_init(read).clone())
}

fn has(families: &[SharedString], name: &str) -> bool {
    let is_it = |family: &str| family.eq_ignore_ascii_case(name);
    OWN.iter().any(|(own, _)| is_it(own)) || families.iter().any(|family| is_it(family))
}

fn lines(
    families: &[SharedString],
    brand: &[SharedString],
    recent: &[String],
    query: &str,
) -> Vec<Line> {
    let query = query.trim().to_lowercase();
    if !query.is_empty() {
        let others = families.iter().filter(|family| !brand.contains(family));
        let all = brand.iter().chain(others).map(Font::family);
        let all = own().chain(all);
        return all
            .filter(|font| font.fits(&query))
            .map(Line::Font)
            .collect();
    }
    let recent = recent
        .iter()
        .filter(|name| has(families, name) || has(brand, name));
    let recent: Vec<Line> = recent
        .map(|name| Line::Font(Font::family(&name.clone().into())))
        .collect();
    let group = |name: &'static str, fonts: Vec<Line>| {
        let heading = (!fonts.is_empty()).then_some(Line::Heading(name));
        heading.into_iter().chain(fonts)
    };
    let fonts = |names: &[SharedString]| names.iter().map(Font::family).map(Line::Font).collect();
    group("Brand", fonts(brand))
        .chain(own().map(Line::Font))
        .chain(group("Recent", recent))
        .chain(group("On this Mac", fonts(families)))
        .collect()
}

struct Picker {
    models: Models,
    ids: Vec<Id>,
    now: Option<SharedString>,
    brand: Vec<SharedString>,
    input: Entity<InputState>,
    lines: Rc<Vec<Line>>,
    /// By the arrow keys.
    chosen: Option<usize>,
    scroll: UniformListScrollHandle,
}

impl Picker {
    fn new(
        models: Models,
        ids: Vec<Id>,
        now: Option<SharedString>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let input = cx.new(|cx| InputState::new(window, cx).placeholder("Search fonts"));
        cx.subscribe_in(&input, window, |this, _, event, window, cx| match event {
            InputEvent::Change => this.list(cx),
            InputEvent::PressEnter { .. } => this.pick_chosen(window, cx),
            _ => {}
        })
        .detach();
        let mut picker = Self {
            models,
            ids,
            now,
            brand: offer(window, cx).fonts,
            input,
            lines: Rc::default(),
            chosen: None,
            scroll: UniformListScrollHandle::new(),
        };
        picker.list(cx);
        let now = picker.lines.iter().position(|line| picker.is_now(line));
        if let Some(now) = now {
            picker.scroll.scroll_to_item(now, ScrollStrategy::Center);
        }
        picker
    }

    fn focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.input.update(cx, |input, cx| input.focus(window, cx));
    }

    fn list(&mut self, cx: &mut Context<Self>) {
        let query = self.input.read(cx).value();
        let recent = &preferences(cx).recent_fonts;
        self.lines = Rc::new(lines(&installed(cx), &self.brand, recent, &query));
        self.chosen = None;
        self.scroll.scroll_to_item(0, ScrollStrategy::Top);
        cx.notify();
    }

    fn is_now(&self, line: &Line) -> bool {
        matches!(line, Line::Font(font) if font.value == self.now)
    }

    fn pick_chosen(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mut fonts = self.lines.iter().skip(self.chosen.unwrap_or(0));
        let font = fonts.find_map(|line| match line {
            Line::Font(font) => Some(font.clone()),
            Line::Heading(_) => None,
        });
        if let Some(font) = font {
            pick(&self.models, &self.ids, &font, window, cx);
        }
    }

    fn step(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let is_font = |index: &usize| matches!(self.lines[*index], Line::Font(_));
        let next = match (event.keystroke.key.as_str(), self.chosen) {
            ("down", None) => (0..self.lines.len()).find(is_font),
            ("down", Some(now)) => (now + 1..self.lines.len()).find(is_font),
            ("up", Some(now)) => (0..now).rev().find(is_font),
            _ => return,
        };
        cx.stop_propagation();
        if let Some(next) = next {
            self.chosen = Some(next);
            self.scroll.scroll_to_item(next, ScrollStrategy::Nearest);
            cx.notify();
        }
    }

    fn line(&self, index: usize, cx: &mut Context<Self>) -> AnyElement {
        let font = match &self.lines[index] {
            Line::Heading(name) => return heading(name),
            Line::Font(font) => font.clone(),
        };
        let is_now = font.value == self.now;
        let sample = font.sample();
        let name = words(font.name.clone(), theme::TITLE, theme::TEXT)
            .truncate()
            .when_some(sample, |it, family| it.font_family(family));
        let mark = is_now.then(|| icon(Icon::Check, 14.0, theme::TEXT_2));
        div()
            .id(("font", index))
            .role(Role::MenuItemRadio)
            .aria_label(font.name.clone())
            .aria_toggled(is_now.into())
            .w(px(WIDTH - 14.0))
            .h(px(ROW))
            .mx(px(6.0))
            .px(px(8.0))
            .flex()
            .items_center()
            .justify_between()
            .gap(px(8.0))
            .rounded(theme::RADIUS_CONTROL)
            .cursor_pointer()
            .hover(|style| style.bg(theme::HOVER))
            .when(self.chosen == Some(index), |it| it.bg(theme::ACTIVE))
            .on_click(cx.listener(move |this, _, window, cx| {
                let (models, ids) = (this.models.clone(), this.ids.clone());
                pick(&models, &ids, &font, window, cx);
            }))
            .child(div().flex_1().min_w_0().child(name))
            .children(mark)
            .into_any_element()
    }
}

fn pick(models: &Models, ids: &[Id], font: &Font, window: &mut Window, cx: &mut App) {
    if let Some(family) = font.sample() {
        prefer(cx, |preferences| {
            preferences.recent_fonts.retain(|known| *known != *family);
            preferences.recent_fonts.insert(0, family.to_string());
            preferences.recent_fonts.truncate(MOST_RECENT);
        });
    }
    let value = font.value.as_ref();
    let value = value.map_or(Json::Null, |value| Json::from(value.to_string()));
    let (models, ids) = (models.clone(), ids.to_vec());
    window.defer(cx, move |window, cx| {
        let planned = |board: &Board, _| {
            for_all(board, &ids, |board, id| {
                set_style(board, id, one("font", value.clone()), "Font of the text")
            })
        };
        apply(&models, Keep::Edit, planned, window, cx);
        Popups::close_panel_of(window, cx);
    });
}

fn heading(name: &'static str) -> AnyElement {
    div()
        .h(px(ROW))
        .px(px(14.0))
        .pb(px(4.0))
        .flex()
        .items_end()
        .child(words(name, theme::SMALL, theme::TEXT_3))
        .into_any_element()
}

impl Render for Picker {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let count = self.lines.len();
        let list = uniform_list(
            "font-list",
            count,
            cx.processor(|this, range: Range<usize>, _, cx| {
                range.map(|index| this.line(index, cx)).collect::<Vec<_>>()
            }),
        );
        let none = (count == 0).then(|| {
            words("No font has this name.", theme::SMALL, theme::TEXT_3)
                .px(px(14.0))
                .pt(px(8.0))
        });
        let field = TextField::new("Search fonts", &self.input).with_icon(Icon::Search);
        div()
            .id("font-picker")
            .role(Role::Dialog)
            .aria_label("Fonts")
            .w(px(WIDTH))
            .py(px(8.0))
            .flex()
            .flex_col()
            .gap(px(6.0))
            .capture_key_down(cx.listener(Self::step))
            .child(div().px(px(8.0)).child(field))
            .child(
                div()
                    .id("fonts")
                    .role(Role::Menu)
                    .aria_label("Fonts")
                    .relative()
                    .h(px(ROW * MOST_ROWS))
                    .child(list.track_scroll(&self.scroll).size_full())
                    .children(none)
                    .child(Scrollbar::new(
                        "fonts-bar",
                        &self.scroll.0.borrow().base_handle,
                    )),
            )
    }
}

/// The family a text asks for that this Mac doesn't have.
fn missing(project: &Project, font: Option<&str>, families: &[SharedString]) -> Option<String> {
    let name = font.unwrap_or("sans");
    let theme = project.theme.as_ref();
    let own = theme.and_then(|theme| theme.fonts.as_ref()?.get(name).cloned());
    let family = match (own, name) {
        (Some(family), _) => family,
        (None, "sans" | "mono") => return None,
        (None, family) => family.to_string(),
    };
    (!has(families, &family)).then_some(family)
}

impl Items<'_> {
    pub fn font(&self, window: &Window, cx: &App) -> Vec<AnyElement> {
        let mut families = installed(cx).to_vec();
        families.extend(offer(window, cx).fonts);
        let now = self.all(|clip| style_text(clip, "font").map(str::to_string));
        let value = now.first.clone().map(SharedString::from);
        let known = own().find(|font| font.value == value);
        let shown = match (now.is_same, known, &value) {
            (false, ..) => "Mixed".into(),
            (_, Some(font), _) => font.name,
            (_, None, value) => value.clone().unwrap_or_default(),
        };
        let gone = missing(&self.board.project, now.first.as_deref(), &families);
        let gone = gone.filter(|_| now.is_same);
        let (models, ids) = (self.models.clone(), self.ids.clone());
        let button = Button::quiet("Font", shown.clone())
            .named(format!("Font, {shown}"))
            .height(theme::DENSE)
            .size(theme::SMALL)
            .filled()
            .chevron()
            .disabled(self.locked.clone())
            .on_press(move |press, window, cx| {
                let (models, ids) = (models.clone(), ids.clone());
                let value = value.clone();
                let view = cx.new(|cx| Picker::new(models, ids, value, window, cx));
                Popups::panel_under(press, view.clone().into(), window, cx);
                view.update(cx, |picker, cx| picker.focus(window, cx));
            });
        let gone = gone.map(|family| {
            let other = match has_shipped_fonts(&self.board.project) {
                true => SHIPPED_SANS,
                false => "The system's font",
            };
            note(format!(
                "{family} is missing on this Mac. {other} stands in for it."
            ))
        });
        let choose = row(
            "Font",
            div().flex().flex_none().min_w(px(0.0)).child(button),
        );
        std::iter::once(choose).chain(gone).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn families() -> Vec<SharedString> {
        let names = [
            ".SF NS", "Zapfino", "avenir", "Arial", "DM Sans", "Übung", "Arial",
        ];
        sorted(names.map(str::to_string).into())
    }

    fn names(lines: &[Line]) -> Vec<&str> {
        let lines = lines.iter();
        lines
            .map(|line| match line {
                Line::Heading(name) => name,
                Line::Font(font) => font.name.as_ref(),
            })
            .collect()
    }

    #[test]
    fn the_list_has_the_projects_fonts_then_the_recent_ones_then_all() {
        let recent = ["Zapfino".to_string(), "Gone".to_string()];
        let all = lines(&families(), &[], &recent, "");
        let after = [
            "Recent",
            "Zapfino",
            "On this Mac",
            "Arial",
            "avenir",
            "Zapfino",
        ];
        assert_eq!(names(&all)[OWN.len()..], after);
        assert_eq!(
            names(&lines(&families(), &[], &recent, " A")),
            [
                "As in the look",
                "Sans",
                "DM Sans",
                "JetBrains Mono",
                "Arial",
                "avenir",
                "Zapfino",
            ]
        );
        let brand = lines(&families(), &["Lobster".into()], &recent, "");
        assert_eq!(names(&brand)[..3], ["Brand", "Lobster", "As in the look"]);
    }

    #[test]
    fn a_font_is_missing_by_its_own_name_or_by_the_themes() {
        let project = |theme: Json| {
            let project = serde_json::json!({
                "format": "uncut/0", "name": "Film", "theme": theme, "media": [], "tracks": [],
                "canvas": { "width": 1920, "height": 1080, "fps": 30 },
            });
            uncut_model::JsonField::from_value(project).unwrap()
        };
        let plain: Project = project(serde_json::json!({}));
        assert_eq!(missing(&plain, Some("ARIAL"), &families()), None);
        assert_eq!(missing(&plain, Some("mono"), &families()), None);
        assert_eq!(
            missing(&plain, Some("Papyrus X"), &families()).unwrap(),
            "Papyrus X"
        );
        let own = project(serde_json::json!({ "fonts": { "sans": "Brand Sans" } }));
        assert_eq!(missing(&own, None, &families()).unwrap(), "Brand Sans");
    }
}
