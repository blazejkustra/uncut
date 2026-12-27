//! What waits for an answer, directly above the composer: requests, a waiting message and what
//! stops the agent.

use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, App, Context, Entity, InteractiveElement as _, IntoElement, ParentElement as _,
    Pixels, Role, ScrollHandle, SharedString, StatefulInteractiveElement as _, Styled as _, Window,
    div, px,
};
use gpui_kit::component::input::InputState;

use super::super::brand::trust;
use super::Chat;
use super::models::models_menu;
use crate::agent::{
    BrandChange, Help, Order, Queued, Reply, Request, RequestKind, Trouble, TurnStatus,
};
use crate::assets::Icon;
use crate::number::clock;
use crate::parts::{
    Button, Look as _, TextField, bottom_fade, icon, readable, ring, sentence, words,
};
use crate::settings::{Page, open_settings};
use crate::setup::{ProgramState, machine};
use crate::theme::{self, Type};

const LINES: usize = 4;
const LIST: f32 = 150.0;
/// The part of the window's height that what a request asks for may take.
const MOST: f32 = 0.4;
const ALWAYS: &str = "Always for this session";
/// In a narrower window the chat has no room for all of that beside the two other answers.
const NARROW: f32 = 1200.0;
/// In a window lower than this the chat closes its gaps.
const TIGHT: f32 = 700.0;

/// The answer being put together for the question on top.
pub struct Draft {
    request: Option<String>,
    chosen: Vec<usize>,
    words: Entity<InputState>,
    scroll: ScrollHandle,
}

impl Draft {
    pub fn new(words: Entity<InputState>) -> Self {
        Self {
            request: None,
            chosen: Vec::new(),
            words,
            scroll: ScrollHandle::new(),
        }
    }

    /// Starts empty for another request.
    pub fn switch(&mut self, top: Option<&Request>, window: &mut Window, cx: &mut App) {
        let hint = match top.map(|request| &request.kind) {
            Some(RequestKind::Storyboard) => "What should be different",
            _ => "Something else",
        };
        let top = top.map(|request| request.id.clone());
        if top != self.request {
            self.request = top;
            self.chosen.clear();
            self.scroll = ScrollHandle::new();
            self.words.update(cx, |words, cx| {
                words.set_placeholder(hint, window, cx);
                words.set_value("", window, cx);
            });
        }
    }

    /// The words when some are written, else the choice.
    pub fn reply(&self, request: &Request, cx: &App) -> Option<Reply> {
        match &request.kind {
            RequestKind::Question { .. } => {}
            RequestKind::Start {
                cannot: Some(_), ..
            } => return None,
            _ => return Some(Reply::Yes),
        }
        let text = self.words.read(cx).value();
        match text.trim() {
            "" if self.chosen.is_empty() => None,
            "" => Some(Reply::Choices(self.chosen.clone())),
            text => Some(Reply::Text(text.to_string())),
        }
    }

    pub fn choose(&mut self, request: &Request, number: usize, cx: &mut Context<Chat>) -> bool {
        let RequestKind::Question {
            options,
            can_choose_many,
            ..
        } = &request.kind
        else {
            return false;
        };
        if number >= options.len() {
            return false;
        }
        self.pick(number, *can_choose_many);
        cx.notify();
        true
    }

    fn pick(&mut self, number: usize, can_choose_many: bool) {
        if !can_choose_many {
            self.chosen = vec![number];
        } else if self.chosen.contains(&number) {
            self.chosen.retain(|it| *it != number);
        } else {
            self.chosen.push(number);
            self.chosen.sort_unstable();
        }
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
        let queued = agent.queued.as_ref().map(|queued| self.queued(queued));
        let trouble = agent.trouble.clone().or_else(|| self.lack(cx));
        let trouble = trouble.map(|trouble| self.trouble("trouble", &trouble, true));
        let refused = self.refused(cx);
        let first = self.first(cx);
        let older = agent.newest_chat().filter(|_| agent.shows_older_chat());
        let older = older.map(|newest| self.older_chat(&agent.id, &newest.id));
        let cold = self.cold(cx);
        let kits = self.models.kits.read(cx);
        let skills = kits.asks_for_skills().then(|| trust::strip(&self.models, cx));
        let skills = skills.flatten().map(|strip| strip.into_any_element());
        let rows = [older, cold, trouble, refused, skills, first, queued];
        let rows = rows.into_iter().flatten();
        let rows: Vec<_> = rows.map(|row| div().flex_none().child(row)).collect();
        if rows.is_empty() && request.is_none() {
            return None;
        }
        let dock = div()
            .flex()
            .min_h_0()
            .flex_col()
            .gap(px(8.0))
            .px(px(12.0))
            .pt(px(8.0))
            .children(rows)
            .children(request);
        Some(dock.into_any_element())
    }

