//! The folded log of what the agent did.

use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement as _, Role,
    SharedString, StatefulInteractiveElement as _, Styled as _, div, px, rems,
};
use gpui_kit::component::text::TextViewStyle;

use super::Chat;
use super::thread::{step_time, worked_for};
use crate::agent::{Step, StepStatus, Turn, TurnStatus};
use crate::assets::Icon;
use crate::parts::{Look as _, icon, readable, ring, thumbnail, words};
use crate::theme;

const PICTURE: (f32, f32) = (80.0, 45.0);
const DEEPER: f32 = 14.0;

/// How the agent's text is set.
pub fn prose() -> TextViewStyle {
    let code = gpui::HighlightStyle {
        background_color: Some(theme::RAISED.into()),
        ..Default::default()
    };
    let mut block = gpui::StyleRefinement::default();
    block = block
        .bg(theme::LANE)
        .p(px(10.0))
        .font_family(theme::MONO)
        .text_size(px(12.0));
    TextViewStyle::default()
        .paragraph_gap(rems(0.5))
        .heading_font_size(|level, _| if level <= 2 { px(15.0) } else { px(14.0) })
        .inline_code(code)
        .code_block(block)
}

impl Chat {
    /// A line that opens and folds what is under it.
    pub(super) fn fold(
        &self,
        id: String,
        text: impl Into<SharedString>,
        size: theme::Type,
        colour: gpui::Rgba,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let is_open = self.models.talk.read(cx).is_open(&id);
        let text = text.into();
        let talk = self.models.talk.clone();
        let mark = match is_open {
            true => Icon::ChevronDown,
            false => Icon::ChevronRight,
        };
        div()
            .id(SharedString::from(format!("fold-{id}")))
            .role(Role::Button)
            .aria_label(text.clone())
            .aria_expanded(is_open)
            .tab_index(0)
            .flex()
            .flex_none()
            .items_center()
            .gap(px(4.0))
            .min_h(px(24.0))
            .max_w_full()
            .rounded(theme::RADIUS_CONTROL)
            .cursor_pointer()
            .text_color(colour)
            .hover(|style| style.text_color(theme::TEXT))
            .focus_visible(ring)
            .on_click(move |_, _, cx| talk.update(cx, |talk, cx| talk.toggle(&id, cx)))
            .child(
                div()
                    .type_size(size)
                    .figures()
                    .min_w_0()
                    .truncate()
                    .child(text),
            )
            .child(icon(mark, 13.0, theme::TEXT_3))
    }

    pub(super) fn log(
        &self,
        turn: &Turn,
        at: usize,
        steps: &[&Step],
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let is_running = turn.status == TurnStatus::Running;
        let done: Vec<&Step> = steps
            .iter()
            .filter(|step| step.status != StepStatus::Running || !is_running)
            .copied()
            .collect();
        if done.is_empty() {
            return None;
        }
        let id = format!("{}-log-{at}", turn.id);
        let head = self.fold(
            id.clone(),
            worked_for(&done),
            theme::BODY,
            theme::TEXT_3,
            cx,
        );
        let is_open = self.models.talk.read(cx).is_open(&id);
        let list = is_open.then(|| {
            let rows = done.iter().enumerate();
            let rows = rows.map(|(index, step)| self.step(format!("{id}-{index}"), step, cx));
            let rows: Vec<_> = rows.collect();
            div()
                .id(SharedString::from(format!("steps-{id}")))
                .role(Role::List)
                .aria_label("Steps")
                .flex()
                .flex_col()
                .children(rows)
        });
        Some(
            div()
                .flex()
                .flex_col()
                .items_start()
                .gap(px(2.0))
                .child(head)
                .children(list.map(|list| list.w_full()))
                .into_any_element(),
        )
    }

    fn step(&self, id: String, step: &Step, cx: &mut Context<Self>) -> AnyElement {
        let is_open = self.models.talk.read(cx).is_open(&id);
        let has_inside = !(step.input.is_empty()
            && step.result.is_empty()
            && step.frames.is_empty()
            && step.steps.is_empty());
        let text = self.models.session.read(cx).in_words(&step.done);
        let head = match has_inside {
            true => self.fold(id.clone(), text, theme::BODY, theme::TEXT_2, cx),
            false => words(text.clone(), theme::BODY, theme::TEXT_2)
                .id(SharedString::from(id.clone()))
                .role(Role::ListItem)
                .aria_label(text)
                .truncate(),
        };
        let failed =
            (step.status == StepStatus::Failed).then(|| icon(Icon::Warning, 13.0, theme::WARNING));
        let row = div()
            .flex()
            .items_center()
            .gap(px(6.0))
            .w_full()
            .h(px(theme::CONTROL))
            .children(failed)
            .child(head.min_w_0())
            .child(div().flex_1())
            .child(words(step_time(step), theme::SMALL, theme::TEXT_3).figures());
        let inside = (is_open && has_inside).then(|| self.inside(&id, step, cx));
        div()
            .w_full()
            .flex()
            .flex_col()
            .child(row)
            .children(inside)
            .into_any_element()
    }

    fn inside(&self, id: &str, step: &Step, cx: &mut Context<Self>) -> AnyElement {
        let input = (!step.input.is_empty()).then(|| {
            let id = SharedString::from(format!("{id}-input"));
            readable(id, step.input.clone(), theme::SMALL, theme::TEXT_2).font_family(theme::MONO)
        });
        let colour = match step.is_thinking {
            true => theme::TEXT_2,
            false => theme::TEXT_3,
        };
        let result = (!step.result.is_empty()).then(|| {
            let id = SharedString::from(format!("{id}-result"));
            readable(id, step.result.clone(), theme::SMALL, colour)
        });
        let frames = self.frames(&step.frames, cx);
        let deeper = step.steps.iter().enumerate();
        let deeper: Vec<_> = deeper
            .map(|(index, step)| self.step(format!("{id}-{index}"), step, cx))
            .collect();
        div()
            .flex()
            .flex_col()
            .gap(px(6.0))
            .pl(px(DEEPER))
            .pb(px(8.0))
            .children(input)
            .children(result)
            .children(frames)
            .when(!deeper.is_empty(), |it| {
                it.child(div().flex().flex_col().children(deeper))
            })
            .into_any_element()
    }

    fn frames(
        &self,
        frames: &[(uncut_model::Id, f64)],
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if frames.is_empty() {
            return None;
        }
        let (width, height) = PICTURE;
        let pictures = frames.iter().map(|(media, at)| {
            let picture = self
                .models
                .pictures
                .update(cx, |pictures, cx| pictures.frame(media, *at, 90, cx));
            match picture {
                Some(picture) => thumbnail(picture, width, height),
                None => div()
                    .w(px(width))
                    .h(px(height))
                    .rounded(theme::RADIUS_CLIP)
                    .bg(theme::RAISED)
                    .into_any_element(),
            }
        });
        let pictures: Vec<_> = pictures.collect();
        Some(
            div()
                .flex()
                .flex_wrap()
                .gap(px(4.0))
                .children(pictures)
                .into_any_element(),
        )
    }
}
