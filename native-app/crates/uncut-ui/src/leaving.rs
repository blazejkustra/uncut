//! What still runs or isn't saved when a project, a window or the app is to close.

use std::rc::Rc;
use std::time::Duration;

use gpui::{
    App, AppContext as _, Context, Global, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, Role, SharedString, StatefulInteractiveElement as _, Styled as _,
    Window, WindowId, div, px,
};
use tokio::sync::mpsc;
use uncut_protocol::{GenerateJob, GenerateJobs, GenerateKind, Nothing, Subscription, subscribe};

use crate::agent::{Order, Status};
use crate::app::host_of_app;
use crate::assets::Icon;
use crate::desk::Models;
use crate::exports::{file_name, is_active, short_words};
use crate::finder::title_of;
use crate::making::runs;
use crate::parts::{Button, Popups, Run, go_home, icon, sheet, words};
use crate::routing;
use crate::session::Session;
use crate::shell::{is_typing, window_tabs};
use crate::theme;

const WIDTH: f32 = 440.0;
/// What was typed is on its way to the project after this.
const FIELD_SETTLES: Duration = Duration::from_millis(60);
/// How long an edit may take before the user hears of it.
const MOST_LOOKS: usize = 30;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Leave {
    /// The window stays, and with it what doesn't need the project.
    Project,
    ProjectAndWindow,
    /// Of a window without a project.
    Window,
    App,
}

impl Leave {
    fn title(self) -> &'static str {
        match self {
            Self::Project | Self::ProjectAndWindow => "Close this project?",
            Self::Window => "Close this window?",
            Self::App => "Quit Uncut?",
        }
    }

    fn verb(self) -> &'static str {
        match self {
            Self::Project | Self::ProjectAndWindow | Self::Window => "close",
            Self::App => "quit",
        }
    }
}

/// The generations of a window, which nothing else but their panel follows.
pub struct Generations {
    jobs: Vec<GenerateJob>,
    _updates: Subscription,
}

