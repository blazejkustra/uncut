use std::time::Duration;

use gpui::prelude::FluentBuilder as _;
use gpui::{
    Animation, AnimationExt as _, Context, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, Role, SharedString, StatefulInteractiveElement as _, Styled as _,
    Task, Window, div, px,
};

use super::{Button, Look as _, Run, icon, words};
use crate::assets::Icon;
use crate::theme;

/// Wider lines are hard to read.
const WIDEST: f32 = 520.0;
/// Of a message from elsewhere that never ends.
const MOST_LINES: usize = 6;

pub struct Toast {
    text: SharedString,
    is_error: bool,
    stays: bool,
    action: Option<(SharedString, Run)>,
}

impl Toast {
    pub fn new(text: impl Into<SharedString>) -> Self {
        Self {
            text: text.into(),
            is_error: false,
            stays: false,
            action: None,
        }
    }

    /// Stays until it is closed.
    pub fn error(text: impl Into<SharedString>) -> Self {
        Self {
            is_error: true,
            stays: true,
            ..Self::new(text)
        }
    }

    /// Until it is closed or withdrawn.
    pub fn stays(mut self) -> Self {
        self.stays = true;
        self
    }

    pub fn action(mut self, name: impl Into<SharedString>, run: Run) -> Self {
        self.action = Some((name.into(), run));
        self
    }
}

/// As long as it takes to read.
fn time_for(text: &str) -> Duration {
    const PER_LETTER: Duration = Duration::from_millis(80);
    let time = PER_LETTER * text.chars().count() as u32;
    time.clamp(theme::TOAST_FOR, theme::TOAST_MOST)
}

/// One toast at a time.
#[derive(Default)]
pub struct Toasts {
    shown: Option<Toast>,
    count: usize,
    _leaves: Option<Task<()>>,
}

impl Toasts {
    /// Returns the toast's number.
    pub fn show(&mut self, toast: Toast, cx: &mut Context<Self>) -> usize {
        let stays = toast.stays;
        self.shown = Some(toast);
        self.count += 1;
        self._leaves = None;
        if !stays {
            self.leave_later(cx);
        }
        cx.notify();
        self.count
    }

    fn leave_later(&mut self, cx: &mut Context<Self>) {
        let Some(toast) = &self.shown else { return };
        let time = time_for(&toast.text);
        self._leaves = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(time).await;
            this.update(cx, Self::close).ok();
        }));
    }

    /// It stays as long as the pointer is on it.
    fn hover(&mut self, is_over: bool, cx: &mut Context<Self>) {
        self._leaves = None;
        let stays = self.shown.as_ref().is_some_and(|toast| toast.is_error);
        if !is_over && !stays {
            self.leave_later(cx);
        }
    }

    /// Closes that toast, if it's still the one that shows.
    pub fn withdraw(&mut self, number: usize, cx: &mut Context<Self>) {
        if self.count == number {
            self.close(cx);
        }
    }

    pub fn close(&mut self, cx: &mut Context<Self>) {
        self.shown = None;
        self._leaves = None;
        cx.notify();
    }

    pub fn text(&self) -> Option<SharedString> {
        self.shown.as_ref().map(|toast| toast.text.clone())
    }
}

impl Render for Toasts {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(toast) = &self.shown else {
            return div().into_any_element();
        };
        let action = toast.action.clone().map(|(name, run)| {
            let close = cx.entity().downgrade();
            Button::quiet("action", name)
                .height(theme::DENSE)
                .on_press(move |_, window, cx| {
                    close.update(cx, Self::close).ok();
                    run(window, cx);
                })
        });
        let close = cx.entity().downgrade();
        let bar = div()
            .id("toast")
            .role(if toast.is_error {
                Role::Alert
            } else {
                Role::Status
            })
            .aria_label(toast.text.clone())
            .occlude()
            .on_hover(cx.listener(|this, is_over: &bool, _, cx| this.hover(*is_over, cx)))
            .popover()
            .flex()
            .items_center()
            .gap(px(8.0))
            .max_w(px(WIDEST))
            .min_w_0()
            .min_h(px(36.0))
            .py(px(8.0))
            .pl(px(12.0))
            .pr(px(6.0))
            .rounded(theme::RADIUS_BLOCK)
            .children(
                toast
                    .is_error
                    .then(|| icon(Icon::Warning, 14.0, theme::WARNING)),
            )
            .child(
                words(toast.text.clone(), theme::BODY, theme::TEXT)
                    .min_w_0()
                    .whitespace_normal()
                    .line_clamp(MOST_LINES),
            )
            .children(action)
            .when(!toast.is_error, |it| it.pr(px(12.0)))
            .when(toast.is_error, |it| {
                it.child(
                    Button::icon("close", Icon::Close, "Close")
                        .height(theme::DENSE)
                        .icon_size(14.0)
                        .on_press(move |_, _, cx| {
                            close.update(cx, Self::close).ok();
                        }),
                )
            });
        let entry = Animation::new(theme::MENU_IN).with_easing(theme::ease);
        div()
            .absolute()
            .bottom(px(12.0))
            .left_0()
            .right_0()
            .px(px(16.0))
            .flex()
            .justify_center()
            .child(bar)
            .with_animation(("toast", self.count), entry, |it, part| {
                it.opacity(part).bottom(px(8.0 + 4.0 * part))
            })
            .into_any_element()
    }
}
