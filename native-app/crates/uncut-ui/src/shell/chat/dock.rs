//! What waits for an answer, directly above the composer: requests, a waiting message and what
//! stops the agent.

use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, App, Context, Entity, InteractiveElement as _, IntoElement, ParentElement as _,
    Role, SharedString, StatefulInteractiveElement as _, Styled as _, Window, div, px, relative,
};
use gpui_kit::component::input::InputState;

use super::Chat;
use super::composer::models_menu;
use crate::agent::{Help, Order, Reply, Request, RequestKind};
use crate::assets::Icon;
use crate::parts::{Button, Look as _, TextField, icon, ring, words};
use crate::theme::{self, Type};

const LIMIT: Duration = Duration::from_secs(120);
/// From here on the seconds show as a number.
const CLOSE: u64 = 20;
const LINES: usize = 4;

/// The answer being put together for the question on top.
pub struct Draft {
    request: Option<String>,
    chosen: Option<usize>,
    words: Entity<InputState>,
}

impl Draft {
    pub fn new(words: Entity<InputState>) -> Self {
        Self {
            request: None,
            chosen: None,
            words,
        }
    }

    /// Starts empty for another request.
    pub fn switch(&mut self, top: Option<&Request>, window: &mut Window, cx: &mut App) {
        let top = top.map(|request| request.id.clone());
        if top != self.request {
            self.request = top;
            self.chosen = None;
            self.words
                .update(cx, |words, cx| words.set_value("", window, cx));
        }
    }

    /// The words when some are written, else the choice.
    pub fn reply(&self, request: &Request, cx: &App) -> Option<Reply> {
        let RequestKind::Question { .. } = request.kind else {
            return Some(Reply::Yes);
        };
        let text = self.words.read(cx).value();
        match text.trim() {
            "" => self.chosen.map(Reply::Choice),
            text => Some(Reply::Text(text.to_string())),
        }
    }

    pub fn choose(&mut self, request: &Request, number: usize, cx: &mut Context<Chat>) -> bool {
        let RequestKind::Question { options, .. } = &request.kind else {
            return false;
        };
        if number >= options.len() {
            return false;
        }
        self.chosen = Some(number);
        cx.notify();
        true
    }
}

impl Chat {
    pub(super) fn send_reply(&self, request: &Request, reply: Reply, cx: &mut Context<Self>) {
        self.models.talk.read(cx).order(Order::Reply {
            request: request.id.clone(),
            reply,
        });
    }

    fn reply_button(&self, button: Button, request: &Arc<Request>, reply: Reply) -> Button {
        let (talk, request) = (self.models.talk.clone(), request.id.clone());
        button.on_press(move |_, _, cx| {
            talk.read(cx).order(Order::Reply {
                request: request.clone(),
                reply: reply.clone(),
            });
        })
    }

    pub(super) fn dock(&self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let agent = self.agent(cx)?.clone();
        let request = agent.requests.first();
        let rest = agent.requests.len().saturating_sub(1);
        let request = request.map(|request| self.request_card(request, rest, window, cx));
        let queued = agent.queued.as_ref().map(|text| self.queued(text));
        let trouble = agent.trouble.as_ref().map(|trouble| {
            let line = words(trouble.text.clone(), theme::SMALL, theme::TEXT_2);
            let help = trouble.help.map(|help| self.help(help));
            div()
                .id("trouble")
                .role(Role::Alert)
                .aria_label(trouble.text.clone())
                .flex()
                .items_center()
                .gap(px(8.0))
                .px(px(4.0))
                .child(icon(Icon::Warning, 14.0, theme::WARNING))
                .child(line.whitespace_normal().flex_1().min_w_0())
                .children(help)
                .into_any_element()
        });
        let rows: Vec<AnyElement> = [trouble, queued, request].into_iter().flatten().collect();
        if rows.is_empty() {
            return None;
        }
        let dock = div()
            .flex()
            .flex_none()
            .flex_col()
            .gap(px(8.0))
            .px(px(12.0))
            .pt(px(8.0))
            .children(rows);
        Some(dock.into_any_element())
    }

    fn help(&self, help: Help) -> Button {
        let models = self.models.clone();
        match help {
            Help::SwitchModel => Button::quiet("switch-model", "Switch model")
                .on_press(move |press, window, cx| models_menu(&models, press, window, cx)),
            Help::SignIn => Button::quiet("sign-in", "Sign in")
                .on_press(self.give(|agent| Order::SignIn { agent })),
            Help::TryAgain => Button::quiet("try-again", "Try again")
                .on_press(self.give(|agent| Order::TryAgain { agent })),
        }
        .size(theme::SMALL)
        .height(theme::DENSE)
    }

