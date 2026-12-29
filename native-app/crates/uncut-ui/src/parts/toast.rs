use std::time::{Duration, Instant};

use gpui::prelude::FluentBuilder as _;
use gpui::{
    Animation, AnimationExt as _, AnyElement, Context, Div, InteractiveElement as _, IntoElement,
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
    actions: Vec<(SharedString, Run)>,
    project: Option<String>,
    is_of_window: bool,
    /// What it says in a narrow title bar, if that is its place.
    beside_export: Option<&'static str>,
    about: Option<SharedString>,
}

impl Toast {
    pub fn new(text: impl Into<SharedString>) -> Self {
        Self {
            text: text.into(),
            is_error: false,
            stays: false,
            actions: Vec::new(),
            project: None,
            is_of_window: false,
            beside_export: None,
            about: None,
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
        self.actions.push((name.into(), run));
        self
    }

    /// Waits until this project is open in the window. Without it a toast is of the open project.
    pub fn of(mut self, project: impl Into<String>) -> Self {
        self.project = Some(project.into());
        self
    }

    /// Stays when another project is opened.
    pub fn of_window(mut self) -> Self {
        self.is_of_window = true;
        self
    }

    /// Stands in the title bar while a project is open, where it lies on nothing.
    pub fn beside_export(mut self, in_short: &'static str) -> Self {
        self.beside_export = Some(in_short);
        self
    }

    /// What it is about, for `Popups::settle` and `Popups::close_about`.
    pub fn about(mut self, cause: impl Into<SharedString>) -> Self {
        self.about = Some(cause.into());
        self
    }
}

/// As long as it takes to read, and to decide when there is something to press.
fn time_for(toast: &Toast) -> Duration {
    const PER_LETTER: Duration = Duration::from_millis(80);
    let time = PER_LETTER * toast.text.chars().count() as u32;
    let least = match toast.actions.is_empty() {
        true => theme::TOAST_FOR,
        false => theme::TOAST_WITH_CHOICE,
    };
    time.clamp(least, theme::TOAST_MOST)
}

/// The number of a toast that waits.
const NONE: usize = 0;

/// One toast at a time.
#[derive(Default)]
pub struct Toasts {
    shown: Option<Toast>,
    waiting: Vec<Toast>,
    project: Option<String>,
    count: usize,
    since: Option<Instant>,
    _leaves: Option<Task<()>>,
}

impl Toasts {
    /// Returns the toast's number.
    pub fn show(&mut self, toast: Toast, cx: &mut Context<Self>) -> usize {
        if toast.project.is_some() && toast.project != self.project {
            self.waiting.retain(|it| it.project != toast.project);
            self.waiting.push(toast);
            return NONE;
        }
        self.count += 1;
        let stays = toast.stays;
        self.shown = Some(toast);
        self.since = Some(Instant::now());
        self._leaves = None;
        if !stays {
            self.leave_later(cx);
        }
        cx.notify();
        self.count
    }

    fn leave_later(&mut self, cx: &mut Context<Self>) {
        let Some(toast) = &self.shown else { return };
        self.leave_after(time_for(toast), cx);
    }

    fn leave_after(&mut self, time: Duration, cx: &mut Context<Self>) {
        self._leaves = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(time).await;
            this.update(cx, Self::close).ok();
        }));
    }

    /// It stays as long as the pointer is on it.
    fn hover(&mut self, is_over: bool, cx: &mut Context<Self>) {
        self._leaves = None;
        let stays = self.shown.as_ref().is_some_and(|toast| toast.stays);
        if !is_over && !stays {
            self.leave_later(cx);
        }
    }

    /// The window has another project now, or none.
    pub fn go_to(&mut self, project: Option<String>, cx: &mut Context<Self>) {
        self.project = project;
        if self.shown.as_ref().is_some_and(|it| !it.is_of_window) {
            self.close(cx);
        }
        let here = |it: &Toast| it.project == self.project;
        if let Some(at) = self.waiting.iter().position(here) {
            let toast = self.waiting.remove(at);
            self.show(toast, cx);
        }
    }

    /// What this is about is no longer so. The toast goes once there was time to read it.
    pub fn settle(&mut self, cause: &str, cx: &mut Context<Self>) {
        let is_about = |it: &Toast| it.about.as_ref().is_some_and(|about| about == cause);
        self.waiting
            .retain(|it| it.project != self.project || !is_about(it));
        if let Some(toast) = self.shown.as_ref().filter(|it| is_about(it)) {
            let seen = self.since.map_or(Duration::ZERO, |since| since.elapsed());
            self.leave_after(time_for(toast).saturating_sub(seen), cx);
        }
    }

    pub fn retell(&mut self, cause: &str, text: SharedString, cx: &mut Context<Self>) {
        let is_about = |it: &&mut Toast| it.about.as_ref().is_some_and(|about| about == cause);
        if let Some(toast) = self.shown.as_mut().filter(is_about) {
            toast.text = text;
            cx.notify();
        }
    }

    pub fn close_about(&mut self, cause: &str, cx: &mut Context<Self>) {
        let about = self.shown.as_ref().and_then(|toast| toast.about.as_ref());
        if about.is_some_and(|about| about == cause) {
            self.close(cx);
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

    fn is_in_title_bar(&self) -> bool {
        let toast = self.shown.as_ref();
        self.project.is_some() && toast.is_some_and(|toast| toast.beside_export.is_some())
    }

    /// For the title bar, when that is its place.
    pub fn in_title_bar(&self, is_narrow: bool, cx: &mut Context<Self>) -> Option<AnyElement> {
        let toast = self.shown.as_ref().filter(|_| self.is_in_title_bar())?;
        let short = toast.beside_export.filter(|_| is_narrow);
        let shown = short.map_or(toast.text.clone(), SharedString::from);
        let text = words(shown, theme::SMALL, theme::TEXT_2)
            .min_w_0()
            .overflow_hidden()
            .whitespace_nowrap()
            .text_ellipsis_start();
        let line = div()
            .id("toast")
            .role(Role::Status)
            .aria_label(toast.text.clone())
            .on_hover(cx.listener(|this, is_over: &bool, _, cx| this.hover(*is_over, cx)))
            .flex()
            .min_w_0()
            .items_center()
            .gap(px(4.0))
            .child(text)
            .children(Self::actions(toast, cx));
        Some(line.into_any_element())
    }

    fn actions(toast: &Toast, cx: &mut Context<Self>) -> Option<Div> {
        let close = cx.entity().downgrade();
        let buttons = toast.actions.iter().cloned().enumerate();
        let buttons = buttons.map(|(index, (name, run))| {
            let close = close.clone();
            Button::quiet(("action", index), name)
                .height(theme::DENSE)
                .on_press(move |_, window, cx| {
                    close.update(cx, Self::close).ok();
                    run(window, cx);
                })
        });
        let is_any = !toast.actions.is_empty();
        is_any.then(|| div().flex_none().flex().children(buttons))
    }
}

impl Render for Toasts {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(toast) = self.shown.as_ref().filter(|_| !self.is_in_title_bar()) else {
            return div().into_any_element();
        };
        let actions = Self::actions(toast, cx);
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
            .children(actions)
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
