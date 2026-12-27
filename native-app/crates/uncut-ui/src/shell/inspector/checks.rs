//! The Checks tab: what the rules of taste found in the project. A finding goes to its place, and some come with their fix.

use gpui::{
    AnyElement, App, Context, Entity, InteractiveElement as _, IntoElement, ParentElement as _,
    Render, Role, ScrollHandle, SharedString, StatefulInteractiveElement as _, Styled as _, Task,
    Window, div, px,
};
use uncut_protocol::{
    CheckFinding, CheckFix, CheckSeverity, Nothing, ProjectCheck, ProjectChecks, Refusal, call,
};

use crate::desk::Models;
use crate::number::clock;
use crate::parts::{Button, Look as _, Scrollbar, nothing, ring, words};
use crate::session::Session;
use crate::theme;

pub struct Checks {
    models: Models,
    reading: Option<Task<()>>,
    found: Option<Found>,
    is_shown: bool,
    scroll: ScrollHandle,
}

struct Found {
    dir: String,
    /// The one that was there when it was asked. The answer may be about a later one.
    revision: u64,
    told: Result<ProjectChecks, Refusal>,
}

fn count(checks: &[CheckFinding]) -> String {
    let notes = checks
        .iter()
        .filter(|check| check.severity == CheckSeverity::Info)
        .count();
    let word = if notes == 1 { "note" } else { "notes" };
    match (checks.len() - notes, notes) {
        (0, 0) => String::new(),
        (0, notes) => format!("Nothing to fix, {notes} {word}"),
        (fixes, 0) => format!("{fixes} to fix"),
        (fixes, notes) => format!("{fixes} to fix, {notes} {word}"),
    }
}

/// Some hints name a tool of the agent in brackets.
fn without_tools(hint: &str) -> String {
    let Some((before, rest)) = hint.split_once(" (") else {
        return hint.to_string();
    };
    match rest.split_once(')') {
        Some((inside, after)) if inside.contains('_') => format!("{before}{after}"),
        _ => hint.to_string(),
    }
}

/// Goes to its place, with what it is about selected.
fn go_to(models: &Models, finding: &CheckFinding, cx: &mut App) {
    models.session.update(cx, |session, cx| {
        session.set_selection(finding.items.clone(), cx);
    });
    if let Some(frame) = finding.frame {
        models
            .transport
            .update(cx, |transport, cx| transport.seek(frame, cx));
    }
}

impl Checks {
    pub fn new(models: Models, cx: &mut Context<Self>) -> Self {
        cx.observe(&models.session, Self::project_changed).detach();
        Self {
            models,
            reading: None,
            found: None,
            is_shown: false,
            scroll: ScrollHandle::new(),
        }
    }

    fn project_changed(&mut self, session: Entity<Session>, cx: &mut Context<Self>) {
        if !self.is_shown {
            return;
        }
        let open = session.read(cx).open().map(|open| &open.snapshot);
        let Some(open) = open else {
            self.found = None;
            self.reading = None;
            return;
        };
        let is_known = self
            .found
            .as_ref()
            .is_some_and(|found| found.dir == open.dir && found.revision == open.revision);
        if !is_known && self.reading.is_none() {
            self.read(cx);
        }
    }

    /// While it doesn't show, nothing is checked again after an edit.
    pub fn set_shown(&mut self, is_shown: bool, cx: &mut Context<Self>) {
        self.is_shown = is_shown;
        if is_shown {
            self.project_changed(self.models.session.clone(), cx);
        }
    }

    fn read(&mut self, cx: &mut Context<Self>) {
        let session = self.models.session.read(cx);
        let Some(open) = session.open() else { return };
        let (dir, revision) = (open.snapshot.dir.clone(), open.snapshot.revision);
        let asked = call::<ProjectCheck>(&session.client, Nothing {});
        self.reading = Some(cx.spawn(async move |this, cx| {
            let told = asked.await;
            this.update(cx, |this, cx| {
                this.reading = None;
                this.found = Some(Found {
                    dir,
                    revision,
                    told,
                });
                this.project_changed(this.models.session.clone(), cx);
                cx.notify();
            })
            .ok();
        }));
        cx.notify();
    }

    fn fix(&self, fix: CheckFix, window: &mut Window, cx: &mut App) {
        self.models.session.update(cx, |session, cx| {
            session.send(fix.ops, fix.summary, window, cx);
        });
    }

