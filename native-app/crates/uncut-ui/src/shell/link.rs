//! Imports from a link: the user's own yt-dlp downloads it, and this says plainly when it isn't
//! there.

use gpui::{
    AnyElement, App, AppContext as _, ClipboardItem, Context, Entity, InteractiveElement as _,
    IntoElement, ParentElement as _, Render, Role, SharedString, Stateful,
    StatefulInteractiveElement as _, Styled as _, Window, div, px, relative,
};
use gpui_kit::component::input::{InputEvent, InputState};
use uncut_protocol::{
    DropPlace, LinkCheck, LinkJob, LinkKind, LinkPhase, LinkQuality, LinkRequest, LinkStart,
    LinkStarted, LinkTool, Nothing, Refusal, call,
};

use crate::assets::Icon;
use crate::desk::Models;
use crate::finder::title_of;
use crate::parts::{
    Button, Look as _, Popups, Segments, Select, TextField, Toast, sentence, sheet, words,
};
use crate::settings::{Page, open_settings};
use crate::theme;

const WIDTH: f32 = 440.0;
const INSTALL: &str = "brew install yt-dlp";
const RIGHTS: &str = "You need the rights to what you import. Uncut doesn't check.";
const KINDS: [(LinkKind, &str); 2] = [(LinkKind::Video, "Video"), (LinkKind::Audio, "Audio only")];
const QUALITIES: [(LinkQuality, &str); 6] = [
    (LinkQuality::Best, "Best available"),
    (LinkQuality::P2160, "Up to 4K"),
    (LinkQuality::P1440, "Up to 1440p"),
    (LinkQuality::P1080, "Up to 1080p"),
    (LinkQuality::P720, "Up to 720p"),
    (LinkQuality::P480, "Up to 480p"),
];

enum Step {
    Checking,
    Missing,
    Unavailable(SharedString),
    /// Before every import, and never remembered.
    Rights,
    Form,
    Job(String),
}

pub struct LinkDialog {
    models: Models,
    step: Step,
    tool: LinkTool,
    url: Entity<InputState>,
    kind: LinkKind,
    quality: LinkQuality,
    /// Where on the timeline it goes too.
    place: Option<DropPlace>,
    problem: Option<SharedString>,
    is_starting: bool,
}

pub fn open(models: &Models, window: &mut Window, cx: &mut App) {
    let view = cx.new(|cx| LinkDialog::new(models.clone(), window, cx));
    Popups::open_sheet(view.into(), window, cx);
}

/// For a link that was dropped.
pub fn open_with(
    models: &Models,
    link: &str,
    place: Option<DropPlace>,
    window: &mut Window,
    cx: &mut App,
) {
    let view = cx.new(|cx| {
        let mut dialog = LinkDialog::new(models.clone(), window, cx);
        dialog.place = place;
        let url = dialog.url.clone();
        url.update(cx, |url, cx| url.set_value(link.to_string(), window, cx));
        dialog
    });
    Popups::open_sheet(view.into(), window, cx);
}

impl LinkDialog {
    fn new(models: Models, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let url = cx.new(|cx| InputState::new(window, cx).placeholder("https://"));
        cx.subscribe_in(&url, window, |this, _, event, window, cx| match event {
            InputEvent::PressEnter { .. } => this.start(window, cx),
            InputEvent::Change => {
                this.problem = None;
                cx.notify();
            }
            _ => {}
        })
        .detach();
        cx.observe_in(&models.links, window, |this, _, window, cx| {
            this.follow(window, cx);
        })
        .detach();
        cx.observe_window_activation(window, |this, window, cx| {
            let is_lacking = matches!(this.step, Step::Missing | Step::Unavailable(_));
            if window.is_window_active() && is_lacking {
                this.look(cx);
            }
        })
        .detach();
        let links = models.links.clone();
        cx.on_release(move |_, cx| links.update(cx, |links, _| links.watched = None))
            .detach();
        let mut dialog = Self {
            models,
            step: Step::Checking,
            tool: LinkTool::default(),
            url,
            kind: LinkKind::Video,
            quality: LinkQuality::default(),
            place: None,
            problem: None,
            is_starting: false,
        };
        dialog.check(cx);
        dialog
    }

