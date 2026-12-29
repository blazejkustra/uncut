//! What a turn did to the project: how many edits, the film before and after, and the way back.

use std::sync::Arc;

use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, Bounds, Context, InteractiveElement as _, IntoElement, ParentElement as _, Pixels,
    Rgba, Role, SharedString, StatefulInteractiveElement as _, Styled as _, Window, canvas, div,
    fill, point, px, size,
};

use super::Chat;
use super::thread::go_to;
use crate::agent::{EditUndo, Order, ProjectChange, Strip, Turn, TurnEdit, UndoState};
use crate::number::clock;
use crate::parts::{Button, Look as _, ring, words};
use crate::theme;

const BAR: f32 = 6.0;
const GAP: Pixels = px(2.0);

pub(super) fn count(edits: usize) -> String {
    match edits {
        1 => "1 edit".to_string(),
        many => format!("{many} edits"),
    }
}

/// The main track as a thin bar. Both bars of a change share one scale.
fn bar(strip: &Strip, longest: f64, is_after: bool) -> impl IntoElement + use<> {
    let strip = strip.clone();
    let colour = move |is_changed: bool| -> Rgba {
        match (is_after, is_changed) {
            (true, true) => theme::AGENT,
            _ => theme::STRIP_BLOCK,
        }
    };
    let paint = move |bounds: Bounds<Pixels>, (): (), window: &mut Window, _: &mut gpui::App| {
        let scale = f64::from(f32::from(bounds.size.width)) / longest.max(0.1);
        let across = |seconds: f64| bounds.left() + px((seconds * scale) as f32);
        let ground = Bounds::new(
            bounds.origin,
            size(across(strip.length) - bounds.left(), bounds.size.height),
        );
        window.paint_quad(fill(ground, theme::RAISED).corner_radii(px(2.0)));
        for block in &strip.blocks {
            let left = across(block.start);
            let width = (across(block.end) - left - GAP).max(px(1.0));
            let place = Bounds::new(point(left, bounds.top()), size(width, bounds.size.height));
            window.paint_quad(fill(place, colour(block.is_changed)).corner_radii(px(1.5)));
        }
    };
    canvas(|_, _, _| (), paint).w_full().h(px(BAR))
}

impl Chat {
    pub(super) fn change(
        &mut self,
        turn: &Arc<Turn>,
        change: &ProjectChange,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let is_undone = change.undo.is_undone();
        let talk = self.models.talk.clone();
        let film = talk.update(cx, |talk, cx| talk.film(turn, cx));
        let film = film.unwrap_or_default();
        let (before, after) = &*film;
        let longest = before.length.max(after.length);
        let length = match clock(before.length) == clock(after.length) {
            _ if longest <= 0.0 => String::new(),
            true => clock(after.length),
            false => format!("{} to {}", clock(before.length), clock(after.length)),
        };
        let title = match is_undone {
            true => format!("{}, undone", count(change.edits.len())),
            false => count(change.edits.len()),
        };
        let head = div()
            .flex()
            .items_center()
            .justify_between()
            .child(words(title.clone(), theme::BODY, theme::TEXT).font_weight(theme::MEDIUM))
            .child(words(length, theme::SMALL, theme::TEXT_2).figures());
        let bars = div()
            .flex()
            .flex_col()
            .gap(px(5.0))
            .child(bar(before, longest, false))
            .child(bar(after, longest, true));
        let edits = format!("{}-edits", turn.id);
        let shows_edits = self.models.talk.read(cx).is_open(&edits);
        let list = shows_edits.then(|| self.edits(turn, change, cx));
        let body = div()
            .flex()
            .flex_col()
            .gap(px(12.0))
            .when(is_undone, |it| it.opacity(0.5))
            .child(head)
            .children((longest > 0.0).then_some(bars))
            .children(list);
        div()
            .id(SharedString::from(format!("change-{}", turn.id)))
            .role(Role::Group)
            .aria_label(title)
            .flex()
            .flex_col()
            .gap(px(10.0))
            .p(px(12.0))
            .rounded(theme::RADIUS_BLOCK)
            .border_1()
            .border_color(theme::BORDER)
            .child(body)
            .child(self.change_buttons(turn, change, shows_edits, cx))
            .children(self.blocked(turn, change, cx))
            .into_any_element()
    }

    /// The text with the names of items in place of their ids.
    pub(super) fn named(&self, text: &str, cx: &Context<Self>) -> String {
        self.models.session.read(cx).in_words(text)
    }

    fn change_buttons(
        &self,
        turn: &Arc<Turn>,
        change: &ProjectChange,
        shows_edits: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let is_undone = change.undo.is_undone();
        let compared = self.models.desk.read(cx).compared.as_ref() == Some(&turn.id);
        let compare = Button::quiet("compare", "Compare")
            .named("Compare with before this turn")
            .size(theme::SMALL)
            .colour(theme::TEXT_2)
            .on(compared)
            .disabled(is_undone.then_some("The project is already as it was before"))
            .on_hold({
                let (models, turn) = (self.models.clone(), turn.id.clone());
                move |is_held, window, cx| models.compare(is_held.then_some(&turn), window, cx)
            });
        let talk = self.models.talk.clone();
        let id = format!("{}-edits", turn.id);
        let show = Button::quiet(
            "show-edits",
            if shows_edits {
                "Hide edits"
            } else {
                "Show edits"
            },
        )
        .size(theme::SMALL)
        .colour(theme::TEXT_2)
        .on_press(move |_, _, cx| talk.update(cx, |talk, cx| talk.toggle(&id, cx)));
        let talk = self.models.talk.clone();
        let gone = match &change.undo {
            UndoState::Gone(why) => Some(why.clone()),
            _ => None,
        };
        let (turn, blocked) = (turn.id.clone(), format!("{}-blocked", turn.id));
        let undo = change.undo.clone();
        let back = Button::secondary("undo-turn", if is_undone { "Redo" } else { "Undo" })
            .named(if is_undone {
                "Redo this turn's edits"
            } else {
                "Undo this turn's edits"
            })
            .size(theme::SMALL)
            .disabled(gone)
            .on_press(move |_, _, cx| {
                let turn = turn.clone();
                match undo {
                    UndoState::Gone(_) => {}
                    UndoState::Undone => talk.read(cx).order(Order::RedoTurn { turn }),
                    UndoState::Blocked(_) | UndoState::RedoBlocked(_) => {
                        talk.update(cx, |talk, cx| talk.toggle(&blocked, cx));
                    }
                    UndoState::Available => talk.update(cx, |talk, cx| {
                        talk.open(&blocked, cx);
                        talk.order(Order::UndoTurn {
                            turn,
                            with_later: false,
                        });
                    }),
                }
            });
        div()
            .flex()
            .items_center()
            .ml(px(-8.0))
            .child(compare)
            .child(show)
            .child(div().flex_1())
            .child(back)
            .into_any_element()
    }

