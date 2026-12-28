//! The rows of a section. Each edits every item it stands for.

use std::sync::Arc;

use gpui::{
    AnyElement, App, InteractiveElement as _, IntoElement, ParentElement as _, Role, SharedString,
    StatefulInteractiveElement as _, Styled as _, Window, div, px,
};
use uncut_model::{Id, Item};

use crate::agent::Chip;
use crate::assets::Icon;
use crate::desk::Models;
use crate::menus::add_chips;
use crate::parts::{Button, ColourField, Diamond, Keyed, Look as _, Paint, Select, Switch, words};
use crate::theme;
use crate::timeline::board::{Board, Clip};
use crate::timeline::plan::{
    self, Planned, for_all, has_place, is_keyed, key_value, keys_of, property_of,
};
use crate::values::effects::{MASK, Param};
use crate::values::{
    Keep, Shared, Value, apply, is_sound, local_frame, named, offered, shared, value_field,
    value_slider,
};

/// The items a section is about, led by one of them.
pub struct Items<'a> {
    pub models: &'a Models,
    pub board: &'a Arc<Board>,
    pub ids: Vec<Id>,
    pub lead: &'a Clip,
    /// Why nothing about them can change. Those that are locked are left out of an edit.
    pub locked: Option<String>,
}

pub const NAME: f32 = 84.0;
pub const FIELD: f32 = 64.0;
pub const KEY: f32 = 16.0;

pub fn row(name: impl Into<SharedString>, control: impl IntoElement) -> AnyElement {
    div()
        .flex()
        .items_center()
        .justify_between()
        .gap(px(8.0))
        .min_h(px(28.0))
        .child(words(name, theme::SMALL, theme::TEXT_2).flex_none())
        .child(control)
        .into_any_element()
}

pub fn fact(name: impl Into<SharedString>, value: impl Into<SharedString>) -> AnyElement {
    let name = name.into();
    let value = value.into();
    let shown = words(value.clone(), theme::SMALL, theme::TEXT)
        .font_weight(theme::MEDIUM)
        .figures()
        .truncate();
    div()
        .id(name.clone())
        .role(Role::Label)
        .aria_label(format!("{name}, {value}"))
        .child(row(name, shown))
        .into_any_element()
}

/// A name over a control as wide as the column.
pub fn over(name: impl Into<SharedString>, control: impl IntoElement) -> AnyElement {
    div()
        .flex()
        .flex_col()
        .py(px(4.0))
        .gap(px(2.0))
        .child(words(name, theme::SMALL, theme::TEXT_2))
        .child(control)
        .into_any_element()
}

pub fn note(text: impl Into<SharedString>) -> AnyElement {
    let text = text.into();
    words(text.clone(), theme::SMALL, theme::TEXT_3)
        .id(text.clone())
        .role(Role::Label)
        .aria_label(text)
        .whitespace_normal()
        .py(px(4.0))
        .into_any_element()
}

impl<'a> Items<'a> {
    pub fn new(models: &'a Models, board: &'a Arc<Board>, ids: Vec<Id>, lead: &'a Clip) -> Self {
        let places = ids.iter().filter_map(|id| board.find(id));
        let locks: Option<Vec<_>> = places.map(|at| board.lock_of(at)).collect();
        let locked = locks.and_then(|locks| locks.into_iter().next());
        Self {
            models,
            board,
            ids,
            lead,
            locked,
        }
    }

    pub fn all<T: PartialEq>(&self, read: impl Fn(&Clip) -> T) -> Shared<T> {
        let clips = self.ids.iter().filter_map(|id| self.board.clip(id));
        shared(clips.map(&read)).unwrap_or(Shared {
            first: read(self.lead),
            is_same: true,
        })
    }

    pub fn item(&self) -> &Item {
        &self.lead.item
    }