    fn check(&mut self, cx: &mut Context<Self>) {
        self.step = Step::Checking;
        self.look(cx);
        cx.notify();
    }

    fn look(&self, cx: &mut Context<Self>) {
        let client = self.models.session.read(cx).client.clone();
        let answer = call::<LinkCheck>(&client, Nothing {});
        cx.spawn(async move |this, cx| {
            let tool = answer.await.unwrap_or_else(|refusal| LinkTool {
                problem: Some(refusal.message),
                ..LinkTool::default()
            });
            this.update(cx, |this, cx| this.checked(tool, cx)).ok();
        })
        .detach();
    }

    fn checked(&mut self, tool: LinkTool, cx: &mut Context<Self>) {
        self.step = match (&tool.problem, tool.found) {
            (_, true) => Step::Rights,
            (Some(problem), false) => Step::Unavailable(problem.clone().into()),
            (None, false) => Step::Missing,
        };
        self.tool = tool;
        cx.notify();
    }

    fn show_form(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.step = Step::Form;
        self.url.update(cx, |url, cx| url.focus(window, cx));
        cx.notify();
    }

    fn start(&mut self, window: &Window, cx: &mut Context<Self>) {
        let url = self.url.read(cx).value().trim().to_string();
        if url.is_empty() || self.is_starting {
            return;
        }
        self.is_starting = true;
        self.problem = None;
        let request = LinkRequest {
            url,
            kind: self.kind,
            quality: (self.kind == LinkKind::Video).then_some(self.quality),
            drop: self.place.clone(),
        };
        let client = self.models.session.read(cx).client.clone();
        let answer = call::<LinkStart>(&client, request);
        cx.spawn_in(window, async move |this, cx| {
            let answer = answer.await;
            this.update_in(cx, |this, window, cx| this.started(answer, window, cx))
                .ok();
        })
        .detach();
        cx.notify();
    }

    fn started(
        &mut self,
        answer: Result<LinkStarted, Refusal>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.is_starting = false;
        match answer {
            Ok(LinkStarted { job_id }) => {
                let watched = Some(job_id.clone());
                self.models
                    .links
                    .update(cx, |links, _| links.watched = watched);
                self.step = Step::Job(job_id);
                self.follow(window, cx);
            }
            Err(refusal) if refusal.reason == "no-tool" => self.step = Step::Missing,
            Err(refusal) => self.problem = Some(refusal.message.into()),
        }
        cx.notify();
    }

    /// The dialog leaves when its download is in the project.
    fn follow(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let is_done = self.job(cx).is_some_and(|job| job.phase == LinkPhase::Done);
        if is_done {
            window.defer(cx, Popups::close_sheet);
        }
        cx.notify();
    }

