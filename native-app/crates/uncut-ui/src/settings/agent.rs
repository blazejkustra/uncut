//! The Agent page: the programs agents run in, the keys of services, and agents from outside.

use gpui::{
    AnyElement, App, AppContext as _, ClipboardItem, Context, Focusable as _,
    InteractiveElement as _, IntoElement, ParentElement as _, Role, SharedString,
    StatefulInteractiveElement as _, Styled as _, Window, div, px,
};
use gpui_kit::component::input::{InputEvent, InputState};

use super::Settings;
use super::plugins::problem_of;
use super::rows::{Group, Row, free, row};
use crate::assets::Icon;
use crate::parts::{Button, Segments, Switch, TextField, icon, words};
use crate::setup::{
    OutsideAgents, Program, ProgramState, Secret, ServiceKey, SetupOrder, machine, order,
};
use crate::theme;

struct Client {
    name: &'static str,
    /// Where the text goes.
    how: &'static str,
    /// None when there is nothing to paste.
    text: Option<fn(&str, &str) -> String>,
}

const CLIENTS: [Client; 4] = [
    Client {
        name: "Claude Code",
        how: "Run this in a terminal.",
        text: Some(|url, token| {
            format!(
                "claude mcp add --transport http --scope user uncut {url} \
                 --header \"Authorization: Bearer {token}\""
            )
        }),
    },
    Client {
        name: "Claude Desktop",
        how: "Add this to mcpServers in Settings, Developer, Edit Config, then restart Claude. It \
              needs Node for npx.",
        text: Some(|url, token| {
            pretty(&serde_json::json!({ "mcpServers": { "uncut": {
                "command": "npx",
                "args": ["-y", "mcp-remote@0.15.2", url, "--header", "Authorization:${UNCUT_AUTH}"],
                "env": { "UNCUT_AUTH": format!("Bearer {token}") },
            } } }))
        }),
    },
    Client {
        name: "Cursor",
        how: "Add this to ~/.cursor/mcp.json.",
        text: Some(|url, token| {
            pretty(&serde_json::json!({ "mcpServers": { "uncut": {
                "url": url, "headers": { "Authorization": format!("Bearer {token}") },
            } } }))
        }),
    },
    Client {
        name: "ChatGPT",
        how: "ChatGPT connects to servers on the internet, and Uncut listens on this Mac alone, so \
              ChatGPT can't reach it.",
        text: None,
    },
];

/// Stands there for the token until it is shown.
const HIDDEN: &str = "••••••••";

fn pretty(value: &serde_json::Value) -> String {
    serde_json::to_string_pretty(value).unwrap_or_default()
}

fn program(program: &Program) -> Row {
    let (words_of, ink) = match &program.state {
        ProgramState::Ready(how) => (how.clone(), theme::OK),
        ProgramState::SignedOut => ("Not signed in".to_string(), theme::WARNING),
        ProgramState::Missing => ("Not on this Mac".to_string(), theme::TEXT_3),
        ProgramState::Checking => ("Looking for it".to_string(), theme::TEXT_3),
        ProgramState::Unsure(why) => (why.clone(), theme::TEXT_3),
    };
    let page = program.page;
    let action = match program.state {
        ProgramState::SignedOut => Some("How to sign in"),
        ProgramState::Missing => Some("How to get it"),
        _ => None,
    };
    let action = action.map(|label| {
        Button::secondary(SharedString::from(format!("{} page", program.id)), label)
            .named(format!("{label}: {}", program.name))
            .on_press(move |_, _, cx| cx.open_url(page))
    });
    let mark = match program.state {
        ProgramState::Ready(_) => Some(icon(Icon::Check, 14.0, ink)),
        _ => None,
    };
    let state = div()
        .id(SharedString::from(format!("{} state", program.id)))
        .role(Role::Status)
        .aria_label(format!("{}, {words_of}", program.name))
        .flex()
        .items_center()
        .gap(px(6.0))
        .children(mark)
        .child(words(words_of, theme::SMALL, theme::TEXT_2));
    let controls = div()
        .flex()
        .items_center()
        .gap(px(12.0))
        .child(state)
        .children(action);
    let line = row(program.name, "", controls);
    match program.command() {
        Some(command) => line.under(to_run(program.name, command)),
        None => line,
    }
}