    fn give(
        &self,
        order: fn(String) -> Order,
    ) -> impl Fn(&crate::parts::Press, &mut Window, &mut App) + 'static {
        let talk = self.models.talk.clone();
        move |_, _, cx| talk.read(cx).order_agent(order)
    }

    /// The message that goes out at the end of the turn.
    fn queued(&self, text: &str) -> AnyElement {
        let (composer, own) = (self.composer.clone(), text.to_string());
        let talk = self.models.talk.clone();
        let small = |button: Button| button.size(theme::SMALL).height(theme::DENSE);
        let edit = small(Button::icon(
            "edit-queued",
            Icon::Compose,
            "Edit the waiting message",
        ))
        .icon_size(14.0)
        .on_press(move |_, window, cx| {
            composer.update(cx, |composer, cx| composer.take_back(&own, window, cx));
            talk.read(cx)
                .order_agent(|agent| Order::Queue { agent, text: None });
        });
        let remove = small(Button::icon(
            "remove-queued",
            Icon::Close,
            "Remove the waiting message",
        ))
        .icon_size(14.0)
        .on_press(self.give(|agent| Order::Queue { agent, text: None }));
        let now = small(Button::quiet("send-queued", "Send now"))
            .on_press(self.give(|agent| Order::SendQueued { agent }));
        div()
            .id("queued")
            .role(Role::Group)
            .aria_label(format!("Waiting message: {text}"))
            .flex()
            .items_center()
            .gap(px(2.0))
            .pl(px(4.0))
            .child(
                words(text.to_string(), theme::BODY, theme::TEXT_2)
                    .flex_1()
                    .min_w_0()
                    .truncate(),
            )
            .child(now)
            .child(edit)
            .child(remove)
            .into_any_element()
    }

    fn request_card(
        &self,
        request: &Arc<Request>,
        rest: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let left = request
            .until
            .map(|until| until.saturating_duration_since(Instant::now()));
        let head = div()
            .flex()
            .gap(px(8.0))
            .child(
                words(request.text.clone(), theme::BODY, theme::TEXT)
                    .font_weight(theme::MEDIUM)
                    .whitespace_normal()
                    .flex_1()
                    .min_w_0(),
            )
            .children(corner(left, rest));
        let inside = match &request.kind {
            RequestKind::Permission { target, why, .. } => self.target(request, target, why, cx),
            RequestKind::Spend { dollars, service } => {
                note(format!("About ${dollars:.2} on your own {service} key"))
            }
            RequestKind::Start { detail, .. } => note(detail.clone()),
            RequestKind::Question { options, can_write } => {
                self.question(options, *can_write, window, cx)
            }
            RequestKind::Storyboard => note("It is open beside the chat.".to_string()),
        };
        div()
            .id(SharedString::from(format!("request-{}", request.id)))
            .role(Role::AlertDialog)
            .aria_label(request.text.clone())
            .relative()
            .overflow_hidden()
            .flex()
            .flex_col()
            .gap(px(10.0))
            .p(px(14.0))
            .rounded(theme::RADIUS_SHEET)
            .bg(theme::RAISED)
            .border_1()
            .border_color(theme::BORDER_STRONG)
            .children(left.map(line_of_time))
            .child(head)
            .child(inside)
            .child(self.request_buttons(request, cx))
            .into_any_element()
    }

    /// The command or address, up to four lines until it is opened.
    fn target(
        &self,
        request: &Arc<Request>,
        target: &str,
        why: &Option<String>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let id = format!("{}-target", request.id);
        let is_open = self.models.talk.read(cx).is_open(&id);
        let lines: Vec<&str> = target.lines().collect();
        let shown = match is_open {
            true => lines.join("\n"),
            false => lines[..lines.len().min(LINES)].join("\n"),
        };
        let talk = self.models.talk.clone();
        let all = (lines.len() > LINES).then(|| {
            let name = if is_open { "Show less" } else { "Show all" };
            Button::quiet("whole-target", name)
                .size(theme::SMALL)
                .height(theme::DENSE)
                .colour(theme::TEXT_2)
                .on_press(move |_, _, cx| talk.update(cx, |talk, cx| talk.toggle(&id, cx)))
        });
        let code = words(shown, Type(12.0, 17.0), theme::TEXT_2)
            .font_family(theme::MONO)
            .whitespace_normal()
            .px(px(10.0))
            .py(px(8.0))
            .rounded(theme::RADIUS_ROW)
            .bg(theme::LANE);
        div()
            .flex()
            .flex_col()
            .items_start()
            .gap(px(6.0))
            .child(code.w_full())
            .children(all)
            .children(why.clone().map(note))
            .into_any_element()
    }

    fn question(
        &self,
        options: &[(String, String)],
        can_write: bool,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let is_written = !self.answer.words.read(cx).value().trim().is_empty();
        let chosen = self.answer.chosen.filter(|_| !is_written);
        let rows = options.iter().enumerate().map(|(index, (name, detail))| {
            let is_chosen = chosen == Some(index);
            div()
                .id(("answer", index))
                .role(Role::RadioButton)
                .aria_label(name.clone())
                .aria_toggled(is_chosen.into())
                .tab_index(0)
                .flex()
                .gap(px(10.0))
                .px(px(8.0))
                .py(px(6.0))
                .rounded(theme::RADIUS_CONTROL)
                .cursor_pointer()
                .hover(|style| style.bg(theme::HOVER))
                .focus_visible(ring)
                .on_click(cx.listener(move |this, _, window, cx| {
                    let empty = this.answer.words.clone();
                    empty.update(cx, |words, cx| words.set_value("", window, cx));
                    this.answer.chosen = Some(index);
                    cx.notify();
                }))
                .child(radio(is_chosen))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_w_0()
                        .child(words(name.clone(), theme::BODY, theme::TEXT).whitespace_normal())
                        .children((!detail.is_empty()).then(|| {
                            words(detail.clone(), theme::SMALL, theme::TEXT_3).whitespace_normal()
                        })),
                )
                .child(words((index + 1).to_string(), theme::SMALL, theme::TEXT_3).figures())
        });
        let rows: Vec<_> = rows.collect();
        let own = can_write.then(|| TextField::new("Something else", &self.answer.words));
        div()
            .flex()
            .flex_col()
            .gap(px(8.0))
            .child(
                div()
                    .id("answers")
                    .role(Role::RadioGroup)
                    .aria_label("Answers")
                    .mx(px(-8.0))
                    .flex()
                    .flex_col()
                    .children(rows),
            )
            .children(own)
            .into_any_element()
    }

    fn request_buttons(&self, request: &Arc<Request>, cx: &mut Context<Self>) -> AnyElement {
        let mut left = None;
        let small = |button: Button| button.size(theme::SMALL);
        let no = |name: &'static str| {
            let button = small(Button::secondary("no", name)).key("⌘⌫").filled();
            self.reply_button(button, request, Reply::No)
        };
        let yes = |name: String| {
            let button = small(Button::primary("yes", name)).key("⌘↩");
            self.reply_button(button, request, Reply::Yes)
        };
        let right = match &request.kind {
            RequestKind::Permission { can_always, .. } => {
                left = can_always.then(|| {
                    let always = small(Button::quiet("always", "Always for this session"))
                        .colour(theme::TEXT_2);
                    self.reply_button(always, request, Reply::Always)
                });
                [no("Deny"), yes("Allow once".to_string())]
            }
            RequestKind::Spend { .. } => [no("Don't"), yes("Allow".to_string())],
            RequestKind::Start { verb, .. } => [no("Don't"), yes(verb.clone())],
            RequestKind::Storyboard => {
                let composer = self.composer.clone();
                let edit = small(Button::secondary("edit-plan", "Change it"))
                    .filled()
                    .on_press(move |_, window, cx| {
                        composer.update(cx, |composer, cx| {
                            composer.start("Change the storyboard: ", window, cx);
                        });
                    });
                [edit, yes("Approve".to_string())]
            }
            RequestKind::Question { .. } => {
                let skip = small(Button::secondary("skip", "Skip")).key("⌘⌫").filled();
                let ready = self.answer.reply(request, cx);
                let missing = ready.is_none().then_some("Choose or write an answer first");
                let send = small(Button::primary("yes", "Send"))
                    .key("⌘↩")
                    .disabled(missing);
                [
                    self.reply_button(skip, request, Reply::Skip),
                    self.reply_button(send, request, ready.unwrap_or(Reply::Skip)),
                ]
            }
        };
        div()
            .flex()
            .items_center()
            .gap(px(8.0))
            .child(div().flex_1().ml(px(-8.0)).children(left))
            .children(right)
            .into_any_element()
    }
}