    /// A sentence and the one thing that helps.
    pub(super) fn trouble(
        &self,
        id: &'static str,
        trouble: &Trouble,
        offers_help: bool,
    ) -> AnyElement {
        let line = readable("line", trouble.text.clone(), theme::BODY, theme::TEXT_2);
        let help = trouble.help.filter(|_| offers_help);
        div()
            .id(id)
            .role(Role::Alert)
            .aria_label(trouble.text.clone())
            .flex()
            .gap(px(8.0))
            .px(px(if id == "trouble" { 4.0 } else { 0.0 }))
            .child(
                div()
                    .pt(px(3.0))
                    .child(icon(Icon::Warning, 14.0, theme::WARNING)),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(line)
                    .children(help.map(|help| div().flex().ml(px(-8.0)).child(self.help(help)))),
            )
            .into_any_element()
    }

    /// What the chosen model needs that isn't here. Said before anything is sent.
    fn lack(&self, cx: &mut Context<Self>) -> Option<Trouble> {
        let just_failed = self.turns.last().map(|turn| &turn.status);
        if matches!(just_failed, Some(TurnStatus::Failed(_))) {
            return None;
        }
        let provider = self.models.talk.read(cx).model()?.provider;
        let setup = machine(cx).read(cx).state().clone();
        let program = setup
            .programs
            .iter()
            .find(|it| it.id == provider.program())?;
        let name = program.name;
        match program.state {
            ProgramState::Missing => Some(Trouble::new(
                format!("{name} isn't on this Mac yet."),
                Some(Help::SetUp),
            )),
            ProgramState::SignedOut => Some(Trouble::new(
                format!("{name} is signed out."),
                Some(Help::SignIn),
            )),
            _ => None,
        }
    }

    fn refused(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let why = self.named(self.models.talk.read(cx).refused()?, cx);
        let talk = self.models.talk.clone();
        let close = Button::icon("forget-refusal", Icon::Close, "Close")
            .icon_size(12.0)
            .height(theme::DENSE)
            .on_press(move |_, _, cx| talk.update(cx, |talk, cx| talk.forget_refusal(cx)));
        let row = div()
            .flex()
            .child(div().flex_1().min_w_0().child(self.trouble(
                "trouble",
                &Trouble::new(why, None),
                false,
            )))
            .child(close);
        Some(row.into_any_element())
    }

    fn older_chat(&self, agent: &str, newest: &str) -> AnyElement {
        let (talk, order) = (
            self.models.talk.clone(),
            Order::ShowChat {
                agent: agent.to_string(),
                chat: newest.to_string(),
            },
        );
        let back = Button::quiet("newest-chat", "Newest chat")
            .size(theme::SMALL)
            .height(theme::DENSE)
            .on_press(move |_, _, cx| talk.read(cx).order(order.clone()));
        let text = "This is an earlier chat. A message goes to the newest one.";
        div()
            .id("older-chat")
            .role(Role::Note)
            .aria_label(text)
            .flex()
            .gap(px(8.0))
            .px(px(4.0))
            .child(
                words(text, theme::SMALL, theme::TEXT_3)
                    .whitespace_normal()
                    .flex_1()
                    .min_w_0(),
            )
            .child(back)
            .into_any_element()
    }