    fn blocked(
        &self,
        turn: &Arc<Turn>,
        change: &ProjectChange,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let (UndoState::Blocked(why) | UndoState::RedoBlocked(why)) = &change.undo else {
            return None;
        };
        let can_undo_all = !change.undo.is_undone();
        let why = self.named(why, cx);
        let id = format!("{}-blocked", turn.id);
        if !self.models.talk.read(cx).is_open(&id) {
            return None;
        }
        let (talk, turn) = (self.models.talk.clone(), turn.id.clone());
        let all = Button::secondary("undo-since", "Undo everything since")
            .size(theme::SMALL)
            .on_press(move |_, _, cx| {
                talk.read(cx).order(Order::UndoTurn {
                    turn: turn.clone(),
                    with_later: true,
                });
            });
        let block = div()
            .flex()
            .flex_col()
            .items_start()
            .gap(px(8.0))
            .child(
                words(why.clone(), theme::SMALL, theme::TEXT_2)
                    .id("why-blocked")
                    .role(Role::Alert)
                    .aria_label(why)
                    .whitespace_normal(),
            )
            .children(can_undo_all.then_some(all));
        Some(block.into_any_element())
    }

    fn edits(
        &self,
        turn: &Arc<Turn>,
        change: &ProjectChange,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let is_undone = change.undo.is_undone();
        let rows = change.edits.iter();
        let rows: Vec<_> = rows
            .map(|edit| self.edit_row(turn, edit, is_undone, cx))
            .collect();
        div()
            .id("edits")
            .role(Role::List)
            .aria_label("Edits")
            .flex()
            .flex_col()
            .mx(px(-8.0))
            .children(rows)
            .into_any_element()
    }

    fn edit_row(
        &self,
        turn: &Arc<Turn>,
        edit: &TurnEdit,
        is_undone: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let fps = self.models.transport.read(cx).fps();
        let is_gone = is_undone || edit.is_undone;
        let ink = if is_gone {
            theme::DISABLED
        } else {
            theme::TEXT_2
        };
        let time = edit
            .frame
            .map(|frame| words(clock(frame / fps), theme::SMALL, theme::TEXT_3).figures());
        let (models, frame, item) = (self.models.clone(), edit.frame, edit.item.clone());
        let leads_somewhere = frame.is_some() || item.is_some();
        let text = self.named(&edit.line, cx);
        let line = div()
            .id("line")
            .aria_label(text.clone())
            .flex()
            .flex_1()
            .min_w_0()
            .items_center()
            .gap(px(8.0))
            .py(px(5.0))
            .rounded(theme::RADIUS_CONTROL)
            .map(|it| match leads_somewhere {
                false => it.role(Role::Label),
                true => it
                    .role(Role::Button)
                    .tab_index(0)
                    .cursor_pointer()
                    .focus_visible(ring)
                    .on_click(move |_, _, cx| go_to(&models, frame, item.as_deref(), cx)),
            })
            .children(time.map(|time| div().w(px(30.0)).flex_none().child(time)))
            .child(
                words(text.clone(), theme::SMALL, ink)
                    .whitespace_normal()
                    .min_w_0()
                    .flex_1()
                    .when(edit.is_undone, |it| it.line_through()),
            );
        let (talk, order) = (
            self.models.talk.clone(),
            Order::UndoEdit {
                turn: turn.id.clone(),
                edit: edit.id.clone(),
            },
        );
        let stays = match &edit.undo {
            EditUndo::Stays(why) => Some(why.clone()),
            _ => None,
        };
        let has_button = !is_gone && edit.undo != EditUndo::WithTurn;
        let undo = has_button.then(|| {
            Button::icon(
                "undo-edit",
                crate::assets::Icon::Undo,
                format!("Undo this edit alone: {text}"),
            )
            .icon_size(13.0)
            .height(theme::DENSE)
            .disabled(stays)
            .on_press(move |_, _, cx| talk.read(cx).order(order.clone()))
        });
        let (desk, marked) = (self.models.desk.clone(), edit.item.clone());
        div()
            .id(SharedString::from(format!("edit-{}", edit.id)))
            .role(Role::ListItem)
            .flex()
            .items_center()
            .gap(px(4.0))
            .pl(px(8.0))
            .pr(px(4.0))
            .rounded(theme::RADIUS_CONTROL)
            .hover(|style| style.bg(theme::RAISED))
            .on_hover(move |is_over, _, cx| {
                let marked = marked.clone().filter(|_| *is_over);
                desk.update(cx, |desk, cx| desk.mark(marked, cx));
            })
            .child(line)
            .children(undo)
            .into_any_element()
    }
}
