//! Commands that give Uncut's tools to an agent in a terminal, also while Uncut is closed.

use std::path::Path;

use gpui::{
    ClipboardItem, IntoElement as _, ParentElement as _, SharedString, Styled as _, div, px,
};

use super::agent::command_box;
use super::rows::{Row, free};
use crate::parts::{Button, words};
use crate::theme;

const NAME: &str = "Work with Uncut closed";
const HOW: &str = "Run one of these in a terminal. A project that is open in Uncut is still worked \
                   on here, with the switch above on.";
const REFUSED: &str = "Without a window, exports, large edits, paid generation and screen recording \
                       are refused. To allow a kind, add for example --allow export,edit at the end.";

pub(super) fn commands() -> Row {
    let program = std::env::current_exe().unwrap_or_default();
    let claude = format!("claude mcp add --scope user uncut -- {}", run(&program));
    let codex = format!("codex mcp add uncut -- {}", run(&program));
    let view = div()
        .py(px(6.0))
        .flex()
        .flex_col()
        .gap(px(8.0))
        .child(words(NAME, theme::BODY, theme::TEXT))
        .child(words(HOW, theme::SMALL, theme::TEXT_2).whitespace_normal())
        .child(command("Claude Code", claude))
        .child(command("Codex", codex))
        .child(words(REFUSED, theme::SMALL, theme::TEXT_2).whitespace_normal());
    let found_by = "mcp terminal claude codex allow export headless";
    free(NAME, found_by, view.into_any_element())
}

fn command(client: &'static str, text: String) -> impl gpui::IntoElement {
    let whole = text.clone();
    let copy = Button::secondary(SharedString::from(format!("copy {client}")), "Copy")
        .named(format!("Copy the command for {client}"))
        .on_press(move |_, window, cx| {
            cx.write_to_clipboard(ClipboardItem::new_string(whole.clone()));
            window.refresh();
        });
    div()
        .flex()
        .flex_col()
        .items_start()
        .gap(px(6.0))
        .child(words(client, theme::SMALL, theme::TEXT))
        .child(command_box(client, text.into()).w_full())
        .child(copy)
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