    fn help(&self, help: Help) -> Button {
        let models = self.models.clone();
        match help {
            Help::SwitchModel => Button::quiet("switch-model", "Switch model")
                .on_press(move |press, window, cx| models_menu(&models, press, window, cx)),
            Help::SignIn => Button::quiet("sign-in", "Sign in")
                .on_press(|_, _, cx| open_settings(Page::Agent, cx)),
            Help::SetUp => Button::quiet("set-up", "Set up")
                .on_press(|_, _, cx| open_settings(Page::Agent, cx)),
            Help::TryAgain => {
                let composer = self.composer.clone();
                Button::quiet("try-again", "Try again").on_press(move |_, _, cx| {
                    let place = composer.read(cx).place(cx);
                    let talk = models.talk.clone();
                    talk.update(cx, |talk, cx| talk.send_again(place, cx));
                })
            }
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

    /// The words a project began with, while its footage is read.
    fn first(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let text = self.models.talk.read(cx).first()?.clone();
        let (now, talk) = (self.models.talk.clone(), self.models.talk.clone());
        let composer = self.composer.clone();
        let edit = Button::icon("edit-first", Icon::Compose, "Edit the waiting message")
            .icon_size(14.0)
            .height(theme::DENSE)
            .on_press(move |_, window, cx| {
                let text = talk.update(cx, |talk, cx| talk.take_first(cx));
                composer.update(cx, |composer, cx| {
                    composer.restore(&text.unwrap_or_default(), &[], window, cx);
                });
            });
        let now = Button::quiet("send-first", "Send now")
            .size(theme::SMALL)
            .height(theme::DENSE)
            .on_press(move |_, _, cx| now.update(cx, |talk, cx| talk.send_first(cx)));
        let line = waiting_line(&text).child(now).child(edit);
        let why = "Goes to the agent when the footage is read.";
        Some(waiting(&text, line, Some(why.to_string())))
    }

    /// The message that goes out at the end of the turn.
    fn queued(&self, queued: &Queued) -> AnyElement {
        let text = &queued.text;
        let (composer, own) = (self.composer.clone(), queued.clone());
        let (talk, sent) = (self.models.talk.clone(), self.models.talk.clone());
        let small = |button: Button| button.size(theme::SMALL).height(theme::DENSE);
        let edit = small(Button::icon(
            "edit-queued",
            Icon::Compose,
            "Edit the waiting message",
        ))
        .icon_size(14.0)
        .on_press(move |_, window, cx| {
            composer.update(cx, |composer, cx| {
                composer.restore(&own.text, &own.chips, window, cx);
            });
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
            .on_press(move |_, _, cx| sent.read(cx).send_queued());
        let line = waiting_line(text).child(now).child(edit).child(remove);
        waiting(text, line, queued.problem.clone())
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
        let is_tight = is_tight(window);
        let most = window.viewport_size().height * MOST;
        let head = div()
            .flex()
            .flex_none()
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
            RequestKind::Spend { .. } if request.text.contains('$') => {
                note("The service bills your own account for it.".to_string())
            }
            RequestKind::Spend { dollars } => note(match *dollars < 0.01 {
                true => "Under $0.01 on your own key".to_string(),
                false => format!("About ${dollars:.2} on your own key"),
            }),
            RequestKind::Start { detail, cannot, .. } => {
                note(cannot.clone().unwrap_or(detail.clone()))
            }
            RequestKind::Edit { lines } => self.lines(lines, cx),
            RequestKind::Brand { kit, changes } => brand(kit, changes),
            RequestKind::Question {
                options,
                can_choose_many,
                can_write,
            } => self.question(options, *can_choose_many, *can_write, window, cx),
            RequestKind::Storyboard => self.storyboard(request, cx),
        };
        div()
            .id(SharedString::from(format!("request-{}", request.id)))
            .role(Role::AlertDialog)
            .aria_label(request.text.clone())
            .flex()
            .min_h_0()
            .flex_col()
            .gap(px(if is_tight { 6.0 } else { 10.0 }))
            .p(px(if is_tight { 10.0 } else { 14.0 }))
            .rounded(theme::RADIUS_SHEET)
            .bg(theme::RAISED)
            .border_1()
            .border_color(theme::BORDER_STRONG)
            .child(head)
            .child(self.body(inside, most))
            .child(self.request_buttons(request, window, cx))
            .into_any_element()
    }

    /// What is asked for scrolls where it is long, so the answers under it stay in sight.
    fn body(&self, inside: AnyElement, most: Pixels) -> impl IntoElement + use<> {
        let scroll = &self.answer.scroll;
        div()
            .relative()
            .flex()
            .flex_col()
            .min_h(px(34.0))
            .max_h(most)
            .mx(px(-8.0))
            .child(
                div()
                    .id("asked")
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(scroll)
                    .px(px(8.0))
                    .child(inside),
            )
            .child(bottom_fade(scroll, theme::RAISED))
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
        let code = readable("command", shown, Type(12.0, 17.0), theme::TEXT_2)
            .font_family(theme::MONO)
            .px(px(10.0))
            .py(px(8.0))
            .rounded(theme::RADIUS_ROW)
            .bg(theme::LANE);
        div()
            .flex()
            .flex_col()
            .items_start()
            .gap(px(6.0))
            .child(
                div()
                    .id("target")
                    .role(Role::Note)
                    .aria_label(target.to_string())
                    .w_full()
                    .child(code),
            )
            .children(all)
            .children(why.clone().map(note))
            .into_any_element()
    }

    fn question(
        &self,
        options: &[(String, String)],
        can_choose_many: bool,
        can_write: bool,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let is_written = !self.answer.words.read(cx).value().trim().is_empty();
        let rows = options.iter().enumerate().map(|(index, (name, detail))| {
            let is_chosen = !is_written && self.answer.chosen.contains(&index);
            div()
                .id(("answer", index))
                .role(match can_choose_many {
                    true => Role::CheckBox,
                    false => Role::RadioButton,
                })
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
                    this.answer.pick(index, can_choose_many);
                    cx.notify();
                }))
                .child(mark(is_chosen, can_choose_many))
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
                    .role(match can_choose_many {
                        true => Role::Group,
                        false => Role::RadioGroup,
                    })
                    .aria_label("Answers")
                    .mx(px(-8.0))
                    .flex()
                    .flex_col()
                    .children(rows),
            )
            .children(own)
            .into_any_element()
    }

    fn request_buttons(
        &self,
        request: &Arc<Request>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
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
                    let label = match window.viewport_size().width < px(NARROW) {
                        true => "Always",
                        false => ALWAYS,
                    };
                    let always = small(Button::quiet("always", label))
                        .named(ALWAYS)
                        .colour(theme::TEXT_2);
                    self.reply_button(always, request, Reply::Always)
                });
                [no("Deny"), yes("Allow once".to_string())]
            }
            RequestKind::Spend { .. } => [no("Don't"), yes("Allow".to_string())],
            RequestKind::Start { verb, cannot, .. } => {
                [no("Don't"), yes(verb.clone()).disabled(cannot.clone())]
            }
            RequestKind::Edit { .. } => [no("Don't"), yes("Allow".to_string())],
            RequestKind::Brand { .. } => [no("Keep the kit"), yes("Apply".to_string())],
            RequestKind::Storyboard => {
                let has_words = !self.answer.words.read(cx).value().trim().is_empty();
                let missing = (!has_words).then_some("Say what should be different first");
                let change = small(Button::secondary("no", "Ask for changes"))
                    .key("⌘⌫")
                    .filled()
                    .disabled(missing);
                let approve = small(Button::primary("yes", "Approve")).key("⌘↩");
                let reply = |is_yes| self.storyboard_reply(request, is_yes, cx);
                [
                    self.reply_button(change, request, reply(false)),
                    self.reply_button(approve, request, reply(true)),
                ]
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
            .flex_none()
            .items_center()
            .gap(px(8.0))
            .child(div().flex().flex_1().ml(px(-8.0)).children(left))
            .children(right)
            .into_any_element()
    }
}

