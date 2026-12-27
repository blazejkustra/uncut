//! The brief and the storyboard at reading size, over the viewer.

use std::sync::Arc;

use gpui::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement as _, Render, Role,
    ScrollHandle, SharedString, StatefulInteractiveElement as _, Styled as _, Window, div, px,
};

use super::thread::go_to;
use crate::agent::{Beat, Plan};
use crate::assets::Icon;
use crate::desk::Models;
use crate::number::clock;
use crate::parts::{Button, Look as _, Scrollbar, ring, thumbnail, words};
use crate::theme;

const COLUMN: f32 = 620.0;

pub struct PlanPage {
    models: Models,
    scroll: ScrollHandle,
}

impl PlanPage {
    pub fn new(models: Models, cx: &mut Context<Self>) -> Self {
        cx.observe(&models.talk, |_, _, cx| cx.notify()).detach();
        cx.observe(&models.pictures, |_, _, cx| cx.notify())
            .detach();
        Self {
            models,
            scroll: ScrollHandle::new(),
        }
    }

    fn beat(&self, index: usize, beat: &Beat, cx: &mut Context<Self>) -> AnyElement {
        let picture = beat.picture.as_ref().and_then(|(media, at)| {
            let pictures = self.models.pictures.clone();
            pictures.update(cx, |pictures, cx| pictures.frame(media, *at, 160, cx))
        });
        let still = beat.picture.as_ref().map(|_| match picture {
            Some(picture) => thumbnail(picture, 128.0, 72.0),
            None => div()
                .w(px(128.0))
                .h(px(72.0))
                .flex_none()
                .rounded(theme::RADIUS_CLIP)
                .bg(theme::RAISED)
                .into_any_element(),
        });
        let models = self.models.clone();
        let start = beat.start;
        let time = format!("{} to {}", clock(beat.start), clock(beat.end));
        let sound = beat
            .sound
            .clone()
            .map(|sound| words(sound, theme::SMALL, theme::TEXT_3).whitespace_normal());
        let text = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .gap(px(2.0))
            .child(
                div()
                    .flex()
                    .justify_between()
                    .gap(px(12.0))
                    .child(
                        words(beat.title.clone(), theme::BODY, theme::TEXT)
                            .font_weight(theme::MEDIUM)
                            .min_w_0()
                            .truncate(),
                    )
                    .child(words(time.clone(), theme::SMALL, theme::TEXT_3).figures()),
            )
            .child(words(beat.what.clone(), theme::BODY, theme::TEXT_2).whitespace_normal())
            .children(sound);
        div()
            .id(("beat", index))
            .role(Role::ListItem)
            .aria_label(format!("{}, {time}", beat.title))
            .tab_index(0)
            .flex()
            .gap(px(16.0))
            .p(px(8.0))
            .rounded(theme::RADIUS_ROW)
            .cursor_pointer()
            .hover(|style| style.bg(theme::RAISED))
            .focus_visible(ring)
            .on_click(move |_, _, cx| {
                let fps = models.transport.read(cx).fps();
                go_to(&models, Some(start * fps), None, cx);
            })
            .children(still)
            .child(text)
            .into_any_element()
    }

    fn facts(plan: &Arc<Plan>) -> impl IntoElement + use<> {
        let rows: Vec<_> = plan
            .facts
            .iter()
            .map(|(name, value)| {
                div()
                    .flex()
                    .gap(px(16.0))
                    .child(
                        words(name.clone(), theme::BODY, theme::TEXT_3)
                            .w(px(112.0))
                            .flex_none(),
                    )
                    .child(
                        words(value.clone(), theme::BODY, theme::TEXT_2)
                            .whitespace_normal()
                            .flex_1()
                            .min_w_0(),
                    )
            })
            .collect();
        div().flex().flex_col().gap(px(6.0)).children(rows)
    }

    fn page(&self, plan: &Arc<Plan>, cx: &mut Context<Self>) -> AnyElement {
        let beats = plan.beats.iter().enumerate();
        let beats: Vec<_> = beats
            .map(|(index, beat)| self.beat(index, beat, cx))
            .collect();
        let state = match plan.is_approved {
            true => "Approved",
            false => "Waiting for your approval",
        };
        div()
            .mx_auto()
            .max_w(px(COLUMN))
            .w_full()
            .px(px(24.0))
            .pb(px(32.0))
            .flex()
            .flex_col()
            .child(
                words(plan.film.clone(), theme::DISPLAY, theme::TEXT)
                    .font_weight(theme::SEMIBOLD)
                    .whitespace_normal(),
            )
            .child(div().h(px(16.0)))
            .child(Self::facts(plan))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .mt(px(28.0))
                    .mb(px(8.0))
                    .child(
                        words("Storyboard", theme::TITLE, theme::TEXT).font_weight(theme::SEMIBOLD),
                    )
                    .child(words(state, theme::SMALL, theme::TEXT_3)),
            )
            .child(
                div()
                    .id("beats")
                    .role(Role::List)
                    .aria_label("Storyboard")
                    .mx(px(-8.0))
                    .flex()
                    .flex_col()
                    .gap(px(4.0))
                    .children(beats),
            )
            .into_any_element()
    }
}

impl Render for PlanPage {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let plan = self.models.talk.read(cx).state().plan.clone();
        let desk = self.models.desk.clone();
        let close = Button::icon("close-plan", Icon::Close, "Close the plan")
            .key("Esc")
            .on_press(move |_, _, cx| desk.update(cx, |desk, cx| desk.show_plan(false, cx)));
        let page = plan.map(|plan| self.page(&plan, cx));
        div()
            .id("plan-page")
            .role(Role::Region)
            .aria_label(SharedString::from("Plan"))
            .size_full()
            .occlude()
            .flex()
            .flex_col()
            .bg(theme::PANEL)
            .child(
                div()
                    .flex()
                    .flex_none()
                    .justify_end()
                    .p(px(8.0))
                    .child(close),
            )
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .child(
                        div()
                            .id("plan-scroll")
                            .size_full()
                            .overflow_y_scroll()
                            .track_scroll(&self.scroll)
                            .children(page),
                    )
                    .child(Scrollbar::new("plan-scrollbar", &self.scroll)),
            )
    }
}