    fn row(
        &self,
        at: usize,
        finding: &CheckFinding,
        fps: f64,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let time = finding.frame.map(|frame| clock(frame / fps));
        let ink = match finding.severity {
            CheckSeverity::Error => theme::ERROR,
            CheckSeverity::Warn => theme::WARNING,
            CheckSeverity::Info => theme::TEXT_3,
        };
        let name = match &time {
            Some(time) => format!("{time}, {}", finding.message),
            None => finding.message.clone(),
        };
        let (models, about) = (self.models.clone(), finding.clone());
        let has_place = finding.frame.is_some() || !finding.items.is_empty();
        let sentence =
            words(finding.message.clone(), theme::SMALL, theme::TEXT).whitespace_normal();
        let hint = finding.hint.as_deref().map(without_tools);
        let hint = hint.map(|hint| words(hint, theme::SMALL, theme::TEXT_3).whitespace_normal());
        let fix = finding.fix.clone().map(|fix| {
            let press = cx.listener(move |this, _, window, cx| this.fix(fix.clone(), window, cx));
            div().flex().child(
                Button::secondary(("fix", at), "Fix")
                    .height(theme::DENSE)
                    .disabled(
                        self.reading
                            .is_some()
                            .then_some("It is being checked again"),
                    )
                    .on_press(press),
            )
        });
        let place = div()
            .id(("finding", at))
            .role(Role::Button)
            .aria_label(name)
            .flex()
            .gap(px(8.0))
            .px(px(8.0))
            .py(px(8.0))
            .child(
                words(time.unwrap_or_default(), theme::SMALL, theme::ACCENT)
                    .figures()
                    .flex_none()
                    .w(px(30.0)),
            )
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_w_0()
                    .flex_col()
                    .gap(px(4.0))
                    .child(sentence)
                    .children(hint)
                    .children(fix),
            )
            .child(
                div()
                    .flex_none()
                    .mt(px(5.0))
                    .size(px(6.0))
                    .rounded_full()
                    .bg(ink),
            );
        if !has_place {
            return place.into_any_element();
        }
        place
            .tab_index(0)
            .focus_visible(ring)
            .rounded(theme::RADIUS_CONTROL)
            .cursor_pointer()
            .hover(|style| style.bg(theme::HOVER))
            .on_click(move |_, _, cx| go_to(&models, &about, cx))
            .into_any_element()
    }
}

impl Render for Checks {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let told = self.found.as_ref().map(|found| &found.told);
        let (said, findings): (SharedString, _) = match told {
            None => ("Checking…".into(), Vec::new()),
            Some(Err(refusal)) => (refusal.message.clone().into(), Vec::new()),
            Some(Ok(told)) => (count(&told.checks).into(), told.checks.clone()),
        };
        let is_good = told.is_some_and(|told| told.as_ref().is_ok_and(|it| it.checks.is_empty()));
        let board = self.models.session.read(cx).kept_board();
        let fps = board.map_or(30.0, |board| board.fps);
        let again = Button::secondary("check-again", "Check again")
            .size(theme::SMALL)
            .height(theme::DENSE)
            .disabled(self.reading.is_some().then_some("It is being checked"))
            .on_press(cx.listener(|this, _, _, cx| this.read(cx)));
        let rows: Vec<_> = findings
            .iter()
            .enumerate()
            .map(|(at, finding)| self.row(at, finding, fps, cx))
            .collect();
        let good = is_good.then(|| {
            nothing(
                "Nothing to fix",
                "Text, sound, colours, fonts and gaps are as they should be.",
            )
        });
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .justify_between()
                    .pl(px(16.0))
                    .pr(px(8.0))
                    .pb(px(4.0))
                    .child(words(said, theme::SMALL, theme::TEXT_2))
                    .child(again),
            )
            .children(good)
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .child(
                        div()
                            .id("checks")
                            .role(Role::List)
                            .aria_label("Checks")
                            .size_full()
                            .overflow_y_scroll()
                            .track_scroll(&self.scroll)
                            .px(px(8.0))
                            .pb(px(12.0))
                            .children(rows),
                    )
                    .child(Scrollbar::new("checks-scrollbar", &self.scroll)),
            )
    }
}
