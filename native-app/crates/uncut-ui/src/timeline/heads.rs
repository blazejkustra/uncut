//! The heads of the tracks, left of the lanes.

use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, App, AppContext as _, Context, Entity, InteractiveElement as _, IntoElement,
    MouseButton, MouseMoveEvent, MouseUpEvent, ParentElement as _, Render, Role, ScrollEvent,
    SharedString, StatefulInteractiveElement as _, Styled as _, Window, canvas, div, px,
};
use gpui_kit::component::input::{InputEvent, InputState};
use uncut_model::Id;

use super::board::{Board, Lane, LaneKind};
use super::head_level::{NAME_ROW, has_level, level};
use super::key_heads::{KeyState, curves_menu, key_states};
use super::plan::{Switch, flip, rename_track};
use crate::assets::Icon;
use crate::desk::Models;
use crate::menus::{Ask, On, track_menu};
use crate::parts::{Button, Look as _, Popups, TextField, go_home, words};
use crate::stage::redraw_unless_scrolled;
use crate::theme;

pub const HEADS: f32 = 152.0;

pub struct Heads {
    pub(super) models: Models,
    keys: Vec<KeyState>,
    hover: Option<Id>,
    renaming: Option<(Id, Entity<InputState>)>,
    resizing: Option<Resizing>,
}

struct Resizing {
    id: Id,
    from: f32,
    height: f32,
}

impl Heads {
    pub fn new(models: Models, window: &mut Window, cx: &mut Context<Self>) -> Self {
        cx.observe(&models.session, |_, _, cx| cx.notify()).detach();
        redraw_unless_scrolled(&models.stage, cx);
        cx.observe(&models.transport, |this, _, cx| {
            let keys = key_states(&this.models, cx);
            if keys != this.keys {
                cx.notify();
            }
        })
        .detach();
        cx.subscribe_in(&models.desk, window, |this, _, ask: &Ask, window, cx| {
            if let Ask::RenameTrack(id) = ask {
                this.rename_by_id(id, window, cx);
            }
        })
        .detach();
        Self {
            models,
            keys: Vec::new(),
            hover: None,
            renaming: None,
            resizing: None,
        }
    }

    fn rename_by_id(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let board = self.models.session.read(cx).kept_board();
        let mut lanes = board.iter().flat_map(|board| &board.lanes);
        if let Some(lane) = lanes.find(|lane| lane.id() == id) {
            self.rename(lane, window, cx);
        }
    }

    fn rename(&mut self, lane: &Lane, window: &mut Window, cx: &mut Context<Self>) {
        let name = lane.track.name.clone();
        let input = cx.new(|cx| InputState::new(window, cx).default_value(name));
        cx.subscribe_in(&input, window, |this, input, event, window, cx| {
            if !matches!(event, InputEvent::PressEnter { .. } | InputEvent::Blur) {
                return;
            }
            let Some((id, _)) = this.renaming.take() else {
                return;
            };
            cx.notify();
            let name = input.read(cx).value().trim().to_string();
            this.set_name(&id, &name, window, cx);
            if matches!(event, InputEvent::PressEnter { .. }) {
                go_home(window, cx);
            }
        })
        .detach();
        input.update(cx, |input, cx| {
            input.focus(window, cx);
            input.select_all(window, cx);
        });
        self.renaming = Some((lane.track.id.clone(), input));
        cx.notify();
    }

    fn set_name(&self, id: &str, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.models.session.update(cx, |session, cx| {
            let Some(board) = session.kept_board() else {
                return;
            };
            let mut lanes = board.lanes.iter();
            let is_new = lanes.any(|lane| lane.id() == id && lane.track.name != name);
            if is_new && !name.is_empty() {
                session.edit(Ok(rename_track(&board, id, name)), window, cx);
            }
        });
    }

    fn switch(&self, lane: &Lane, switch: Switch, shows: bool) -> Option<Button> {
        let on = switch.is_on(&lane.track);
        if !shows && !on {
            return None;
        }
        let (icon, name) = match (switch, on) {
            (Switch::Locked, true) => (Icon::Lock, "Unlock track"),
            (Switch::Locked, false) => (Icon::Unlock, "Lock track"),
            (Switch::Hidden, true) => (Icon::Hidden, "Show track"),
            (Switch::Hidden, false) => (Icon::Shown, "Hide track"),
            (Switch::Mute, true) => (Icon::Muted, "Unmute track"),
            (Switch::Mute, false) => (Icon::Heard, "Mute track"),
            (Switch::Solo, true) => (Icon::Solo, "End solo"),
            (Switch::Solo, false) => (Icon::Solo, "Solo track"),
        };
        let (track, session) = (lane.track.clone(), self.models.session.clone());
        let id = SharedString::from(format!("{}-{switch:?}", lane.id()));
        let button = Button::icon(id, icon, name)
            .icon_size(14.0)
            .height(theme::DENSE - 2.0)
            .colour(if on { theme::TEXT } else { theme::TEXT_3 })
            .on_press(move |_, window, cx| {
                session.update(cx, |session, cx| {
                    if let Some(board) = session.kept_board() {
                        session.edit(flip(&board, &track.id, switch), window, cx);
                    }
                });
            });
        Some(match switch {
            Switch::Solo => button.on(on),
            _ => button,
        })
    }