    fn job<'a>(&self, cx: &'a App) -> Option<&'a LinkJob> {
        let Step::Job(id) = &self.step else {
            return None;
        };
        self.models.links.read(cx).job(id)
    }

    fn missing(&self, cx: &mut Context<Self>) -> (AnyElement, Vec<AnyElement>) {
        let command = div()
            .flex()
            .items_center()
            .justify_between()
            .h(px(36.0))
            .pl(px(12.0))
            .pr(px(4.0))
            .rounded(theme::RADIUS_CONTROL)
            .bg(theme::RAISED)
            .child(words(INSTALL, theme::BODY, theme::TEXT).font_family(theme::MONO))
            .child(
                Button::icon("copy-command", Icon::Copy, "Copy the command").on_press(
                    |_, window, cx| {
                        cx.write_to_clipboard(ClipboardItem::new_string(INSTALL.into()));
                        Popups::toast(Toast::new("Copied. Paste it in Terminal."), window, cx);
                    },
                ),
            );
        let content = column()
            .child(text(
                "yt-dlp isn't on this Mac. It is a free program that downloads from links. \
                 Uncut doesn't include it, so install it yourself with Homebrew, then check again.",
            ))
            .child(command);
        let again = Button::primary("check-again", "Check again")
            .on_press(cx.listener(|this, _, _, cx| this.check(cx)));
        (
            content.into_any_element(),
            vec![close(), again.into_any_element()],
        )
    }

    fn unavailable(
        &self,
        problem: SharedString,
        cx: &mut Context<Self>,
    ) -> (AnyElement, Vec<AnyElement>) {
        let again = Button::secondary("check-again", "Check again")
            .on_press(cx.listener(|this, _, _, cx| this.check(cx)));
        let settings = Button::primary("open-plugins", "Open Plugins")
            .on_press(|_, _, cx| open_settings(Page::Plugins, cx));
        (
            text(problem).into_any_element(),
            vec![again.into_any_element(), settings.into_any_element()],
        )
    }

    fn rights(&self, cx: &mut Context<Self>) -> (AnyElement, Vec<AnyElement>) {
        let content = column()
            .child(sentence(RIGHTS, theme::BODY, theme::TEXT))
            .child(text(
                "Import only what you made, what you have permission to use, or what its licence \
                 allows. Nothing behind a sign-in can be imported.",
            ));
        let next = Button::primary("accept-rights", "Continue")
            .on_press(cx.listener(|this, _, window, cx| this.show_form(window, cx)));
        (
            content.into_any_element(),
            vec![cancel(), next.into_any_element()],
        )
    }

    fn form(&self, cx: &mut Context<Self>) -> (AnyElement, Vec<AnyElement>) {
        let this = cx.entity();
        let kinds = KINDS.map(|(_, name)| (name.into(), SharedString::default()));
        let chosen = KINDS.iter().position(|(kind, _)| *kind == self.kind);
        let kinds = Segments::new(
            "link-kind",
            "What to import",
            kinds,
            chosen.unwrap_or(0),
            move |index, _, cx| {
                this.update(cx, |this, cx| {
                    this.kind = KINDS[index].0;
                    cx.notify();
                });
            },
        );
        let beside = match self.kind {
            LinkKind::Video => self.qualities(cx).into_any_element(),
            LinkKind::Audio => {
                words("As an m4a file", theme::SMALL, theme::TEXT_2).into_any_element()
            }
        };
        let version = self.tool.version.as_deref().unwrap_or_default();
        let with = format!("yt-dlp {version}");
        let content = column()
            .child(TextField::new("Link", &self.url).error(self.problem.clone()))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.0))
                    .child(kinds)
                    .child(beside),
            )
            .child(small(format!(
                "{RIGHTS} It is downloaded with {} on this Mac and named after its title.",
                with.trim()
            )));
        let is_empty = self.url.read(cx).value().trim().is_empty();
        let why_not = match (self.is_starting, is_empty) {
            (true, _) => Some("It starts"),
            (false, true) => Some("Paste a link first"),
            (false, false) => None,
        };
        let import = Button::primary("import-link", "Import")
            .disabled(why_not)
            .on_press(cx.listener(|this, _, window, cx| this.start(window, cx)));
        (
            content.into_any_element(),
            vec![cancel(), import.into_any_element()],
        )
    }

    fn qualities(&self, cx: &Context<Self>) -> Select {
        let this = cx.entity();
        let chosen = QUALITIES.iter().position(|(it, _)| *it == self.quality);
        let names = QUALITIES.map(|(_, name)| name);
        Select::new(
            "link-quality",
            "Quality",
            names,
            chosen,
            move |index, _, cx| {
                this.update(cx, |this, cx| {
                    this.quality = QUALITIES[index].0;
                    cx.notify();
                });
            },
        )
    }

    fn running(&self, cx: &mut Context<Self>) -> (AnyElement, Vec<AnyElement>) {
        let job = self.job(cx);
        let url = self.url.read(cx).value();
        let title = job.map_or(url, |job| title_of(job).to_string().into());
        let phase = job.map(|job| job.phase);
        let title = words(title, theme::BODY, theme::TEXT).truncate();
        match (phase, job) {
            (Some(LinkPhase::Failed), Some(job)) => {
                let why = job.error.clone().unwrap_or("It didn't work.".into());
                let why = words(why, theme::BODY, theme::ERROR).whitespace_normal();
                let content = column().child(title).child(why);
                (content.into_any_element(), vec![close(), self.again(cx)])
            }
            (Some(LinkPhase::Cancelled), _) => {
                let content = column()
                    .child(title)
                    .child(text("Cancelled. Nothing was added."));
                (content.into_any_element(), vec![close(), self.again(cx)])
            }
            _ => {
                let status = job.and_then(|job| job.status.clone());
                let status = status.unwrap_or("Starting…".into());
                let part = job.and_then(|job| job.progress).unwrap_or(0.0);
                let content = column()
                    .child(title)
                    .child(bar(part))
                    .child(text(status.clone()).figures())
                    .id("link-status")
                    .role(Role::Status)
                    .aria_label(status);
                let hide = Button::secondary("hide-link", "Hide")
                    .on_press(|_, window, cx| Popups::close_sheet(window, cx));
                let stop = self.stop(phase == Some(LinkPhase::Importing), cx);
                (
                    content.into_any_element(),
                    vec![hide.into_any_element(), stop],
                )
            }
        }
    }

    fn again(&self, cx: &mut Context<Self>) -> AnyElement {
        Button::primary("link-again", "Try again")
            .on_press(cx.listener(|this, _, window, cx| this.show_form(window, cx)))
            .into_any_element()
    }

    fn stop(&self, is_importing: bool, cx: &mut Context<Self>) -> AnyElement {
        let why_not = is_importing.then_some("It is added to the project now");
        Button::secondary("stop-link", "Cancel import")
            .disabled(why_not)
            .on_press(cx.listener(|this, _, window, cx| {
                if let Step::Job(id) = &this.step {
                    let id = id.clone();
                    this.models
                        .links
                        .update(cx, |links, cx| links.cancel(id, window, cx));
                }
            }))
            .into_any_element()
    }
}

