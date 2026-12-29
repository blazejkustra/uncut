//! Words that are typed: of a text, or a property of a component. They show in the picture as they
//! are typed and are one edit when the field is left.

use std::sync::Arc;

use gpui::{
    AnyElement, App, AppContext as _, Context, Entity, Focusable as _, InteractiveElement as _,
    IntoElement, ParentElement as _, SharedString, Styled as _, Subscription, Window, div, px,
};
use gpui_kit::component::input::{Enter, Escape, InputEvent, TextareaState};
use serde_json::Value as Json;
use uncut_model::{Id, Object};
use uncut_script::FoundElements;

use super::Inspector;
use crate::accent::accent_button;
use crate::desk::Models;
use crate::parts::{Button, Look as _, bare_textarea, go_home};
use crate::theme;
use crate::timeline::board::Board;
use crate::timeline::plan::{
    Planned, change_element, rename_project, set_entry, set_prop, set_text,
};
use crate::values::{Keep, apply_typed};

/// What the words belong to.
#[derive(Clone, Debug, PartialEq)]
pub enum Target {
    /// The project's.
    Name,
    Text(Id),
    Property(Id, String),
    /// Names of a component, with commas between them.
    Names(Id, String),
    Entry(Cell),
    Element(ElementWords),
}

/// The words of an element of a graphic.
#[derive(Clone, Debug, PartialEq)]
pub struct ElementWords {
    pub item: Id,
    pub found: Arc<FoundElements>,
    pub key: String,
}

impl ElementWords {
    /// Without words it says what the graphic says.
    fn plan(&self, board: &Board, words: &str) -> Planned {
        let text = match words.is_empty() {
            true => Json::Null,
            false => words.into(),
        };
        let set = Object::from_iter([("text".to_string(), text)]);
        change_element(board, &self.item, &self.found, &self.key, set, "Change")
    }
}

/// A field of one entry of a component's list.
#[derive(Clone, Debug, PartialEq)]
pub struct Cell {
    pub item: Id,
    pub list: String,
    pub index: usize,
    pub field: String,
    pub reads: Reads,
    pub is_required: bool,
}

/// What typed words mean.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Reads {
    Words,
    /// With commas between them.
    Names,
    Numbers,
}

impl Reads {
    fn value(self, words: &str) -> Json {
        let parts = words
            .split(',')
            .map(str::trim)
            .filter(|part| !part.is_empty());
        match self {
            Self::Words => words.into(),
            Self::Names => parts.map(Json::from).collect(),
            Self::Numbers => parts.filter_map(|part| part.parse::<f64>().ok()).collect(),
        }
    }
}

impl Cell {
    fn plan(&self, board: &Board, words: &str) -> Planned {
        let is_gone = words.trim().is_empty() && !self.is_required;
        let value = if is_gone {
            Json::Null
        } else {
            self.reads.value(words)
        };
        set_entry(
            board,
            &self.item,
            (&self.list, self.index, &self.field),
            value,
        )
    }
}

impl Target {
    fn plan(&self, board: &Board, words: &str) -> Planned {
        match self {
            Self::Name => rename_project(board, words),
            Self::Text(id) => set_text(board, id, words),
            Self::Property(id, key) => set_prop(board, id, key, words.into()),
            Self::Names(id, key) => set_prop(board, id, key, Reads::Names.value(words)),
            Self::Entry(cell) => cell.plan(board, words),
            Self::Element(element) => element.plan(board, words),
        }
    }
}

pub struct Typed {
    target: Target,
    input: Entity<TextareaState>,
    /// As the project has them.
    kept: String,
    /// Someone typed and hasn't left the field.
    is_open: bool,
    _events: Subscription,
}

impl Typed {
    fn new(
        models: &Models,
        target: Target,
        kept: String,
        window: &mut Window,
        cx: &mut Context<Inspector>,
    ) -> Self {
        let shown = kept.clone();
        let is_line = target == Target::Name;
        let input = cx.new(|cx| {
            let input = TextareaState::new(window, cx);
            let input = match is_line {
                true => input.rows(1).soft_wrap(false),
                false => input.auto_grow(1, 6),
            };
            input.default_value(shown)
        });
        let (models, wanted) = (models.clone(), target.clone());
        let events = cx.subscribe_in(&input, window, move |this, input, event, window, cx| {
            if matches!(event, InputEvent::Blur) {
                this.finish_typing(&wanted, window, cx);
            }
            if matches!(event, InputEvent::Change) {
                this.open_words(&wanted);
                let words = input.read(cx).value().to_string();
                write(&models, Keep::Draft, wanted.clone(), words, window, cx);
            }
        });
        Self {
            target,
            input,
            kept,
            is_open: false,
            _events: events,
        }
    }

    pub fn is_about(&self, selected: &[Id]) -> bool {
        if self.target == Target::Name {
            return selected.is_empty();
        }
        let (Target::Text(id)
        | Target::Property(id, _)
        | Target::Names(id, _)
        | Target::Entry(Cell { item: id, .. })
        | Target::Element(ElementWords { item: id, .. })) = &self.target
        else {
            return false;
        };
        selected.contains(id)
    }