impl Chat {
    /// The shots are beside the chat. Here is room for words about them.
    fn storyboard(&self, request: &Request, cx: &mut Context<Self>) -> AnyElement {
        let is_edited = self.models.talk.read(cx).plan_edit(&request.id).is_some();
        let line = match is_edited {
            true => "Your changed shots go along with Approve.",
            false => "It is open beside the chat. You can edit the shots there.",
        };
        div()
            .flex()
            .flex_col()
            .gap(px(8.0))
            .child(note(line.to_string()))
            .child(TextField::new(
                "What should be different",
                &self.answer.words,
            ))
            .into_any_element()
    }

    pub(super) fn storyboard_reply(&self, request: &Request, is_yes: bool, cx: &App) -> Reply {
        let words = self.answer.words.read(cx).value().trim().to_string();
        let edited = self.models.talk.read(cx).plan_edit(&request.id).cloned();
        Reply::Storyboard {
            is_approved: is_yes,
            beats: edited,
            note: (!words.is_empty()).then_some(words),
        }
    }

    /// What a large edit would do, a few lines until it is opened.
    fn lines(&self, lines: &[String], cx: &mut Context<Self>) -> AnyElement {
        let session = self.models.session.read(cx);
        let rows = lines.iter().map(|line| {
            words(session.in_words(line), theme::SMALL, theme::TEXT_2).whitespace_normal()
        });
        let rows: Vec<_> = rows.collect();
        div()
            .id("asked-edits")
            .role(Role::List)
            .aria_label("What would change")
            .flex()
            .flex_col()
            .gap(px(4.0))
            .max_h(px(LIST))
            .overflow_y_scroll()
            .children(rows)
            .into_any_element()
    }
}

