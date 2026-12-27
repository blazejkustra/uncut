use std::rc::Rc;

use gpui::prelude::FluentBuilder as _;
use gpui::{
    App, ElementId, IntoElement, ParentElement as _, RenderOnce, SharedString, Styled as _, Window,
    div, px,
};

use super::{Button, Entry, Item, Popups};
use crate::theme;

type OnPick = Rc<dyn Fn(usize, &mut Window, &mut App)>;

/// One of a list: a button with the choice on it, and a menu with all of them.
#[derive(IntoElement)]
pub struct Select {
    id: ElementId,
    name: SharedString,
    choices: Vec<SharedString>,
    chosen: Option<usize>,
    /// Stands there when none is chosen.
    otherwise: SharedString,
    disabled: Option<SharedString>,
    is_plain: bool,
    is_at_edge: bool,
    shown: Option<SharedString>,
    on_pick: OnPick,
}

impl Select {
    pub fn new(
        id: impl Into<ElementId>,
        name: impl Into<SharedString>,
        choices: impl IntoIterator<Item = impl Into<SharedString>>,
        chosen: Option<usize>,
        on_pick: impl Fn(usize, &mut Window, &mut App) + 'static,
    ) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            choices: choices.into_iter().map(Into::into).collect(),
            chosen,
            otherwise: "None".into(),
            disabled: None,
            is_plain: false,
            is_at_edge: false,
            shown: None,
            on_pick: Rc::new(on_pick),
        }
    }

    pub fn otherwise(mut self, words: impl Into<SharedString>) -> Self {
        self.otherwise = words.into();
        self
    }

    /// A plain one whose arrow ends where the row ends.
    pub fn at_the_edge(mut self) -> Self {
        self.is_at_edge = true;
        self
    }

    /// Without a ground of its own, in the size of the text around it.
    pub fn plain(mut self) -> Self {
        self.is_plain = true;
        self
    }

    /// Shorter words for the button, whose name still tells all of it.
    pub fn shown(mut self, words: impl Into<SharedString>) -> Self {
        self.shown = Some(words.into());
        self
    }

    pub fn disabled(mut self, reason: Option<impl Into<SharedString>>) -> Self {
        self.disabled = reason.map(Into::into);
        self
    }
}

impl RenderOnce for Select {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let shown = self
            .chosen
            .and_then(|index| self.choices.get(index).cloned());
        let whole = shown.unwrap_or(self.otherwise);
        let shown = self.shown.unwrap_or(whole.clone());
        let (choices, chosen, pick) = (self.choices, self.chosen, self.on_pick);
        let button = Button::quiet(self.id, shown)
            .named(format!("{}, {whole}", self.name))
            .height(theme::DENSE)
            .narrows()
            .chevron()
            .disabled(self.disabled)
            .on_press(move |press, window, cx| {
                let entries = choices.iter().enumerate().map(|(index, words)| {
                    let pick = pick.clone();
                    let item = Item::new(words.clone(), move |window, cx| pick(index, window, cx));
                    Entry::from(item.checked(chosen == Some(index)))
                });
                Popups::menu_under_right(press, entries.collect(), window, cx);
            });
        let button = match self.is_plain {
            true => button.colour(theme::TEXT_2),
            false => button.size(theme::SMALL).filled(),
        };
        div()
            .flex()
            .flex_initial()
            .min_w(px(0.0))
            .when(self.is_at_edge, |it| it.mr(px(-8.0)))
            .child(button)
    }
}