fn column() -> gpui::Div {
    div().flex().flex_col().gap(px(12.0))
}

fn text(text: impl Into<SharedString>) -> Stateful<gpui::Div> {
    sentence(text, theme::BODY, theme::TEXT_2)
}

fn small(text: impl Into<SharedString>) -> Stateful<gpui::Div> {
    sentence(text, theme::SMALL, theme::TEXT_3)
}

pub fn bar(part: f64) -> gpui::Div {
    div()
        .h(px(2.0))
        .rounded(px(1.0))
        .bg(theme::faded(0xffffff, 0.1))
        .child(div().h_full().w(relative(part as f32)).bg(theme::ACCENT))
}

fn leave(id: &'static str, name: &'static str) -> AnyElement {
    Button::secondary(id, name)
        .on_press(|_, window, cx| Popups::close_sheet(window, cx))
        .into_any_element()
}

fn close() -> AnyElement {
    leave("leave-link", "Close")
}

fn cancel() -> AnyElement {
    leave("leave-link", "Cancel")
}

impl Render for LinkDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (content, buttons) = match &self.step {
            Step::Checking => {
                let looking = text("Looking for yt-dlp on this Mac…");
                (looking.into_any_element(), vec![cancel()])
            }
            Step::Missing => self.missing(cx),
            Step::Unavailable(problem) => self.unavailable(problem.clone(), cx),
            Step::Rights => self.rights(cx),
            Step::Form => self.form(cx),
            Step::Job(_) => self.running(cx),
        };
        sheet("Import from a link", WIDTH, content, buttons)
    }
}