/// A command for a terminal, to copy.
fn to_run(program: &str, command: &'static str) -> AnyElement {
    let copy = Button::icon(
        SharedString::from(format!("copy {command}")),
        Icon::Copy,
        "Copy the command",
    )
    .named(format!("Copy the command for {program}"))
    .icon_size(14.0)
    .on_press(move |_, _, cx| {
        cx.write_to_clipboard(ClipboardItem::new_string(command.to_string()));
    });
    let code = words(command, theme::SMALL, theme::TEXT)
        .id(command)
        .role(Role::Label)
        .aria_label(format!("Run this in Terminal: {command}"))
        .font_family(theme::MONO)
        .whitespace_normal()
        .flex_1()
        .min_w_0();
    div()
        .flex()
        .items_center()
        .gap(px(8.0))
        .mb(px(6.0))
        .pl(px(10.0))
        .pr(px(4.0))
        .py(px(3.0))
        .rounded(theme::RADIUS_CONTROL)
        .bg(theme::LANE)
        .child(code)
        .child(copy)
        .into_any_element()
}

/// The programs with what is missing of them.
pub fn programs(cx: &App) -> Group {
    let state = machine(cx).read(cx).state().clone();
    let again = Button::quiet("check-again", "Check again")
        .on_press(|_, _, cx| order(SetupOrder::CheckPrograms, cx));
    let mut programs: Vec<Row> = state.programs.iter().map(program).collect();
    programs.push(free(
        "Check again",
        "programs",
        div().ml(px(-8.0)).flex().child(again).into_any_element(),
    ));
    Group::new("Programs", programs)
        .note("Claude Code or Codex does the work, with the sign-in it has.")
}

