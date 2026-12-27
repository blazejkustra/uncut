//! The brief and the storyboard at reading size, over the viewer.

use std::sync::Arc;

use gpui::{
    AnyElement, App, Context, Div, InteractiveElement as _, IntoElement, ObjectFit,
    ParentElement as _, Render, Role, ScrollHandle, SharedString, StatefulInteractiveElement as _,
    Styled as _, StyledImage as _, Window, div, img, px,
};

use uncut_model::MediaKind;

use super::brief::BriefForm;
use super::plan_edit::Editing;
use super::thread::go_to;
use crate::agent::{Beat, Plan, Still};
use crate::assets::Icon;
use crate::desk::Models;
use crate::number::clock;
use crate::parts::{Button, Look as _, Scrollbar, ring, thumbnail, words};
use crate::theme;

const COLUMN: f32 = 620.0;
const SHOT: (f32, f32) = (128.0, 72.0);

pub struct PlanPage {
    pub(super) models: Models,
    pub(super) editing: Option<Editing>,
    pub(super) brief: Option<BriefForm>,
    scroll: ScrollHandle,
}

fn place((width, height): (f32, f32)) -> Div {
    div()
        .w(px(width))
        .h(px(height))
        .flex_none()
        .rounded(theme::RADIUS_CLIP)
        .overflow_hidden()
        .bg(theme::RAISED)
}

/// A picture of a shot, or its place until it is there.
pub(super) fn still(
    models: &Models,
    picture: &Still,
    (width, height): (f32, f32),
    cx: &mut App,
) -> AnyElement {
    let place = place((width, height));
    let (media, at) = match picture {
        Still::File(path) => {
            let picture = img(path.clone()).size_full().object_fit(ObjectFit::Contain);
            return place.child(picture).into_any_element();
        }
        Still::Shot(media, at) => (media, *at),
    };
    let pixels = (height * 2.0) as u32;
    let pictures = models.pictures.clone();
    let shown = pictures.update(cx, |pictures, cx| pictures.frame(media, at, pixels, cx));
    match shown {
        Some(shown) => thumbnail(shown, width, height),
        None => place.into_any_element(),
    }
}

/// The drawn picture of a shot, or a moment of the footage it is made of.
pub(super) fn picture_of(models: &Models, beat: &Beat, cx: &App) -> Option<Still> {
    beat.picture.clone().or_else(|| {
        let project = models.session.read(cx).kept_board()?.project.clone();
        let media = beat.assets.iter().find_map(|asset| {
            let mut media = project.media.iter();
            media.find(|it| it.kind != MediaKind::Audio && asset.starts_with(&it.name))
        })?;
        Some(Still::Shot(media.id.clone(), 1.0))
    })
}

pub(super) fn has_pictures(models: &Models, beats: &[Beat], cx: &App) -> bool {
    let mut beats = beats.iter();
    beats.any(|beat| picture_of(models, beat, cx).is_some())
}

/// The picture of a shot in the list. A shot without one keeps its place, so that all texts start
/// at one edge.
pub(super) fn shot(models: &Models, beat: Option<&Beat>, cx: &mut App) -> AnyElement {
    match beat.and_then(|beat| picture_of(models, beat, cx)) {
        Some(picture) => still(models, &picture, SHOT, cx),
        None => place(SHOT).into_any_element(),
    }
}

impl PlanPage {
    pub fn new(models: Models, cx: &mut Context<Self>) -> Self {
        cx.observe(&models.talk, |_, _, cx| cx.notify()).detach();
        cx.observe(&models.pictures, |_, _, cx| cx.notify())
            .detach();
        Self {
            models,
            editing: None,
            brief: None,
            scroll: ScrollHandle::new(),
        }
    }

    fn edit_button(plan: &Plan, cx: &mut Context<Self>) -> Option<Button> {
        let page = cx.entity();
        let beats = plan.beats.clone();
        let button = Button::secondary("edit-plan", "Edit the shots");
        let button = button.on_press(move |_, window, cx| {
            page.update(cx, |page, cx| {
                page.editing = Some(Editing::new(beats.clone(), window, cx));
                cx.notify();
            });
        });
        (!plan.beats.is_empty()).then_some(button)
    }

    fn state_of(&self, plan: &Plan, cx: &App) -> String {
        let edited = self.editing.as_ref().and_then(|it| it.beats(cx));
        match edited.as_ref().and_then(|beats| beats.last()) {
            Some(last) => format!("Your version, {}", clock(last.end)),
            None if plan.is_users => "Changed by you".to_string(),
            None => "The agent's plan".to_string(),
        }
    }

    fn beat(
        &self,
        index: usize,
        beat: &Beat,
        has_pictures: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let picture = has_pictures.then(|| shot(&self.models, Some(beat), cx));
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
            .children(picture)
            .child(text)
            .into_any_element()
    }

    fn page(&self, plan: &Arc<Plan>, cx: &mut Context<Self>) -> AnyElement {
        let beats: Vec<_> = match &self.editing {
            Some(editing) => self.edited_rows(editing, cx),
            None => {
                let has_pictures = has_pictures(&self.models, &plan.beats, cx);
                let beats = plan.beats.iter().enumerate();
                beats
                    .map(|(index, beat)| self.beat(index, beat, has_pictures, cx))
                    .collect()
            }
        };
        let state = self.state_of(plan, cx);
        let edit = Self::edit_button(plan, cx).filter(|_| self.editing.is_none());
        let save = self.editing.as_ref().map(|it| self.saving(it, cx));
        let storyboard = div()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.0))
                    .mb(px(8.0))
                    .child(
                        words("Storyboard", theme::TITLE, theme::TEXT).font_weight(theme::SEMIBOLD),
                    )
                    .child(div().flex_1())
                    .child(words(state, theme::SMALL, theme::TEXT_3))
                    .children(edit.map(|edit| edit.size(theme::SMALL))),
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
            .children(save)
            .into_any_element();
        let brief = self.brief(plan, cx);
        let storyboard = (!plan.beats.is_empty()).then_some(storyboard);
        div()
            .mx_auto()
            .max_w(px(COLUMN))
            .w_full()
            .px(px(24.0))
            .pt(px(20.0))
            .pb(px(32.0))
            .flex()
            .flex_col()
            .gap(px(24.0))
            .child(
                words(plan.film.clone(), theme::DISPLAY, theme::TEXT)
                    .font_weight(theme::SEMIBOLD)
                    .whitespace_normal(),
            )
            .child(brief)
            .children(storyboard)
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
                    .items_center()
                    .justify_between()
                    .h(px(theme::HEAD))
                    .pl(px(16.0))
                    .pr(px(8.0))
                    .border_b_1()
                    .border_color(theme::HAIRLINE)
                    .child(words("Plan", theme::BODY, theme::TEXT).font_weight(theme::MEDIUM))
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
