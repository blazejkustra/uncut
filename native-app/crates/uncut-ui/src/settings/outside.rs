//! Agents of other programs: whether they may work in the open project, and what gives them Uncut's
//! tools.

use std::path::Path;

use gpui::{
    ClipboardItem, Context, InteractiveElement as _, IntoElement as _, ParentElement as _, Role,
    SharedString, StatefulInteractiveElement as _, Styled as _, div, px,
};

use super::Settings;
use super::rows::{Group, Row, free, row};
use crate::parts::{Button, Look as _, Segments, Switch, words};
use crate::setup::{OutsideAgents, SetupOrder, order};
use crate::theme;

struct Client {
    name: &'static str,
    /// Where the text goes.
    how: &'static str,
    text: fn(&Path) -> String,
}

const CLIENTS: [Client; 4] = [
    Client {
        name: "Claude Code",
        how: "Run this in a terminal. If it says that uncut already exists, run claude mcp remove \
              --scope user uncut first.",
        text: |program| format!("claude mcp add --scope user uncut -- {}", run(program)),
    },
    Client {
        name: "Codex",
        how: "Run this in a terminal.",
        text: |program| format!("codex mcp add uncut -- {}", run(program)),
    },
    Client {
        name: "Claude Desktop",
        how: "Add this in Settings, Developer, Edit Config, then restart Claude.",
        text: in_json,
    },
    Client {
        name: "Cursor",
        how: "Add this to ~/.cursor/mcp.json.",
        text: in_json,
    },
];

const CLOSED: &str = "This works with Uncut closed too. Exports, large edits, paid generation and \
                      screen recording need your yes in the command then: add for example \
                      --allow export,edit after mcp.";

impl Settings {
    pub(super) fn outside(&self, outside: &OutsideAgents, cx: &Context<Self>) -> Group {
        let name = "Let agents outside Uncut work on the open project";
        let lets_in = Switch::new("let-in", name, outside.are_let_in, |on, _, cx| {
            order(SetupOrder::LetIn(on), cx);
        });
        let about = "From this Mac alone. Large changes still wait for your yes in the chat.";
        let rows = vec![row(name, about, lets_in), self.command(cx)];
        Group::new("Outside agents", rows)
    }

    fn command(&self, cx: &Context<Self>) -> Row {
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
        let program = std::env::current_exe().unwrap_or_default();
        let text = SharedString::from((client.text)(&program));
        let whole = text.to_string();
        let copy = Button::secondary("copy-setup", "Copy").on_press(move |_, window, cx| {
            cx.write_to_clipboard(ClipboardItem::new_string(whole.clone()));
            window.refresh();
        });
        let code = words(text.clone(), theme::SMALL, theme::TEXT)
            .id("setup-text")
            .role(Role::Label)
            .aria_label(text)
            .code()
            .w_full()
            .whitespace_normal()
            .p(px(10.0))
            .rounded(theme::RADIUS_CONTROL)
            .bg(theme::LANE);
        let small = |text| words(text, theme::SMALL, theme::TEXT_2).whitespace_normal();
        let view = div()
            .pt(px(6.0))
            .flex()
            .flex_col()
            .items_start()
            .gap(px(8.0))
            .child(clients)
            .child(small(client.how))
            .child(code)
            .child(copy)
            .child(small(CLOSED));
        let found_by = "mcp terminal claude codex cursor allow export headless closed";
        free("Program", found_by, view.into_any_element())
    }
}

fn in_json(program: &Path) -> String {
    let servers = serde_json::json!({ "mcpServers": { "uncut": {
        "command": program.display().to_string(), "args": ["mcp"],
    } } });
    serde_json::to_string_pretty(&servers).unwrap_or_default()
}

fn run(program: &Path) -> String {
    format!("{} mcp", quoted(&program.display().to_string()))
}

/// As a shell reads it back.
fn quoted(path: &str) -> String {
    let is_plain = |letter: char| letter.is_ascii_alphanumeric() || "-_./".contains(letter);
    match path.chars().all(is_plain) {
        true => path.to_string(),
        false => format!("'{}'", path.replace('\'', r"'\''")),
    }
}

#[cfg(test)]
mod tests {
    use std::process::Command;

    use super::*;

    #[test]
    fn a_shell_reads_the_path_of_the_program_back_whole() {
        for path in [
            "/Applications/Uncut.app/uncut",
            "/My Apps/it's $HOME `x`/uncut",
        ] {
            let command = format!("printf '%s|' {}", run(Path::new(path)));
            let read = Command::new("sh").args(["-c", &command]).output().unwrap();
            assert_eq!(
                String::from_utf8_lossy(&read.stdout),
                format!("{path}|mcp|")
            );
        }
    }
}