fn brand(kit: &str, changes: &[BrandChange]) -> AnyElement {
    let rows = changes.iter().map(|change| {
        div()
            .flex()
            .gap(px(8.0))
            .child(
                words(change.field.clone(), theme::SMALL, theme::TEXT_3)
                    .w(px(84.0))
                    .flex_none(),
            )
            .child(
                words(
                    format!("{} to {}", change.before, change.after),
                    theme::SMALL,
                    theme::TEXT_2,
                )
                .whitespace_normal()
                .flex_1()
                .min_w_0(),
            )
    });
    let rows: Vec<_> = rows.collect();
    div()
        .id("brand-changes")
        .role(Role::List)
        .aria_label(format!("Changes of {kit}"))
        .flex()
        .flex_col()
        .gap(px(4.0))
        .max_h(px(LIST))
        .overflow_y_scroll()
        .children(rows)
        .into_any_element()
}

pub(super) fn is_tight(window: &Window) -> bool {
    window.viewport_size().height < px(TIGHT)
}

fn note(text: String) -> AnyElement {
    sentence(text, theme::SMALL, theme::TEXT_2).into_any_element()
}

/// Round where one can be chosen, square where several can.
fn mark(is_on: bool, is_square: bool) -> impl IntoElement {
    div()
        .size(px(14.0))
        .mt(px(2.0))
        .flex_none()
        .map(|it| match is_square {
            true => it.rounded(px(4.0)),
            false => it.rounded_full(),
        })
        .map(|it| match is_on {
            true => it.border_4().border_color(theme::ACCENT).bg(theme::WHITE),
            false => it.border_1().border_color(theme::CONTROL_OUTLINE),
        })
}

/// How long an answer is waited for, and how many more questions there are.
fn corner(left: Option<Duration>, rest: usize) -> Option<AnyElement> {
    let time = left.map(|left| clock(left.as_secs_f64()));
    let more = (rest > 0).then(|| format!("{rest} more"));
    let shown: Vec<String> = time.clone().into_iter().chain(more.clone()).collect();
    if shown.is_empty() {
        return None;
    }
    let time = time.map(|time| format!("{time} left to answer"));
    let spoken: Vec<String> = time.into_iter().chain(more).collect();
    let text = words(shown.join(", "), theme::SMALL, theme::TEXT_3)
        .figures()
        .mt(px(1.0))
        .id("time-to-answer")
        .role(Role::Timer)
        .aria_label(spoken.join(", "));
    Some(text.into_any_element())
}

fn waiting_line(text: &str) -> gpui::Div {
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    div().flex().items_center().gap(px(2.0)).child(
        words(line, theme::BODY, theme::TEXT_2)
            .flex_1()
            .min_w_0()
            .truncate(),
    )
}

/// A message that hasn't gone out, and why.
fn waiting(text: &str, line: gpui::Div, why: Option<String>) -> AnyElement {
    let why = why.map(|why| {
        words(why.clone(), theme::SMALL, theme::TEXT_3)
            .id("why-it-waits")
            .role(Role::Note)
            .aria_label(why)
            .whitespace_normal()
            .pr(px(8.0))
            .pb(px(4.0))
    });
    div()
        .id("queued")
        .role(Role::Group)
        .aria_label(format!("Waiting message: {text}"))
        .flex()
        .flex_col()
        .pl(px(12.0))
        .pr(px(4.0))
        .py(px(4.0))
        .rounded(theme::RADIUS_ROW)
        .bg(theme::RAISED)
        .child(line)
        .children(why)
        .into_any_element()
}