fn note(text: String) -> AnyElement {
    words(text, theme::SMALL, theme::TEXT_2)
        .whitespace_normal()
        .into_any_element()
}

fn radio(is_on: bool) -> impl IntoElement {
    div()
        .size(px(14.0))
        .mt(px(2.0))
        .flex_none()
        .rounded_full()
        .map(|it| match is_on {
            true => it.border_4().border_color(theme::ACCENT).bg(theme::WHITE),
            false => it.border_1().border_color(theme::CONTROL_OUTLINE),
        })
}

fn corner(left: Option<Duration>, rest: usize) -> Option<AnyElement> {
    let seconds = left.map(|left| left.as_secs()).filter(|left| *left < CLOSE);
    let text = match (seconds, rest) {
        (Some(seconds), _) => format!("{seconds} s"),
        (None, 0) => return None,
        (None, rest) => format!("{rest} more"),
    };
    let text = words(text, theme::SMALL, theme::TEXT_3).figures();
    Some(text.mt(px(1.0)).into_any_element())
}

fn line_of_time(left: Duration) -> impl IntoElement {
    let part = left.as_secs_f32() / LIMIT.as_secs_f32();
    div()
        .absolute()
        .top_0()
        .left(theme::RADIUS_SHEET)
        .right(theme::RADIUS_SHEET)
        .h(px(2.0))
        .child(
            div()
                .h_full()
                .w(relative(part.clamp(0.0, 1.0)))
                .bg(theme::CONTROL_OUTLINE),
        )
}
