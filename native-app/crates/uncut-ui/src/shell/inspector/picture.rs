//! The sections of a clip's picture.

use gpui::{AnyElement, App, IntoElement as _, ParentElement as _, Styled as _, div, px};
use serde_json::Value as Json;
use uncut_model::{Fit, ItemType};

use super::rows::{Items, row};
use super::section::Section;
use crate::assets::Icon;
use crate::number;
use crate::parts::{Button, Entry, Item, Popups, Switch, words};
use crate::theme;
use crate::timeline::board::Board;
use crate::timeline::plan::{
    self, RAMPS, SPEEDS, add_effect, bypass_effect, is_active, is_ramped, ramp_of, remove_effect,
    set_effect_choice, set_look, set_transition, used,
};
use crate::values::effects::{
    ADJUSTMENTS, CROP, Choice, EFFECTS, Effect, LOOK, LOOK_STRENGTH, LOOKS,
};
use crate::values::{Value, transition_cut};

const FITS: [(Fit, &str); 3] = [
    (Fit::Contain, "Fit inside"),
    (Fit::Cover, "Fill"),
    (Fit::Fill, "Stretch"),
];

impl Items<'_> {
    fn has_effect(&self, module: &str) -> bool {
        let effects = self.item().effects.as_deref().unwrap_or_default();
        used(effects, module).is_some()
    }

    pub fn transform(&self, cx: &App) -> Section {
        let is_clip = self.item().item_type == ItemType::Clip;
        let mut rows = vec![
            self.pair(Value::X, Value::Y, cx),
            self.pair(Value::Width, Value::Height, cx),
            self.value(Value::Scale, cx),
            self.value(Value::Opacity, cx),
        ];
        if is_clip {
            rows.push(self.value(Value::Radius, cx));
            rows.push(self.select(
                "Framing",
                FITS.map(|(_, name)| name),
                |clip| {
                    let transform = clip.item.transform.as_ref();
                    let fit = transform.and_then(|it| it.fit).unwrap_or(Fit::Contain);
                    FITS.iter().position(|(it, _)| *it == fit)
                },
                |board, id, index| plan::set_fit(board, id, FITS[index].0),
            ));
        }
        let reset = self.edit(plan::reset_box);
        let is_moved = self.item().transform.is_some() || self.item().keys.is_some();
        let button = Button::icon("reset-transform", Icon::Reset, "Reset the transform")
            .icon_size(13.0)
            .height(theme::DENSE)
            .on_press(move |_, window, cx| reset(window, cx));
        let section = Section::new("Transform", rows);
        match is_moved {
            true => section.beside(button),
            false => section,
        }
    }

    pub fn crop(&self, cx: &App) -> Section {
        let is_on = self.has_effect(CROP.module);
        let edit = self.edit(move |board, id| match is_on {
            true => remove_effect(board, id, CROP.module),
            false => add_effect(board, id, &CROP),
        });
        let switch = Switch::new("Crop on", "Crop", is_on, move |_, window, cx| {
            edit(window, cx)
        });
        let rows = match is_on {
            true => self.effect_rows(&CROP, cx),
            false => Vec::new(),
        };
        Section::new("Crop", rows).beside(switch)
    }

    fn effect_rows(&self, effect: &'static Effect, cx: &App) -> Vec<AnyElement> {
        let choices = effect.choices.iter();
        let choices = choices.map(|choice| self.effect_choice(effect.module, choice));
        choices.chain(self.numbers(effect.params, cx)).collect()
    }

    fn effect_choice(&self, module: &'static str, choice: &'static Choice) -> AnyElement {
        let param = move |clip: &crate::timeline::board::Clip, key: &str| -> Option<Json> {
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

    pub fn speed(&self, cx: &App) -> Section {
        let mut rows = Vec::new();
        if !is_ramped(self.item()) {
            rows.push(self.speed_row(cx));
        }
        if self.item().item_type == ItemType::Clip {
            rows.push(self.ramps());
            rows.push(self.switch(
                "Backwards",
                |clip| clip.item.reverse == Some(true),
                plan::set_reverse,
            ));
        }
        rows.push(self.switch(
            "Keep the pitch",
            |clip| clip.item.keep_pitch != Some(false),
            plan::set_keeps_pitch,
        ));
        Section::new("Speed", rows)
    }

    fn speed_row(&self, cx: &App) -> AnyElement {
        let now = self.all(|clip| clip.speed());
        let speeds = SPEEDS.map(|speed| {
            let edit = self.edit(move |board, id| plan::set_speed(board, id, speed));
            (speed, std::rc::Rc::new(edit))
        });
        let presets = Button::icon("speeds", Icon::ChevronDown, "Usual speeds")
            .icon_size(13.0)
            .height(theme::DENSE)
            .disabled(self.locked.clone())
            .on_press(move |press, window, cx| {
                let entries = speeds.iter().map(|(speed, edit)| {
                    let edit = edit.clone();
                    let item = Item::new(number::speed(*speed), move |window, cx| edit(window, cx));
                    Entry::from(item.checked(now.is_same && now.first == *speed))
                });
                Popups::menu_under_right(press, entries.collect(), window, cx);
            });
        self.value_with(Value::Speed, presets.into_any_element(), cx)
    }

    fn ramps(&self) -> AnyElement {
        let names = std::iter::once("None").chain(RAMPS.iter().map(|ramp| ramp.name));
        self.select(
            "Ramp",
            names,
            |clip| match ramp_of(&clip.item) {
                Some(ramp) => RAMPS
                    .iter()
                    .position(|it| it.name == ramp.name)
                    .map(|it| it + 1),
                None if is_ramped(&clip.item) => None,
                None => Some(0),
            },
            |board, id, index| {
                let ramp = index.checked_sub(1).map(|index| &RAMPS[index]);
                plan::set_ramp(board, id, ramp)
            },
        )
    }

    pub fn adjust(&self, cx: &App) -> Section {
        let names = std::iter::once("None").chain(LOOKS.iter().map(|(_, name)| *name));
        let look = self.select(
            "Look",
            names,
            |clip| {
                let effects = clip.item.effects.as_deref().unwrap_or_default();
                let look = used(effects, LOOK).and_then(|it| it.params.as_ref()?.get("look"));
                let look = look.and_then(Json::as_str);
                match look {
                    None => Some(0),
                    Some(look) => LOOKS
                        .iter()
                        .position(|(it, _)| *it == look)
                        .map(|it| it + 1),
                }
            },
            |board, id, index| {
                let look = index.checked_sub(1).map(|index| LOOKS[index].0);
                set_look(board, id, look)
            },
        );
        let mut rows = vec![look];
        if self.has_effect(LOOK) {
            rows.push(self.value(Value::Effect(&LOOK_STRENGTH), cx));
        }
        rows.extend(self.numbers(&ADJUSTMENTS, cx));
        Section::new("Adjust", rows)
    }

    pub fn effects(&self, cx: &App) -> Section {
        let used_ones = EFFECTS
            .iter()
            .filter(|effect| self.has_effect(effect.module));
        let mut rows: Vec<AnyElement> = Vec::new();
        for effect in used_ones {
            rows.push(self.effect_title(effect));
            if is_active(
                self.item().effects.as_deref().unwrap_or_default(),
                effect.module,
            ) {
                rows.extend(self.effect_rows(effect, cx));
            }
        }
        rows.push(self.add_effect());
        Section::new("Effects", rows)
    }

    fn effect_title(&self, effect: &'static Effect) -> AnyElement {
        let effects = self.item().effects.as_deref().unwrap_or_default();
        let is_on = is_active(effects, effect.module);
        let flip = self.edit(move |board, id| bypass_effect(board, id, effect.module, is_on));
        let remove = self.edit(move |board, id| remove_effect(board, id, effect.module));
        div()
            .flex()
            .items_center()
            .gap(px(8.0))
            .h(px(28.0))
            .mt(px(4.0))
            .child(
                words(effect.name, theme::SMALL, theme::TEXT)
                    .font_weight(theme::MEDIUM)
                    .flex_1(),
            )
            .child(
                Button::icon(
                    (effect.name, 1usize),
                    Icon::Close,
                    format!("Remove {}", effect.name.to_lowercase()),
                )
                .icon_size(12.0)
                .height(20.0)
                .on_press(move |_, window, cx| remove(window, cx)),
            )
            .child(Switch::new(
                effect.name,
                effect.name,
                is_on,
                move |_, window, cx| flip(window, cx),
            ))
            .into_any_element()
    }

    fn add_effect(&self) -> AnyElement {
        let free = EFFECTS
            .iter()
            .filter(|effect| !self.has_effect(effect.module));
        let free: Vec<_> = free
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

    /// None where nothing lies right before the clip.
    pub fn transition(&self, cx: &App) -> Option<Section> {
        transition_cut(self.board, self.lead)?;
        let names = std::iter::once("None").chain(TRANSITIONS.iter().map(|(_, name)| *name));
        let length = (self.board.fps / 2.0).round();
        let mut rows = vec![self.select(
            "Type",
            names,
            |clip| match &clip.item.transition_in {
                None => Some(0),
                Some(now) => {
                    let mut all = TRANSITIONS.iter();
                    all.position(|(id, _)| *id == now.module).map(|it| it + 1)
                }
            },
            move |board, id, index| {
                let known = board.clip(id).and_then(|it| it.item.transition_in.clone());
                let length = known.map_or(length, |it| it.duration);
                let module = index.checked_sub(1).map(|index| TRANSITIONS[index].0);
                set_transition(board, id, module.map(|module| (module, length)))
            },
        )];
        if self.item().transition_in.is_some() {
            rows.push(self.value(Value::TransitionLength, cx));
        }
        Some(Section::new("Transition", rows))
    }

    pub fn track(&self) -> Option<Section> {
        let lane = self.board.lane_of(self.lead.id())?;
        let track = &lane.track;
        let models = self.models;
        let switch = |name: &'static str, which: plan::Switch| {
            let is_on = plan::is_on(track, which);
            let (session, id) = (models.session.clone(), track.id.clone());
            row(
                name,
                Switch::new(name, name, is_on, move |_, window, cx| {
                    session.update(cx, |session, cx| {
                        let board = session.kept_board();
                        let lanes = board.iter().flat_map(|board| &board.lanes);
                        let track = lanes.map(|lane| &lane.track).find(|it| it.id == id);
                        if let Some(track) = track.cloned() {
                            session.edit(Ok(plan::flip(&track, which)), window, cx);
                        }
                    });
                }),
            )
        };
        let mut rows = vec![super::rows::fact("Name", track.name.clone())];
        match lane.kind {
            crate::timeline::board::LaneKind::Sound => {
                rows.push(switch("Mute", plan::Switch::Mute));
                rows.push(switch("Solo", plan::Switch::Solo));
            }
            _ => rows.push(switch("Hide", plan::Switch::Hide)),
        }
        rows.push(switch("Lock", plan::Switch::Lock));
        Some(Section::new("Track", rows))
    }
}

pub static TRANSITIONS: [(&str, &str); 28] = [
    ("transition.crossfade", "Crossfade"),
    ("transition.dip-to-black", "Dip to black"),
    ("transition.dip-to-white", "Dip to white"),
    ("transition.flash", "Flash"),
    ("transition.blur", "Blur"),
    ("transition.zoom", "Zoom in"),
    ("transition.zoom-out", "Zoom out"),
    ("transition.wipe", "Wipe right"),
    ("transition.wipe-left", "Wipe left"),
    ("transition.wipe-up", "Wipe up"),
    ("transition.wipe-down", "Wipe down"),
    ("transition.push-left", "Push left"),
    ("transition.push-right", "Push right"),
    ("transition.push-up", "Push up"),
    ("transition.push-down", "Push down"),
    ("transition.slide-left", "Slide left"),
    ("transition.slide-right", "Slide right"),
    ("transition.slide-up", "Slide up"),
    ("transition.slide-down", "Slide down"),
    ("transition.iris", "Iris"),
    ("transition.circle-close", "Circle"),
    ("transition.clock", "Clock"),
    ("transition.split", "Split"),
    ("transition.split-horizontal", "Split, horizontal"),
    ("transition.box", "Box"),
    ("transition.diamond", "Diamond"),
    ("transition.diagonal", "Diagonal"),
    ("transition.blinds", "Blinds"),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_transition_has_a_module() {
        let modules = crate::values::effects::builtin();
        for (id, _) in &TRANSITIONS {
            assert!(modules.get(id).is_some(), "{id}");
        }
    }
}
