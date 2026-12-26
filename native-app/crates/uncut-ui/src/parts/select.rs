use std::rc::Rc;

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
            on_pick: Rc::new(on_pick),
        }
    }

    pub fn otherwise(mut self, words: impl Into<SharedString>) -> Self {
        self.otherwise = words.into();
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
        let shown = shown.unwrap_or(self.otherwise);
        let (choices, chosen, pick) = (self.choices, self.chosen, self.on_pick);
        let button = Button::quiet(self.id, shown.clone())
            .named(format!("{}, {shown}", self.name))
            .size(theme::SMALL)
            .height(theme::DENSE)
            .chevron()
            .filled()
            .disabled(self.disabled)
            .on_press(move |press, window, cx| {
                let entries = choices.iter().enumerate().map(|(index, words)| {
                    let pick = pick.clone();
                    let item = Item::new(words.clone(), move |window, cx| pick(index, window, cx));
                    Entry::from(item.checked(chosen == Some(index)))
                });
                Popups::menu_under_right(press, entries.collect(), window, cx);
            });
        div().flex().flex_none().min_w(px(0.0)).child(button)
    }
}