impl Settings {
    fn type_key(&mut self, service: &'static str, window: &mut Window, cx: &mut Context<Self>) {
        let input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("Paste the key")
                .masked(true)
        });
        cx.subscribe_in(&input, window, |this, _, event: &InputEvent, _, cx| {
            if matches!(event, InputEvent::PressEnter { .. }) {
                this.store_key(cx);
            }
        })
        .detach();
        let field = input.read(cx).focus_handle(cx);
        window.focus(&field, cx);
        self.service = Some((service, input));
        cx.notify();
    }

    fn store_key(&mut self, cx: &mut Context<Self>) {
        let Some((service, input)) = self.service.take() else {
            return;
        };
        let key = input.read(cx).value().trim().to_string();
        if !key.is_empty() {
            let key = Secret(key);
            order(SetupOrder::StoreKey { service, key }, cx);
        }
        cx.notify();
    }

    fn service(&self, key: &ServiceKey, cx: &Context<Self>) -> Row {
        let id = key.id;
        let button = |what: &str, label: &'static str| {
            Button::secondary(SharedString::from(format!("{id} {what}")), label)
                .named(format!("{label} for {}", key.name))
        };
        let typed = self.service.as_ref().filter(|(service, _)| *service == id);
        let controls = match typed {
            Some((_, input)) => {
                let field = TextField::new(format!("Key for {}", key.name), input);
                let save = Button::primary("save-key", "Save")
                    .on_press(cx.listener(|this, _, _, cx| this.store_key(cx)));
                vec![
                    div().w(px(200.0)).child(field).into_any_element(),
                    save.into_any_element(),
                ]
            }
            None => {
                let add = if key.is_stored {
                    "Replace key"
                } else {
                    "Add key"
                };
                let add = button("add", add)
                    .on_press(cx.listener(move |this, _, window, cx| {
                        this.type_key(id, window, cx);
                    }))
                    .into_any_element();
                let forget = key.is_stored.then(|| {
                    button("forget", "Remove key")
                        .on_press(move |_, _, cx| order(SetupOrder::ForgetKey(id), cx))
                        .into_any_element()
                });
                forget.into_iter().chain([add]).collect()
            }
        };
        let place = match (key.is_stored, key.is_only_kept_open) {
            (false, _) => "",
            (true, false) => " Stored in the Keychain.",
            (true, true) => " Kept until Uncut quits.",
        };
        let note = key.note.iter().map(|note| format!(" {note}"));
        let note: String = note.collect();
        let about = format!("{}.{place}{note}", key.gives);
        let controls = div().flex().items_center().gap(px(8.0)).children(controls);
        row(key.name, about, controls)
    }

    fn setup_text(&self, outside: &OutsideAgents, cx: &Context<Self>) -> Row {
        let client = &CLIENTS[self.client];
        let view = cx.entity();
        let names = CLIENTS
            .iter()
            .map(|it| (it.name.into(), SharedString::default()));
        let clients = Segments::new("clients", "Program", names, self.client, {
            move |index, _, cx| {
                view.update(cx, |this, cx| {
                    this.client = index;
                    cx.notify();
                });
            }
        });
        let how = words(client.how, theme::SMALL, theme::TEXT_2).whitespace_normal();
        let text = client.text.map(|text| {
            let token = if self.shows_token {
                outside.token.as_str()
            } else {
                HIDDEN
            };
            let shown = SharedString::from(text(&outside.url, token));
            let whole = text(&outside.url, &outside.token);
            let copy = Button::secondary("copy-setup", "Copy").on_press(move |_, window, cx| {
                cx.write_to_clipboard(ClipboardItem::new_string(whole.clone()));
                window.refresh();
            });
            let label = if self.shows_token {
                "Hide token"
            } else {
                "Show token"
            };
            let shows =
                Button::quiet("show-token", label).on_press(cx.listener(|this, _, _, cx| {
                    this.shows_token = !this.shows_token;
                    cx.notify();
                }));
            let renew = Button::quiet("new-token", "New token")
                .on_press(|_, _, cx| order(SetupOrder::NewToken, cx));
            let code = words(shown.clone(), theme::SMALL, theme::TEXT)
                .id("setup-text")
                .role(Role::Label)
                .aria_label(shown)
                .font_family(theme::MONO)
                .whitespace_normal()
                .p(px(10.0))
                .rounded(theme::RADIUS_CONTROL)
                .bg(theme::LANE);
            let buttons = div()
                .flex()
                .gap(px(4.0))
                .child(copy)
                .child(shows)
                .child(renew);
            div()
                .flex()
                .flex_col()
                .gap(px(8.0))
                .child(code)
                .child(buttons)
        });
        let view = div()
            .pt(px(6.0))
            .flex()
            .flex_col()
            .items_start()
            .gap(px(8.0))
            .child(clients)
            .child(how)
            .children(text.map(|text| text.w_full()))
            .into_any_element();
        free("Program", "mcp token claude cursor chatgpt", view)
    }

    pub(super) fn agent(&self, cx: &Context<Self>) -> Vec<Group> {
        let state = machine(cx).read(cx).state().clone();
        let keys: Vec<Row> = state.keys.iter().map(|key| self.service(key, cx)).collect();
        let mut groups = vec![programs(cx)];
        groups.extend(problem_of(&state));
        if !keys.is_empty() {
            let is_forgotten = state.keys.iter().any(|key| key.is_only_kept_open);
            groups.push(Group::new("Keys", keys).note(match is_forgotten {
                true => "Uncut can't reach the Keychain, so keys are gone when it quits.",
                false => {
                    "Only for what makes sounds and pictures. Each key goes to its service alone."
                }
            }));
        }
        groups.extend(state.outside.as_ref().map(|it| self.outside(it, cx)));
        groups
    }

    fn outside(&self, outside: &OutsideAgents, cx: &Context<Self>) -> Group {
        let name = "Let agents outside Uncut work on the open project";
        let lets_in = Switch::new("let-in", name, outside.are_let_in, |on, _, cx| {
            order(SetupOrder::LetIn(on), cx);
        });
        let about = "Over MCP, from this Mac alone and with the token below. Large changes still \
                     wait for your yes in the chat.";
        let mut rows = vec![row(name, about, lets_in)];
        if outside.are_let_in {
            rows.push(self.setup_text(outside, cx));
        }
        Group::new("Outside agents", rows)
    }
}