    /// Chooses what shows its keys under the track.
    fn curves_button(&self, lane: &Lane, index: usize, is_on: bool) -> Button {
        let models = self.models.clone();
        let id = SharedString::from(format!("{}-keys", lane.id()));
        Button::icon(id, Icon::Curve, "Keys")
            .icon_size(14.0)
            .height(theme::DENSE - 2.0)
            .colour(if is_on { theme::ACCENT } else { theme::TEXT_3 })
            .on_press(move |press, window, cx| {
                let board = models.session.read(cx).kept_board();
                if let Some(board) = board.filter(|board| index < board.lanes.len()) {
                    let entries = curves_menu(&models, &board, index, cx);
                    Popups::menu_under(press, entries, window, cx);
                }
            })
    }

    fn head(
        &self,
        board: &Board,
        index: usize,
        place: (f32, f32),
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let lane = &board.lanes[index];
        let id = lane.track.id.clone();
        let is_hovered = self.hover.as_ref() == Some(&id);
        let is_sound = lane.kind == LaneKind::Sound;
        let input = self.renaming.as_ref().filter(|(it, _)| *it == id);
        let name = match input {
            Some((_, input)) => div()
                .absolute()
                .left(px(34.0))
                .right(px(6.0))
                .child(TextField::new("Track name", input))
                .into_any_element(),
            None => words(lane.track.name.clone(), theme::SMALL, theme::TEXT)
                .absolute()
                .left(px(42.0))
                .right(px(8.0))
                .truncate()
                .into_any_element(),
        };
        let off = match is_sound {
            true => Switch::Mute,
            false => Switch::Hidden,
        };
        let has_curves = !self.models.stage.read(cx).curves(&id).is_empty();
        let switches: Vec<_> = [
            (is_hovered || has_curves).then(|| self.curves_button(lane, index, has_curves)),
            self.switch(lane, Switch::Locked, is_hovered),
            self.switch(lane, off, is_hovered),
            self.switch(lane, Switch::Solo, is_hovered && is_sound),
        ]
        .into_iter()
        .flatten()
        .filter(|_| input.is_none())
        .collect();
        let has_switches = !switches.is_empty();
        let entered = id.clone();
        let has_level = has_level(lane, place.1);
        let names = div()
            .absolute()
            .top_0()
            .left_0()
            .right_0()
            .h(px(if has_level { NAME_ROW } else { place.1 }))
            .flex()
            .items_center()
            .child(
                words(lane.number.clone(), theme::TINY, theme::TEXT_3)
                    .absolute()
                    .left(px(16.0))
                    .font_weight(theme::MEDIUM)
                    .figures(),
            )
            .child(name)
            .child(
                div()
                    .absolute()
                    .right(px(4.0))
                    .flex()
                    .when(has_switches, |it| it.pl(px(6.0)).bg(theme::PANEL))
                    .children(switches),
            );
        div()
            .id(("head", index))
            .role(Role::RowHeader)
            .aria_label(format!("{}, {}", lane.number, lane.track.name))
            .absolute()
            .left_0()
            .right_0()
            .top(px(place.0))
            .h(px(place.1))
            .border_b_1()
            .border_color(theme::HAIRLINE)
            .on_hover(cx.listener(move |this, over: &bool, _, cx| {
                let is_here = this.hover.as_ref() == Some(&entered);
                if *over || is_here {
                    this.hover = over.then(|| entered.clone());
                    cx.notify();
                }
            }))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, event: &gpui::MouseDownEvent, window, cx| {
                    let Some(board) = this.models.session.read(cx).kept_board() else {
                        return;
                    };
                    let Some(lane) = board.lanes.get(index) else {
                        return;
                    };
                    let on = On {
                        track: Some(lane.track.id.clone()),
                        ..On::here(&this.models, cx).at(event.position)
                    };
                    let entries = track_menu(on, &this.models, cx);
                    let name = lane.track.name.clone();
                    Popups::menu_of(name, event.position, entries, window, cx);
                }),
            )
            .on_click(
                cx.listener(move |this, event: &gpui::ClickEvent, window, cx| {
                    let board = this.models.session.read(cx).kept_board();
                    let lane = board.as_ref().and_then(|board| board.lanes.get(index));
                    if let Some(lane) = lane.filter(|_| event.click_count() == 2) {
                        this.rename(lane, window, cx);
                    }
                }),
            )
            .child(names)
            .children(has_level.then(|| level(&self.models, lane)))
            .child(self.lower_edge(id, index, place.1, cx))
            .into_any_element()
    }

    fn lower_edge(
        &self,
        id: Id,
        index: usize,
        height: f32,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let held = id.clone();
        div()
            .id(("edge", index))
            .absolute()
            .left_0()
            .right_0()
            .bottom(px(-1.0))
            .h(px(6.0))
            .cursor_ns_resize()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event: &gpui::MouseDownEvent, window, cx| {
                    window.prevent_default();
                    cx.stop_propagation();
                    this.resizing = Some(Resizing {
                        id: held.clone(),
                        from: event.position.y.into(),
                        height,
                    });
                    cx.notify();
                }),
            )
            .on_click(cx.listener(move |this, event: &gpui::ClickEvent, _, cx| {
                cx.stop_propagation();
                if event.click_count() == 2 {
                    this.models.stage.update(cx, |stage, cx| {
                        stage.set_lane_height(&id, None, cx);
                        stage.keep_heights(cx);
                    });
                }
            }))
    }

    /// Follows the pointer everywhere while an edge is held.
    fn follow(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let this = cx.entity();
        canvas(
            |_, _, _| (),
            move |_, (), window, _| {
                let view = this.clone();
                window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
                    if phase.capture() {
                        view.update(cx, |this, cx| this.resize(event, cx));
                    }
                });
                window.on_mouse_event(move |_: &MouseUpEvent, phase, _, cx| {
                    if phase.capture() {
                        this.update(cx, |this, cx| {
                            if this.resizing.take().is_some() {
                                let stage = this.models.stage.clone();
                                stage.update(cx, |stage, cx| stage.keep_heights(cx));
                            }
                            cx.notify();
                        });
                    }
                });
            },
        )
        .absolute()
    }

    fn key_heads(&self, board: &Board, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let stage = self.models.stage.read(cx);
        let (rows, down) = (stage.rows(board), stage.scroll_y);
        let rows = &rows;
        let places = board.lanes.iter().enumerate().flat_map(|(index, lane)| {
            let curves = rows.curves(index).iter().enumerate();
            let top = move |row| rows.curve_row(index, row).0 - down;
            curves.map(move |(row, curve)| (lane, *curve, top(row)))
        });
        let places: Vec<_> = places.collect();
        let states = places.iter().zip(&self.keys);
        states
            .map(|((lane, curve, top), state)| self.key_head(lane, *curve, state, *top, cx))
            .collect()
    }

    /// The wheel scrolls the tracks as it does over the lanes, and with ⌥ makes one taller.
    fn wheel(&mut self, event: &ScrollEvent, cx: &mut Context<Self>) {
        let Some(board) = self.models.session.read(cx).kept_board() else {
            return;
        };
        let down = f32::from(event.delta.pixel_delta(px(16.0)).y);
        let hovered = self.hover.as_ref().filter(|_| event.modifiers.alt);
        let lane = hovered.and_then(|id| board.lanes.iter().find(|lane| lane.id() == *id));
        self.models.stage.update(cx, |stage, cx| match lane {
            Some(lane) => stage.grow_lane(lane.id(), lane.kind, down / 4.0, cx),
            None => stage.scroll_by(0.0, -down, stage.rows(&board).total(), cx),
        });
    }

    fn resize(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        let Some(held) = &self.resizing else { return };
        let height = held.height + f32::from(event.position.y) - held.from;
        self.models.stage.update(cx, |stage, cx| {
            stage.set_lane_height(&held.id, Some(height.round()), cx);
        });
    }
}

