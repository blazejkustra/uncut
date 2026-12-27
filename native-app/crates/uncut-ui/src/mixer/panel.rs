//! What opens over a strip: the settings of one effect of a track.

use gpui::{
    AnyElement, AppContext as _, Context, Entity, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, Role, SharedString, StatefulInteractiveElement as _, Styled as _,
    Window, div, px,
};
use uncut_model::{Id, ModuleUse, Track};

use super::graph::{HeldKnob, compressor, equaliser};
use super::response::number_of;
use super::sounds;
use super::strip::with_track;
use super::waits;
use crate::desk::Models;
use crate::parts::{Button, Change, NumberField, Popups, Slider, Switch, words};
use crate::theme;
use crate::timeline::board::Board;
use crate::timeline::plan::{
    self, Slot, ducks_under, move_slot, neighbour, remove_slot, set_ducks_under, set_slot_numbers,
    switch_slot,
};
use crate::values::effects::{COMPRESS, DENOISE, DUCK, EQUALISER, Param, VOICE, effect};
use crate::values::{Keep, Value};

pub const PANEL: f32 = 300.0;

pub struct SlotPanel {
    models: Models,
    track: Id,
    slot: Slot,
    held: HeldKnob,
}

impl SlotPanel {
    pub fn new(models: Models, track: Id, slot: Slot, cx: &mut Context<Self>) -> Self {
        cx.observe(&models.session, |_, _, cx| cx.notify()).detach();
        cx.observe(&models.analyses, |_, _, cx| cx.notify())
            .detach();
        if slot.module == DENOISE.module {
            waits::need_noise(&models, &track, cx);
        }
        Self {
            models,
            track,
            slot,
            held: cx.new(|_| None),
        }
    }