    fn has_focus(&self, window: &Window, cx: &App) -> bool {
        self.input.read(cx).focus_handle(cx).is_focused(window)
    }

    /// Takes what another edit made of the words, unless they are being typed.
    fn follow(&mut self, now: &str, window: &mut Window, cx: &mut App) {
        if self.kept != now && !self.has_focus(window, cx) {
            self.kept = now.to_string();
            self.input
                .update(cx, |input, cx| input.set_value(now.to_string(), window, cx));
        }
    }
}

fn write(
    models: &Models,
    keep: Keep,
    target: Target,
    words: String,
    window: &mut Window,
    cx: &mut App,
) {
    let models = models.clone();
    window.defer(cx, move |window, cx| {
        let planned = |board: &Board| target.plan(board, &words);
        apply_typed(&models, keep, planned, planned, window, cx);
    });
}

impl Inspector {
    fn open_words(&mut self, target: &Target) {
        let mut typed = self.typed.iter_mut();
        if let Some(typed) = typed.find(|it| it.target == *target) {
            typed.is_open = true;
        }
    }

    /// Lets go of the fields of what isn't selected any more. A field that goes together with the
    /// focus never hears that it lost it.
    pub fn drop_words(&mut self, selected: &[Id], window: &mut Window, cx: &mut Context<Self>) {
        let gone = self.typed.iter().filter(|typed| !typed.is_about(selected));
        let open = gone.filter(|typed| typed.is_open);
        let open: Vec<Target> = open.map(|typed| typed.target.clone()).collect();
        for target in open {
            self.finish_typing(&target, window, cx);
        }
        self.typed.retain(|typed| typed.is_about(selected));
    }

    /// Makes one edit of what was typed, if it is new.
    fn finish_typing(&mut self, target: &Target, window: &mut Window, cx: &mut Context<Self>) {
        let Some(typed) = self.typed.iter_mut().find(|it| it.target == *target) else {
            return;
        };
        let words = typed.input.read(cx).value().to_string();
        let keep = match words == typed.kept {
            true => Keep::Nothing,
            false => Keep::Edit,
        };
        typed.kept.clone_from(&words);
        typed.is_open = false;
        write(&self.models, keep, target.clone(), words, window, cx);
    }

    fn input_of(&self, target: &Target) -> Option<Entity<TextareaState>> {
        let typed = self.typed.iter().find(|it| it.target == *target)?;
        Some(typed.input.clone())
    }

    pub fn accent(&self, target: &Target, cx: &mut Context<Self>) -> Option<Button> {
        let (this, own) = (cx.weak_entity(), target.clone());
        let keep = move |window: &mut Window, cx: &mut App| {
            this.update(cx, |this, cx| this.finish_typing(&own, window, cx))
                .ok();
        };
        Some(accent_button(&self.input_of(target)?, keep))
    }

    /// Selects the words of a field that is about to show.
    pub fn write_in(&mut self, target: &Target, window: &mut Window, cx: &mut Context<Self>) {
        let input = self.input_of(target);
        window.defer(cx, move |window, cx| {
            let Some(input) = input else { return };
            input.update(cx, |input, cx| {
                input.focus(window, cx);
                input.select_all(window, cx);
            });
        });
    }

    fn leave_words(&mut self, target: &Target, window: &mut Window, cx: &mut Context<Self>) {
        cx.stop_propagation();
        self.finish_typing(target, window, cx);
        go_home(window, cx);
    }

    /// The field of these words, the same one for as long as they are in sight.
    pub fn typed(
        &mut self,
        target: Target,
        name: SharedString,
        now: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let known = self.typed.iter().position(|it| it.target == target);
        let at = known.unwrap_or_else(|| {
            let typed = Typed::new(&self.models, target, now.to_string(), window, cx);
            self.typed.push(typed);
            self.typed.len() - 1
        });
        // Only the window in front says that a field lost the focus.
        match self.typed[at].is_open && !self.typed[at].has_focus(window, cx) {
            true => self.finish_typing(&self.typed[at].target.clone(), window, cx),
            false => self.typed[at].follow(now, window, cx),
        }
        let (target, own) = (self.typed[at].target.clone(), self.typed[at].target.clone());
        let field = bare_textarea(name.clone(), &self.typed[at].input, theme::SMALL);
        div()
            .id(name)
            .w_full()
            .my(px(2.0))
            .px(px(2.0))
            .rounded(theme::RADIUS_CONTROL)
            .bg(theme::RAISED)
            .border_1()
            .border_color(theme::CLEAR)
            .hover(|style| style.border_color(theme::BORDER_STRONG))
            .type_size(theme::SMALL)
            .capture_action(cx.listener(move |this, _: &Escape, window, cx| {
                this.leave_words(&target, window, cx);
            }))
            .capture_action(cx.listener(move |this, enter: &Enter, window, cx| {
                if enter.secondary || own == Target::Name {
                    this.leave_words(&own, window, cx);
                }
            }))
            .child(field)
            .into_any_element()
    }
}
