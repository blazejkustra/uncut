//! The brief and the storyboard at reading size, over the viewer.

use std::sync::Arc;

use gpui::{
    AnyElement, App, Context, InteractiveElement as _, IntoElement, ObjectFit, ParentElement as _,
    Render, Role, ScrollHandle, SharedString, StatefulInteractiveElement as _, Styled as _,
    StyledImage as _, Window, div, img, px,
};

use uncut_model::MediaKind;

use super::brief::BriefForm;
use super::plan_edit::Editing;
use super::thread::go_to;
use crate::agent::{Beat, Plan, RequestKind, Still};
use crate::assets::Icon;
use crate::desk::Models;
use crate::number::clock;
use crate::parts::{Button, Look as _, Scrollbar, ring, thumbnail, words};
use crate::theme;

const COLUMN: f32 = 620.0;

pub struct PlanPage {
    pub(super) models: Models,
    pub(super) editing: Option<Editing>,
    pub(super) brief: Option<BriefForm>,
    scroll: ScrollHandle,
}

/// A picture of a shot, or its place until it is there.
pub(super) fn still(
    models: &Models,
    picture: &Still,
    (width, height): (f32, f32),
    cx: &mut App,
) -> AnyElement {
    let place = div()
        .w(px(width))
        .h(px(height))
        .flex_none()
        .rounded(theme::RADIUS_CLIP)
        .overflow_hidden()
        .bg(theme::RAISED);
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

impl PlanPage {
    pub fn new(models: Models, cx: &mut Context<Self>) -> Self {
        cx.observe(&models.talk, |this, _, cx| {
            this.forget_edits(cx);
            cx.notify();
        })
        .detach();
        cx.observe(&models.pictures, |_, _, cx| cx.notify())
            .detach();
        Self {
            models,
            editing: None,
            brief: None,
            scroll: ScrollHandle::new(),
        }
    }

    /// The storyboard request that waits for an answer.
    fn asked(&self, cx: &App) -> Option<String> {
        let request = self.models.talk.read(cx).agent()?.requests.first()?;
        matches!(request.kind, RequestKind::Storyboard).then(|| request.id.clone())
    }

    fn forget_edits(&mut self, cx: &App) {
        let asked = self.asked(cx);
        if self.editing.as_ref().map(|it| &it.request) != asked.as_ref() {
            self.editing = None;
        }
    }

    fn edit_button(&self, plan: &Arc<Plan>, cx: &mut Context<Self>) -> Option<Button> {
        let request = self.asked(cx)?;
        let page = cx.entity();
        if self.editing.is_some() {
            let button = Button::quiet("plan-as-proposed", "Back to the proposal");
            return Some(button.on_press(move |_, _, cx| {
                page.update(cx, |page, cx| {
                    page.editing = None;
                    let talk = page.models.talk.clone();
                    talk.update(cx, |talk, cx| talk.set_plan_edit(None, cx));
                    cx.notify();
                });
            }));
        }
        let plan = plan.clone();
        let button = Button::secondary("edit-plan", "Edit the shots");
        Some(button.on_press(move |_, window, cx| {
            page.update(cx, |page, cx| {
                let editing = Editing::new(request.clone(), &plan.beats, window, cx);
                page.editing = Some(editing);
                cx.notify();
            });
        }))
    }

    fn state_of(&self, plan: &Plan, cx: &App) -> String {
        if self.asked(cx).is_none() {
            return match plan.is_approved {
                true => "Approved",
                false => "Not approved",
            }
            .to_string();
        }
        match self.edited_length(&plan.beats, cx) {
            Some(length) => format!("Your version, {}", clock(length)),
            None => "Waiting for your approval".to_string(),
        }
    }

    fn beat(&self, index: usize, beat: &Beat, cx: &mut Context<Self>) -> AnyElement {
        let picture = picture_of(&self.models, beat, cx);
        let picture = picture.map(|it| still(&self.models, &it, (128.0, 72.0), cx));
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
        let beats: Vec<_> = match self.editing {
            Some(_) => self.edited_rows(&plan.beats, cx),
            None => {
                let beats = plan.beats.iter().enumerate();
                beats
                    .map(|(index, beat)| self.beat(index, beat, cx))
                    .collect()
            }
        };
        let state = self.state_of(plan, cx);
        let edit = self.edit_button(plan, cx);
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
            .into_any_element();
        let brief = self.brief(plan, cx);
        let is_asked = self.asked(cx).is_some();
        let parts = if is_asked {
            [storyboard, brief]
        } else {
            [brief, storyboard]
        };
        div()
            .mx_auto()
            .max_w(px(COLUMN))
            .w_full()
            .px(px(24.0))
            .pb(px(32.0))
            .flex()
            .flex_col()
            .gap(px(24.0))
            .child(
                words(plan.film.clone(), theme::DISPLAY, theme::TEXT)
                    .font_weight(theme::SEMIBOLD)
                    .whitespace_normal(),
            )
            .children(parts)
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
