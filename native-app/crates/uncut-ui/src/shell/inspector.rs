//! The Inspector: the selected item's values, or the project's when nothing is selected.

use std::sync::Arc;

use gpui::{
    AnyElement, App, Context, InteractiveElement as _, IntoElement, ParentElement as _, Render,
    Role, ScrollHandle, SharedString, StatefulInteractiveElement as _, Styled as _, Window, div,
    px,
};

use crate::assets::Icon;
use crate::commands::LATER;
use crate::desk::Models;
use crate::parts::{Button, Look as _, icon, ring, scrollbar, words};
use crate::theme;
use crate::timeline::board::{Board, Clip};
use crate::timeline::values::{Value, leader, value_field, value_slider, values_of};

pub struct Inspector {
    models: Models,
    closed: Vec<&'static str>,
    scroll: ScrollHandle,
}

impl Inspector {
    pub fn new(models: Models, cx: &mut Context<Self>) -> Self {
        cx.observe(&models.session, |_, _, cx| cx.notify()).detach();
        cx.observe(&models.stage, |_, _, cx| cx.notify()).detach();
        Self {
            models,
            closed: Vec::new(),
            scroll: ScrollHandle::new(),
        }
    }

    fn section(
        &self,
        name: &'static str,
        rows: Vec<AnyElement>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let is_open = !self.closed.contains(&name);
        let arrow = match is_open {
            true => Icon::ChevronDown,
            false => Icon::ChevronRight,
        };
        let title = div()
            .id(name)
            .role(Role::Button)
            .aria_label(name)
            .aria_expanded(is_open)
            .tab_index(0)
            .flex()
            .items_center()
            .gap(px(4.0))
            .h(px(28.0))
            .rounded(theme::RADIUS_CONTROL)
            .cursor_pointer()
            .focus_visible(ring)
            .on_click(cx.listener(move |this, _, _, cx| {
                match this.closed.iter().position(|it| *it == name) {
                    Some(index) => drop(this.closed.remove(index)),
                    None => this.closed.push(name),
                }
                cx.notify();
            }))
            .child(icon(arrow, 12.0, theme::TEXT_3))
            .child(words(name, theme::BODY, theme::TEXT).font_weight(theme::SEMIBOLD));
        div()
            .flex()
            .flex_col()
            .pb(px(8.0))
            .child(title)
            .children(is_open.then(|| div().flex().flex_col().pl(px(16.0)).children(rows)))
            .into_any_element()
    }

    fn clip_sections(
        &self,
        board: &Arc<Board>,
        clip: &Clip,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let has = values_of(board, clip);
        let rows = |wanted: &[Value], cx: &mut Context<Self>| -> Vec<AnyElement> {
            let shown = wanted.iter().filter(|value| has.contains(value));
            shown
                .map(|value| self.value_row(board, clip, *value, cx))
                .collect()
        };
        use Value::*;
        let sections: [(&'static str, &[Value]); 4] = [
            ("Time", &[Length]),
            ("Transform", &[Scale, Opacity]),
            ("Speed", &[Speed]),
            ("Sound", &[Volume, FadeIn, FadeOut]),
        ];
        let mut shown = Vec::new();
        for (name, wanted) in sections {
            let mut rows = rows(wanted, cx);
            if name == "Transform" && !rows.is_empty() {
                rows.insert(0, self.position(board, clip, cx));
            }
            if !rows.is_empty() {
                shown.push(self.section(name, rows, cx));
            }
        }
        shown
    }

    fn value_row(&self, board: &Arc<Board>, clip: &Clip, value: Value, cx: &App) -> AnyElement {
        let field = value_field(&self.models, board, clip, value, cx);
        let slider = value_slider(&self.models, board, clip, value, 100.0, cx);
        let control = div()
            .flex()
            .items_center()
            .gap(px(10.0))
            .children(slider)
            .child(field.without_label().width(66.0));
        row(value.name(), control)
    }

    fn position(&self, board: &Arc<Board>, clip: &Clip, cx: &App) -> AnyElement {
        let side = |value| {
            value_field(&self.models, board, clip, value, cx)
                .label_inside()
                .width(122.0)
        };
        div()
            .flex()
            .items_center()
            .justify_between()
            .h(px(28.0))
            .child(side(Value::X))
            .child(side(Value::Y))
            .into_any_element()
    }

    fn project_section(&self, board: &Board, cx: &mut Context<Self>) -> AnyElement {
        let canvas = &board.project.canvas;
        let rows = vec![
            fact("Canvas", format!("{} × {}", canvas.width, canvas.height)),
            fact("Frame rate", format!("{} fps", canvas.fps)),
            fact("Length", crate::number::clock(board.end / board.fps)),
        ];
        self.section("Project", rows, cx)
    }
}

fn row(name: &'static str, control: impl IntoElement) -> AnyElement {
    div()
        .flex()
        .items_center()
        .justify_between()
        .h(px(28.0))
        .child(words(name, theme::SMALL, theme::TEXT_2))
        .child(control)
        .into_any_element()
}

fn fact(name: &'static str, value: impl Into<SharedString>) -> AnyElement {
    let value = value.into();
    div()
        .id(name)
        .role(Role::Label)
        .aria_label(format!("{name}, {value}"))
        .child(row(
            name,
            words(value, theme::SMALL, theme::TEXT)
                .font_weight(theme::MEDIUM)
                .figures(),
        ))
        .into_any_element()
}

impl Render for Inspector {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let session = self.models.session.read(cx);
        let selected = session.selected.clone();
        let sections = match session.board() {
            Some(board) => match leader(&board, &selected) {
                Some(clip) => self.clip_sections(&board, clip, cx),
                None => vec![self.project_section(&board, cx)],
            },
            None => Vec::new(),
        };
        let tab = |name: &'static str| Button::quiet(name, name).colour(theme::TEXT).without_fill();
        let tabs = div()
            .id("inspector-tabs")
            .role(Role::Group)
            .aria_label("Inspector")
            .flex()
            .flex_none()
            .items_center()
            .h(px(44.0))
            .px(px(8.0))
            .child(tab("Inspector").selected(true))
            .child(tab("History").disabled(Some(LATER)));
        div()
            .id("inspector")
            .role(Role::Complementary)
            .aria_label("Inspector")
            .size_full()
            .flex()
            .flex_col()
            .bg(theme::PANEL)
            .child(tabs)
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .child(
                        div()
                            .id("inspector-body")
                            .size_full()
                            .overflow_y_scroll()
                            .track_scroll(&self.scroll)
                            .px(px(14.0))
                            .children(sections),
                    )
                    .child(scrollbar(&self.scroll)),
            )
    }
}