/// The board, and the top and height of each lane.
type BoardAndRows = (std::sync::Arc<Board>, Vec<(f32, f32)>);

fn heads_of(this: &Heads, cx: &App) -> Option<BoardAndRows> {
    let board = this.models.session.read(cx).board()?;
    let stage = this.models.stage.read(cx);
    let rows = stage.rows(&board);
    let places = (0..board.lanes.len()).map(|index| {
        let (top, height) = rows.get(index);
        (top - stage.scroll_y, height)
    });
    let places = places.collect();
    Some((board, places))
}

impl Render for Heads {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.keys = key_states(&self.models, cx);
        let heads = match heads_of(self, cx) {
            Some((board, places)) => {
                let heads =
                    (0..places.len()).map(|index| self.head(&board, index, places[index], cx));
                let mut heads: Vec<_> = heads.collect();
                heads.extend(self.key_heads(&board, cx));
                heads
            }
            None => Vec::new(),
        };
        let follows = self.resizing.is_some().then(|| self.follow(cx));
        div()
            .id("heads")
            .role(Role::Group)
            .aria_label("Tracks")
            .relative()
            .size_full()
            .overflow_hidden()
            .bg(theme::PANEL)
            .border_r_1()
            .border_color(theme::HAIRLINE)
            .on_scroll(cx.listener(|this, event, _, cx| this.wheel(event, cx)))
            .children(heads)
            .children(follows)
    }
}
