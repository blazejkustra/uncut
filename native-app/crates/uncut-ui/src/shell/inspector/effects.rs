//! The effects of clips: each with its settings, on or off, and out again.

use gpui::{
    AnyElement, App, InteractiveElement as _, IntoElement as _, ParentElement as _, Role,
    SharedString, StatefulInteractiveElement as _, Styled as _, Window, div, px,
};
use serde_json::Value as Json;

use super::rows::Items;
use super::section::Section;
use crate::assets::Icon;
use crate::parts::{Button, Entry, Item, Popups, Switch, words};
use crate::shell::chat::effect_chip;
use crate::theme;
use crate::timeline::board::{Board, Clip};
use crate::timeline::plan::{
    add_effect, bypass_effect, is_active, remove_effect, set_effect_choice, used,
};
use crate::values::effects::{Choice, EFFECTS, Effect};

pub fn has_effect(clip: &Clip, module: &str) -> bool {
    let effects = clip.item.effects.as_deref().unwrap_or_default();
    used(effects, module).is_some()
}

impl Items<'_> {
    pub fn effects(&self, cx: &App) -> Section {
        let mut rows: Vec<AnyElement> = Vec::new();
        for effect in &EFFECTS {
            if let Some(clips) = self.only(|clip| has_effect(clip, effect.module)) {
                rows.extend(clips.effect(effect, self.ids.len(), cx));
            }
        }
        rows.extend(self.shaders());
        rows.push(self.add_effect());
        Section::new("Effects", rows)
    }

    fn effect(&self, effect: &'static Effect, among: usize, cx: &App) -> Vec<AnyElement> {
        let remove = self.edit(move |board, id| remove_effect(board, id, effect.module));
        let mut rows = vec![self.effect_title(effect.name, effect.module, among, remove)];
        if self.is_on(effect.module) {
            rows.extend(self.effect_rows(effect, cx));
            rows.extend(self.seen_for(effect.module, cx));
        }
        rows
    }

    pub fn is_on(&self, module: &str) -> bool {
        is_active(self.item().effects.as_deref().unwrap_or_default(), module)
    }

    /// Its name, and how many of so many clips have it when some don't.
    pub fn effect_title(
        &self,
        name: &str,
        module: &str,
        among: usize,
        remove: impl Fn(&mut Window, &mut App) + 'static,
    ) -> AnyElement {
        let is_on = self.is_on(module);
        let of = module.to_string();
        let flip = self.edit(move |board, id| bypass_effect(board, id, &of, is_on));
        let count = self.ids.len();
        let share = (count < among).then(|| {
            div()
                .id(SharedString::from(format!("{name} clips")))
                .role(Role::Label)
                .aria_label(format!("{name} is on {count} of {among} clips"))
                .flex_none()
                .child(words(
                    format!("{count} of {among}"),
                    theme::SMALL,
                    theme::TEXT_3,
                ))
        });
        let title = words(name.to_string(), theme::SMALL, theme::TEXT)
            .font_weight(theme::MEDIUM)
            .truncate();
        let name = SharedString::from(name.to_string());
        div()
            .flex()
            .items_center()
            .gap(px(8.0))
            .h(px(28.0))
            .mt(px(4.0))
            .child(title)
            .children(share)
            .child(div().flex_1())
            .child(self.effect_to_chat(&name, module))
            .child(
                Button::icon(
                    (name.clone(), 1usize),
                    Icon::Close,
                    format!("Remove {}", name.to_lowercase()),
                )
                .icon_size(12.0)
                .height(20.0)
                .disabled(self.locked.clone())
                .on_press(move |_, window, cx| remove(window, cx)),
            )
            .child(
                Switch::new(name.clone(), name, is_on, move |_, window, cx| {
                    flip(window, cx)
                })
                .disabled(self.locked.clone()),
            )
            .into_any_element()
    }

    fn effect_to_chat(&self, name: &SharedString, module: &str) -> Button {
        let fps = self.board.fps;
        let clips = self.ids.iter().filter_map(|id| self.board.clip(id));
        let chips = clips.filter_map(|clip| {
            let effects = clip.item.effects.as_deref()?;
            effect_chip(clip, used(effects, module)?, fps)
        });
        let id = SharedString::from(format!("{name} to chat"));
        self.to_chat(id, &name.to_lowercase(), chips.collect())
            .height(20.0)
    }

    pub fn effect_rows(&self, effect: &'static Effect, cx: &App) -> Vec<AnyElement> {
        let choices = effect.choices.iter();
        let choices = choices.map(|choice| self.effect_choice(effect.module, choice));
        choices.chain(self.numbers(effect.params, cx)).collect()
    }

    fn effect_choice(&self, module: &'static str, choice: &'static Choice) -> AnyElement {
        let param = move |clip: &Clip, key: &str| -> Option<Json> {
            let effects = clip.item.effects.as_deref()?;
            used(effects, module)?.params.as_ref()?.get(key).cloned()
        };
        match choice {
            Choice::One { key, name, of } => self.select(
                *name,
                of.iter().map(|(_, name)| *name),
                move |clip| {
                    let now = param(clip, key);
                    let now = now.as_ref().and_then(Json::as_str).unwrap_or(of[0].0);
                    of.iter().position(|(it, _)| *it == now)
                },
                move |board, id, index| {
                    set_effect_choice(board, id, module, key, of[index].0.into())
                },
            ),
            Choice::Switch { key, name } => self.switch(
                name,
                move |clip| param(clip, key) == Some(Json::Bool(true)),
                move |board, id, is_on| {
                    let value = if is_on { Json::Bool(true) } else { Json::Null };
                    set_effect_choice(board, id, module, key, value)
                },
            ),
            Choice::Colour { key, name, default } => self.colour(
                *name,
                move |clip| {
                    let now = param(clip, key);
                    now.as_ref()
                        .and_then(Json::as_str)
                        .unwrap_or(default)
                        .to_string()
                },
                move |board, id, colour| set_effect_choice(board, id, module, key, colour.into()),
            ),
        }
    }

    fn add_effect(&self) -> AnyElement {
        let clips = || self.ids.iter().filter_map(|id| self.board.clip(id));
        let is_free = |effect: &&Effect| clips().any(|clip| !has_effect(clip, effect.module));
        let free: Vec<_> = EFFECTS
            .iter()
            .filter(is_free)
            .map(|effect| {
                let add = self.edit(move |board: &Board, id: &str| add_effect(board, id, effect));
                (effect.name, std::rc::Rc::new(add))
            })
            .collect();
        let button = Button::quiet("add-effect", "Add an effect")
            .with_icon(Icon::Plus)
            .size(theme::SMALL)
            .height(theme::DENSE)
            .colour(theme::TEXT_2)
            .on_press(move |press, window, cx| {
                let entries = free.iter().map(|(name, add)| {
                    let add = add.clone();
                    Entry::from(Item::new(*name, move |window, cx| add(window, cx)))
                });
                Popups::menu_under(press, entries.collect(), window, cx);
            });
        div()
            .flex()
            .h(px(28.0))
            .items_center()
            .ml(px(-8.0))
            .child(button)
            .into_any_element()
    }
}