    /// Makes one edit of all the items.
    pub fn edit(
        &self,
        plan: impl Fn(&Board, &str) -> Planned + 'static,
    ) -> impl Fn(&mut Window, &mut App) + 'static {
        let (models, ids) = (self.models.clone(), self.ids.clone());
        move |window, cx| {
            let planned = |board: &Board, _| for_all(board, &ids, &plan);
            apply(&models, Keep::Edit, planned, window, cx);
        }
    }

    pub fn to_chat(&self, id: SharedString, what: &str, chips: Vec<Chip>) -> Button {
        let models = self.models.clone();
        Button::icon(id, Icon::Mention, format!("Add {what} to the chat"))
            .icon_size(12.0)
            .height(theme::DENSE)
            .icon_colour(theme::TEXT_3)
            .on_press(move |_, _, cx| add_chips(chips.clone(), &models, cx))
    }

    fn keyed(&self, value: Value, cx: &App) -> Option<Keyed> {
        let property = property_of(value).filter(|_| has_place(self.item()))?;
        let frame = self.models.transport.read(cx).frame();
        let is_here = |clip: &Clip| {
            let local = local_frame(clip, frame);
            let mut keys = keys_of(&clip.item).iter();
            clip.holds(frame)
                && keys.any(|key| key.frame == local && key_value(key, property).is_some())
        };
        Some(match is_keyed(&self.lead.item, property) {
            true if is_here(self.lead) => Keyed::Here,
            true => Keyed::Elsewhere,
            false => Keyed::No,
        })
    }

    pub fn diamond(&self, value: Value, cx: &App) -> Option<Diamond> {
        let keyed = self.keyed(value, cx).filter(|_| self.locked.is_none())?;
        let (models, ids) = (self.models.clone(), self.ids.clone());
        let id = SharedString::from(format!("{} key", value.id()));
        Some(Diamond::new(
            id,
            value.name().to_lowercase(),
            keyed,
            move |window, cx| {
                let planned = |board: &Board, frame: f64| {
                    for_all(board, &ids, |board, id| {
                        plan::toggle_key(board, id, value, frame)
                    })
                };
                apply(&models, Keep::Edit, planned, window, cx);
            },
        ))
    }

    /// Its name, its slider if it has one, its number and its key.
    pub fn value(&self, value: Value, cx: &App) -> AnyElement {
        let slider = value_slider(self.models, self.board, &self.ids, value, cx);
        let rail = match slider {
            Some(slider) => slider.disabled(self.locked.is_some()).into_any_element(),
            None => div().into_any_element(),
        };
        self.value_with(value, rail, cx)
    }

    /// A value with another control before its number.
    pub fn value_with(&self, value: Value, before: AnyElement, cx: &App) -> AnyElement {
        let field = value_field(self.models, self.board, &self.ids, value, cx);
        div()
            .flex()
            .items_center()
            .gap(px(8.0))
            .h(px(28.0))
            .child(
                field
                    .leading_label(NAME, before)
                    .width(FIELD)
                    .disabled(self.locked.clone()),
            )
            .children(self.keeps_room_for_key(value).then(|| {
                div()
                    .flex_none()
                    .size(px(KEY))
                    .children(self.diamond(value, cx))
            }))
            .into_any_element()
    }

    /// A value among others with keys keeps the room of one too, so that the numbers line up.
    fn keeps_room_for_key(&self, value: Value) -> bool {
        let is_among_keys = match value {
            Value::Width | Value::Height | Value::Rotation | Value::Radius => true,
            Value::Effect(param) => param.module == MASK,
            _ => false,
        };
        (is_among_keys || property_of(value).is_some()) && !is_sound(self.board, self.lead)
    }

    /// Two short values side by side.
    pub fn pair(&self, left: Value, right: Value, cx: &App) -> AnyElement {
        let side = |value: Value| {
            let field = value_field(self.models, self.board, &self.ids, value, cx);
            div()
                .flex()
                .flex_1()
                .items_center()
                .gap(px(6.0))
                .child(field.label_inside().filling().disabled(self.locked.clone()))
                .children(self.diamond(value, cx))
        };
        div()
            .flex()
            .items_center()
            .gap(px(10.0))
            .h(px(28.0))
            .child(side(left))
            .child(side(right))
            .into_any_element()
    }

    pub fn numbers(&self, params: &'static [Param], cx: &App) -> Vec<AnyElement> {
        let rows = params
            .iter()
            .map(|param| self.value(Value::Effect(param), cx));
        rows.collect()
    }

    pub fn switch(
        &self,
        name: &'static str,
        read: impl Fn(&Clip) -> bool,
        plan: impl Fn(&Board, &str, bool) -> Planned + 'static,
    ) -> AnyElement {
        let now = self.all(read);
        let is_on = now.first && now.is_same;
        let edit = self.edit(move |board, id| plan(board, id, !is_on));
        let switch = Switch::new(name, name, is_on, move |_, window, cx| edit(window, cx));
        row(name, switch.disabled(self.locked.clone()))
    }

    /// `chosen` finds the item's choice in the list.
    pub fn select(
        &self,
        name: impl Into<SharedString>,
        choices: impl IntoIterator<Item = impl Into<SharedString>>,
        chosen: impl Fn(&Clip) -> Option<usize>,
        plan: impl Fn(&Board, &str, usize) -> Planned + 'static,
    ) -> AnyElement {
        let name = name.into();
        row(name.clone(), self.choice(name, choices, chosen, plan))
    }

    /// The control of `select`, for a row with more in it.
    pub fn choice(
        &self,
        name: SharedString,
        choices: impl IntoIterator<Item = impl Into<SharedString>>,
        chosen: impl Fn(&Clip) -> Option<usize>,
        plan: impl Fn(&Board, &str, usize) -> Planned + 'static,
    ) -> Select {
        let (models, ids) = (self.models.clone(), self.ids.clone());
        self.choice_of(name, choices, chosen, move |index, window, cx| {
            let planned =
                |board: &Board, _| for_all(board, &ids, |board, id| plan(board, id, index));
            apply(&models, Keep::Edit, planned, window, cx);
        })
    }

    /// The same, for a choice that is more than one edit.
    pub fn choice_of(
        &self,
        name: SharedString,
        choices: impl IntoIterator<Item = impl Into<SharedString>>,
        chosen: impl Fn(&Clip) -> Option<usize>,
        choose: impl Fn(usize, &mut Window, &mut App) + 'static,
    ) -> Select {
        let now = self.all(chosen);
        let select = Select::new(
            name.clone(),
            name.clone(),
            choices,
            now.first.filter(|_| now.is_same),
            choose,
        );
        let select = match now.is_same {
            true => select.otherwise("Custom"),
            false => select.otherwise("Mixed"),
        };
        select.disabled(self.locked.clone())
    }

    pub fn colour(
        &self,
        name: impl Into<SharedString>,
        read: impl Fn(&Clip) -> String,
        plan: impl Fn(&Board, &str, &str) -> Planned + 'static,
    ) -> AnyElement {
        let name = name.into();
        row(name.clone(), self.paint(name, read, plan))
    }

    /// The control of `colour`, for a row with more in it.
    pub fn paint(
        &self,
        name: SharedString,
        read: impl Fn(&Clip) -> String,
        plan: impl Fn(&Board, &str, &str) -> Planned + 'static,
    ) -> ColourField {
        let project = &self.board.project;
        let now = self.all(read);
        let mut shown = named(project, &now.first);
        if now.first.is_empty() {
            shown.name = "Default".into();
        }
        if !now.is_same {
            shown.name = "Mixed".into();
        }
        let (models, ids) = (self.models.clone(), self.ids.clone());
        let field = ColourField::new(
            name.clone(),
            name.clone(),
            shown,
            offered(project),
            move |paint, window, cx| {
                let (keep, colour) = kept(&paint);
                let planned =
                    |board: &Board, _| for_all(board, &ids, |board, id| plan(board, id, colour));
                apply(&models, keep, planned, window, cx);
            },
        );
        field.disabled(self.locked.clone())
    }
}

pub fn kept(paint: &Paint) -> (Keep, &str) {
    match paint {
        Paint::Drag(colour) => (Keep::Draft, colour),
        Paint::Set(colour) => (Keep::Edit, colour),
        Paint::Back => (Keep::Nothing, ""),
    }
}