impl Generations {
    pub fn new(session: &gpui::Entity<Session>, cx: &mut Context<Self>) -> Self {
        let client = session.read(cx).client.clone();
        let (send, mut receive) = mpsc::unbounded_channel();
        let updates = subscribe::<GenerateJobs>(&client, Nothing {}, move |update| {
            send.send(update).ok();
        });
        cx.spawn(async move |this, cx| {
            while let Some(Ok(jobs)) = receive.recv().await {
                let taken = this.update(cx, |this, cx| {
                    this.jobs = jobs;
                    cx.notify();
                });
                if taken.is_err() {
                    break;
                }
            }
        })
        .detach();
        Self {
            jobs: Vec::new(),
            _updates: updates,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
struct Pending {
    text: SharedString,
    ends: Ends,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Ends {
    ByItself,
    /// It is lost when nobody saves it.
    Saved,
    /// Only the user can send it.
    Sent,
}

impl Pending {
    fn is_lost(&self) -> bool {
        self.ends != Ends::ByItself
    }
}

fn running(text: impl Into<SharedString>) -> Pending {
    Pending {
        text: text.into(),
        ends: Ends::ByItself,
    }
}

fn pending(leave: Leave, models: &Models, cx: &App) -> Vec<Pending> {
    let mut all = of_project(models, cx);
    if leave != Leave::Project {
        all.extend(of_window(models, cx));
    }
    all
}

fn of_project(models: &Models, cx: &App) -> Vec<Pending> {
    let session = models.session.read(cx);
    if session.open().is_none() {
        return Vec::new();
    }
    let mut all = Vec::new();
    if let Some(trouble) = session.trouble().filter(|trouble| trouble.can_retry) {
        all.push(Pending {
            text: format!("The last change isn't saved. {}", trouble.why).into(),
            ends: Ends::Saved,
        });
    }
    if models.talk.read(cx).is_writing {
        all.push(Pending {
            text: "A message to the agent isn't sent. It won't be kept".into(),
            ends: Ends::Sent,
        });
    }
    if models.desk.read(cx).is_recording {
        all.push(running("A recording is running. Stop it first to keep it"));
    }
    if session.is_sending() {
        all.push(running("The last change is being saved"));
    }
    if let Some((done, total)) = models.imports.read(cx).progress(cx) {
        all.push(running(match total - done.min(total) {
            0 | 1 => "A file is being added".to_string(),
            left => format!("{left} files are being added"),
        }));
    }
    let agents = models.talk.read(cx).state().agents.iter();
    all.extend(agents.filter_map(|agent| {
        let does = match agent.status {
            Status::Idle => return None,
            Status::Working => "is working",
            Status::Waiting => "is waiting for your answer",
        };
        Some(running(format!("{} {does}", agent.name)))
    }));
    let links = models.links.read(cx).active(cx);
    let links = links.iter();
    all.extend(links.map(|job| running(format!("{} is being downloaded", title_of(job)))));
    all
}

fn of_window(models: &Models, cx: &App) -> Vec<Pending> {
    let exports = models.exports.read(cx).all().iter();
    let exports = exports.filter(|job| is_active(job)).map(|job| {
        let state = short_words(job).to_lowercase();
        running(format!(
            "{} is being exported, {state}",
            file_name(&job.output)
        ))
    });
    let made = models.generations.read(cx).jobs.iter();
    let made = made.filter(|job| runs(job)).map(|job| {
        running(match job.kind {
            GenerateKind::Image => "A picture is being generated",
            GenerateKind::Video => "A video is being generated",
            GenerateKind::Audio => "A sound is being generated",
        })
    });
    exports.chain(made).collect()
}

struct LeaveSheet {
    leave: Leave,
    models: Models,
    left: Vec<Pending>,
    waits: bool,
    done: Option<Run>,
}

fn is_settled(models: &Models, window: &Window, cx: &App) -> bool {
    let session = models.session.read(cx);
    session.open().is_none() || !is_typing(window) && !session.is_sending()
}

/// Does it when nothing is pending. Else the user decides.
pub fn ask(
    leave: Leave,
    models: &Models,
    window: &mut Window,
    cx: &mut App,
    done: impl Fn(&mut Window, &mut App) + 'static,
) {
    if is_settled(models, window, cx) {
        ask_now(leave, models, window, cx, Rc::new(done));
        return;
    }
    go_home(window, cx);
    let (models, done) = (models.clone(), Rc::new(done));
    window
        .spawn(cx, async move |cx| {
            for _ in 0..MOST_LOOKS {
                cx.background_executor().timer(FIELD_SETTLES).await;
                let settled = cx.update(|window, cx| is_settled(&models, window, cx));
                if settled.unwrap_or(true) {
                    break;
                }
            }
            cx.update(|window, cx| ask_now(leave, &models, window, cx, done))
                .ok();
        })
        .detach();
}

fn ask_now(leave: Leave, models: &Models, window: &mut Window, cx: &mut App, done: Run) {
    let left = pending(leave, models, cx);
    if left.is_empty() {
        done(window, cx);
        return;
    }
    let models = models.clone();
    let view = cx.new(|cx| LeaveSheet::new(leave, models, left, done, window, cx));
    Popups::open_sheet(view.into(), window, cx);
}

impl LeaveSheet {
    fn new(
        leave: Leave,
        models: Models,
        left: Vec<Pending>,
        done: Run,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        cx.observe_in(&models.session, window, |this, _, window, cx| {
            this.look(window, cx)
        })
        .detach();
        cx.observe_in(&models.desk, window, |this, _, window, cx| {
            this.look(window, cx)
        })
        .detach();
        cx.observe_in(&models.exports, window, |this, _, window, cx| {
            this.look(window, cx)
        })
        .detach();
        cx.observe_in(&models.imports, window, |this, _, window, cx| {
            this.look(window, cx)
        })
        .detach();
        cx.observe_in(&models.talk, window, |this, _, window, cx| {
            this.look(window, cx)
        })
        .detach();
        cx.observe_in(&models.links, window, |this, _, window, cx| {
            this.look(window, cx)
        })
        .detach();
        cx.observe_in(&models.generations, window, |this, _, window, cx| {
            this.look(window, cx);
        })
        .detach();
        cx.on_release(|this, cx| {
            let was_cancelled = this.done.is_some();
            if was_cancelled {
                cx.default_global::<Quitting>().0.clear();
                if this.leave == Leave::App {
                    host_of_app(cx).answer_quit(false);
                }
            }
        })
        .detach();
        Self {
            leave,
            models,
            left,
            waits: false,
            done: Some(done),
        }
    }

    /// Goes on by itself when the user said to wait and nothing is left.
    fn look(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let left = pending(self.leave, &self.models, cx);
        if self.waits && left.iter().all(|it| it.ends == Ends::Sent) {
            self.finish(window, cx);
        } else if self.left != left {
            self.left = left;
            cx.notify();
        }
    }

    fn finish(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(done) = self.done.take() {
            window.defer(cx, move |window, cx| {
                Popups::close_sheet(window, cx);
                done(window, cx);
            });
        }
    }

    fn stop(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.models.talk.read(cx).order(Order::StopAll);
        self.finish(window, cx);
    }

    fn wait(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.waits = true;
        cx.notify();
        if self.left.iter().any(|it| it.ends == Ends::Saved) {
            let session = self.models.session.clone();
            session.update(cx, |session, cx| session.retry(window, cx));
        }
    }
}

/// What leaving at once is called, and what lets it end well.
fn choices(leave: Leave, left: &[Pending]) -> (String, Option<&'static str>) {
    let has = |ends: Ends| left.iter().any(|it| it.ends == ends);
    let (loses, stops) = (has(Ends::Saved), has(Ends::ByItself));
    let verb = leave.verb();
    match (loses, stops) {
        (true, true) => (format!("Discard, stop and {verb}"), Some("Save and wait")),
        (true, false) => (format!("Discard and {verb}"), Some("Save")),
        (false, true) => (format!("Stop and {verb}"), Some("Wait")),
        (false, false) if has(Ends::Sent) => (format!("Discard and {verb}"), None),
        (false, false) => (first_large(verb), None),
    }
}

fn first_large(verb: &str) -> String {
    let (first, rest) = verb.split_at(1);
    first.to_uppercase() + rest
}

impl Render for LeaveSheet {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let lines = self.left.iter().enumerate().map(|(index, it)| {
            let ink = if it.is_lost() {
                theme::WARNING
            } else {
                theme::TEXT_3
            };
            let sign = if it.is_lost() {
                Icon::Warning
            } else {
                Icon::Info
            };
            div()
                .id(index)
                .role(Role::ListItem)
                .aria_label(it.text.clone())
                .flex()
                .gap(px(8.0))
                .child(div().pt(px(3.0)).child(icon(sign, 13.0, ink)))
                .child(
                    words(it.text.clone(), theme::BODY, theme::TEXT)
                        .flex_1()
                        .min_w_0()
                        .whitespace_normal(),
                )
        });
        let list = div()
            .id("pending")
            .role(Role::List)
            .aria_label("Still going on")
            .flex()
            .flex_col()
            .gap(px(8.0))
            .children(lines);
        let (at_once, wait) = choices(self.leave, &self.left);
        let waits = self.waits.then(|| {
            let text = match self.leave {
                Leave::Project | Leave::ProjectAndWindow => {
                    "The project closes as soon as this is done."
                }
                Leave::Window => "The window closes as soon as this is done.",
                Leave::App => "Uncut quits as soon as this is done.",
            };
            words(text, theme::BODY, theme::TEXT_2).pt(px(12.0))
        });
        let cancel = Button::secondary("cancel", "Cancel")
            .on_press(|_, window, cx| Popups::close_sheet(window, cx));
        let is_done = self.left.is_empty();
        let stop = match is_done {
            true => Button::primary("leave-now", at_once),
            false => Button::secondary("leave-now", at_once),
        };
        let stop = stop.on_press(cx.listener(|this, _, window, cx| this.stop(window, cx)));
        let mut buttons = vec![cancel.into_any_element(), stop.into_any_element()];
        if let Some(wait) = wait.filter(|_| !self.waits) {
            let wait = Button::primary("wait", wait)
                .on_press(cx.listener(|this, _, window, cx| this.wait(window, cx)));
            buttons.push(wait.into_any_element());
        }
        let nothing = is_done.then(|| words("Everything is done.", theme::BODY, theme::TEXT_2));
        let content = div()
            .flex()
            .flex_col()
            .child(list)
            .children(waits)
            .children(nothing);
        sheet(self.leave.title(), WIDTH, content, buttons)
    }
}

/// The windows that may close while the app quits.
#[derive(Default)]
struct Quitting(Vec<WindowId>);

impl Global for Quitting {}

/// Asks too when the Dock, a logout or a shutdown quits the app.
pub fn install(cx: &mut App) {
    let (send, mut receive) = mpsc::unbounded_channel();
    host_of_app(cx).listen_for_quit(Box::new(move || {
        send.send(()).ok();
    }));
    cx.spawn(async move |cx| {
        while receive.recv().await.is_some() {
            cx.update(quit);
        }
    })
    .detach();
}

/// Whether a window still does something that quitting would end.
pub fn is_busy(cx: &App) -> bool {
    let mut shells = routing::shells(cx).into_iter();
    shells.any(|(_, shell)| {
        let left = pending(Leave::App, &shell.read(cx).models, cx);
        left.iter().any(|it| !it.is_lost())
    })
}

pub fn quit(cx: &mut App) {
    leave_app(cx, |cx| {
        if !host_of_app(cx).answer_quit(true) {
            cx.quit();
        }
    });
}

/// Quits in the same way, and Uncut opens again.
pub fn open_again(cx: &mut App) {
    leave_app(cx, |cx| match crate::app::is_driven(cx) {
        true => cx.quit(),
        false => cx.restart(),
    });
}

/// Asks in one window after the other, and does it when none has anything left.
pub fn leave_app(cx: &mut App, done: fn(&mut App)) {
    let mut shells = routing::shells(cx);
    let asked = cx.default_global::<Quitting>().0.clone();
    shells.retain(|(window, _)| !asked.contains(&window.window_id()));
    let waiting = shells.into_iter().find(|(window, shell)| {
        let models = shell.read(cx).models.clone();
        let is_free = window.update(cx, |_, window, cx| {
            is_settled(&models, window, cx) && pending(Leave::App, &models, cx).is_empty()
        });
        !is_free.unwrap_or(true)
    });
    let Some((window, shell)) = waiting else {
        done(cx);
        return;
    };
    let models = shell.read(cx).models.clone();
    let is_driven = crate::app::is_driven(cx);
    window
        .update(cx, |_, window, cx| {
            if !is_driven {
                window.activate_window();
            }
            let id = window.window_handle().window_id();
            ask(Leave::App, &models, window, cx, move |_, cx| {
                cx.defer(move |cx| {
                    cx.default_global::<Quitting>().0.push(id);
                    leave_app(cx, done);
                });
            });
        })
        .ok();
}

/// Closes the project, and the window becomes Welcome. It goes too when Welcome is open already or
/// when it is one of several tabs.
pub fn close_project(models: &Models, window: &mut Window, cx: &mut App) {
    let models = models.clone();
    window.defer(cx, move |window, cx| {
        let leave = match has_company(window, cx) {
            true => Leave::ProjectAndWindow,
            false => Leave::Project,
        };
        let asked = models.clone();
        ask(leave, &asked, window, cx, move |window, cx| {
            let models = models.clone();
            window.defer(cx, move |window, cx| end(leave, &models, window, cx));
        });
    });
}

fn has_company(window: &Window, cx: &App) -> bool {
    window_tabs::count(window) > 1 || routing::other_welcome(window, cx).is_some()
}

fn end(asked: Leave, models: &Models, window: &mut Window, cx: &mut App) {
    let session = models.session.clone();
    match (has_company(window, cx), asked) {
        (false, _) => session.update(cx, |session, cx| session.close(window, cx)),
        // Welcome opened while the user was asked, and nobody asked about the exports.
        (true, Leave::Project) => close_project(models, window, cx),
        (true, _) => session.update(cx, |session, cx| {
            session.close_with_window(routing::leave_to_welcome, window, cx);
        }),
    }
}

/// For the red button of a window: false when the window doesn't close now.
pub fn may_close(models: &Models, window: &mut Window, cx: &mut App) -> bool {
    if models.session.read(cx).open().is_some() {
        close_project(models, window, cx);
        return false;
    }
    if is_settled(models, window, cx) && pending(Leave::Window, models, cx).is_empty() {
        return true;
    }
    ask(Leave::Window, models, window, cx, |window, _| {
        window.remove_window()
    });
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_buttons_say_what_becomes_of_it() {
        let export = running("Film.mp4 is being exported, 43 %");
        let edit = Pending {
            text: "The last change isn't saved.".into(),
            ends: Ends::Saved,
        };
        let of = |left: &[Pending]| choices(Leave::App, left);
        assert_eq!(
            of(std::slice::from_ref(&export)),
            ("Stop and quit".into(), Some("Wait"))
        );
        assert_eq!(
            of(std::slice::from_ref(&edit)),
            ("Discard and quit".into(), Some("Save"))
        );
        let both = of(&[edit, export]);
        assert_eq!(
            both,
            ("Discard, stop and quit".into(), Some("Save and wait"))
        );
        assert_eq!(of(&[]).0, "Quit");
    }
}