    fn change(
        &self,
        numbers: Vec<(&'static Param, f64)>,
        keep: Keep,
        window: &mut Window,
        cx: &mut gpui::App,
    ) {
        change(
            &self.models,
            &self.track,
            &self.slot,
            numbers,
            keep,
            window,
            cx,
        );
    }

    /// Its name, its slider and its number.
    fn number(&self, used: &ModuleUse, param: &'static Param) -> AnyElement {
        let now = number_of(used, param);
        let value = Value::TrackEffect(param);
        let shown = value.write(now, 30.0);
        let name = format!("{}, {}", self.slot.name(), param.name.to_lowercase());
        let sends = || {
            let (models, track, slot) =
                (self.models.clone(), self.track.clone(), self.slot.clone());
            move |to: Change, window: &mut Window, cx: &mut gpui::App| {
                let (keep, to) = match to {
                    Change::Drag(to) => (Keep::Draft, to),
                    Change::Set(to) => (Keep::Edit, to),
                    Change::Back => (Keep::Nothing, now),
                };
                change(&models, &track, &slot, vec![(param, to)], keep, window, cx);
            }
        };
        let slider = Slider::new(
            SharedString::from(format!("{} slider", param.key)),
            name.clone(),
            param.range,
            now,
            sends(),
        )
        .step(param.step)
        .default_value(param.default)
        .shown(shown.clone());
        let field = NumberField::new(param.key, name, now, shown, sends())
            .without_label()
            .step(param.step)
            .range(param.range.0, param.range.1)
            .default_value(param.default)
            .width(68.0);
        div()
            .flex()
            .items_center()
            .gap(px(8.0))
            .h(px(28.0))
            .child(
                words(param.name, theme::SMALL, theme::TEXT_2)
                    .flex_none()
                    .w(px(92.0))
                    .truncate(),
            )
            .child(slider)
            .child(field)
            .into_any_element()
    }

    fn graph(&self, used: &ModuleUse, cx: &Context<Self>) -> Option<AnyElement> {
        if used.module == COMPRESS.module {
            return Some(compressor(used).into_any_element());
        }
        if used.module != EQUALISER.module {
            return None;
        }
        let view: Entity<Self> = cx.entity();
        let graph = equaliser(used, self.held.clone(), move |moved, keep, window, cx| {
            let numbers = moved.into_iter().flatten().collect();
            view.update(cx, |this, cx| this.change(numbers, keep, window, cx));
        });
        Some(graph.into_any_element())
    }

    /// The tracks that push this one down while they sound.
    fn ducks(&self, board: &Board, track: &Track) -> Vec<AnyElement> {
        let under = ducks_under(track);
        let lanes = board.lanes.iter();
        let others = lanes.filter(|lane| sounds(lane) && lane.track.id != track.id);
        let rows = others.map(|lane| {
            let other = &lane.track;
            let is_in = under.contains(&other.id);
            let mut next = under.clone();
            match is_in {
                true => next.retain(|it| *it != other.id),
                false => next.push(other.id.clone()),
            }
            let (models, id) = (self.models.clone(), self.track.clone());
            let name = format!("Under {}", other.name);
            let switch = Switch::new(
                SharedString::from(name.clone()),
                name.clone(),
                is_in,
                move |_, window, cx| {
                    let planned = |track: &Track| Ok(set_ducks_under(track, next.clone()));
                    with_track(&models, &id, Keep::Edit, planned, window, cx);
                },
            );
            div()
                .flex()
                .items_center()
                .justify_between()
                .h(px(28.0))
                .child(words(name, theme::SMALL, theme::TEXT_2))
                .child(switch)
                .into_any_element()
        });
        rows.collect()
    }

    fn head(&self, track: &Track, used: &ModuleUse) -> impl IntoElement + use<> {
        let is_on = used.bypass != Some(true);
        let (models, id, slot) = (self.models.clone(), self.track.clone(), self.slot.clone());
        let name = format!("{} on {}", self.slot.name(), track.name);
        let switch = Switch::new("slot-on", name, is_on, move |on, window, cx| {
            let planned = |track: &Track| switch_slot(track, &slot, on);
            with_track(&models, &id, Keep::Edit, planned, window, cx);
        });
        let title = SharedString::from(self.slot.name().to_string());
        div()
            .flex()
            .items_center()
            .justify_between()
            .child(
                div()
                    .flex()
                    .gap(px(6.0))
                    .child(words(title, theme::BODY, theme::TEXT).font_weight(theme::SEMIBOLD))
                    .child(words(track.name.clone(), theme::BODY, theme::TEXT_3)),
            )
            .child(switch)
    }

    fn foot(&self, track: &Track, cx: &Context<Self>) -> impl IntoElement + use<> {
        let moves = |id: &'static str, label: &'static str, is_later: bool| {
            let next = neighbour(track, &self.slot, is_later);
            let reason = match (&next, is_later) {
                (Some(_), _) => None,
                (None, true) => Some("It is the last"),
                (None, false) => Some("It is the first"),
            };
            Button::quiet(id, label)
                .size(theme::SMALL)
                .colour(theme::TEXT_2)
                .disabled(reason)
                .on_press({
                    let view = cx.entity();
                    move |_, window, cx| {
                        let Some(next) = next.clone() else { return };
                        view.update(cx, |this, cx| this.go(next, is_later, window, cx));
                    }
                })
        };
        let (models, id, slot) = (self.models.clone(), self.track.clone(), self.slot.clone());
        let remove = Button::quiet("remove-slot", "Remove")
            .size(theme::SMALL)
            .colour(theme::TEXT_2)
            .on_press(move |_, window, cx| {
                Popups::close_panel_of(window, cx);
                let planned = |track: &Track| remove_slot(track, &slot);
                with_track(&models, &id, Keep::Edit, planned, window, cx);
            });
        div()
            .flex()
            .items_center()
            .mx(px(-8.0))
            .child(moves("slot-earlier", "Earlier", false))
            .child(moves("slot-later", "Later", true))
            .child(div().flex_1())
            .child(remove)
    }

    /// The panel goes along with its effect.
    fn go(&mut self, next: Slot, is_later: bool, window: &mut Window, cx: &mut Context<Self>) {
        let slot = std::mem::replace(&mut self.slot, next);
        let planned = |track: &Track| move_slot(track, &slot, is_later);
        let (models, id) = (self.models.clone(), self.track.clone());
        with_track(&models, &id, Keep::Edit, planned, window, cx);
        cx.notify();
    }
}

fn change(
    models: &Models,
    track: &Id,
    slot: &Slot,
    numbers: Vec<(&'static Param, f64)>,
    keep: Keep,
    window: &mut Window,
    cx: &mut gpui::App,
) {
    let planned = |track: &Track| set_slot_numbers(track, slot, &numbers);
    with_track(models, track, keep, planned, window, cx);
}

fn quiet(text: impl Into<SharedString>) -> AnyElement {
    words(text, theme::SMALL, theme::TEXT_3)
        .whitespace_normal()
        .into_any_element()
}

impl Render for SlotPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let board = self.models.session.read(cx).board();
        let lane = board.as_ref().and_then(|board| {
            let track = plan::track(board, &self.track).ok()?;
            Some((board.clone(), track.clone()))
        });
        let used = lane
            .as_ref()
            .and_then(|(_, track)| self.slot.of(track).cloned());
        let body = div()
            .id("slot-panel")
            .role(Role::Group)
            .aria_label("Effect")
            .w(px(PANEL))
            .p(px(14.0))
            .flex()
            .flex_col()
            .gap(px(8.0));
        let Some(((board, track), used)) = lane.zip(used) else {
            return body.child(quiet("This effect isn't on the track any more."));
        };
        let known = effect(&used.module);
        let numbers = known.into_iter().flat_map(|it| it.params);
        let numbers: Vec<AnyElement> = numbers.map(|it| self.number(&used, it)).collect();
        let ducks = match used.module == DUCK {
            true => self.ducks(&board, &track),
            false => Vec::new(),
        };
        let analyses = self.models.analyses.read(cx);
        let note = match used.module.as_str() {
            DUCK => Some(quiet(
                waits::of_ducking(&board, &track, analyses).unwrap_or_else(|| {
                    "Goes down shortly before the other track speaks and comes back after it."
                        .into()
                }),
            )),
            module if module == DENOISE.module => {
                Some(quiet(waits::of_noise(&board, &track, analyses)))
            }
            module if module == VOICE.module => Some(quiet(
                "A low cut at 80 Hz, more presence around 3.5 kHz and a gentle compressor.",
            )),
            _ if known.is_none() => Some(quiet("This effect has no settings here.")),
            _ => None,
        };
        body.child(self.head(&track, &used))
            .children(self.graph(&used, cx))
            .child(div().flex().flex_col().children(ducks).children(numbers))
            .children(note)
            .child(self.foot(&track, cx))
    }
}
