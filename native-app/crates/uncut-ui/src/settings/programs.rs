//! A program that Uncut works with: whether it is here, and one press to get it.

use gpui::{
    AnyElement, App, ClipboardItem, InteractiveElement as _, IntoElement, ParentElement as _, Role,
    SharedString, StatefulInteractiveElement as _, Styled as _, div, px,
};

use super::rows::{Group, Row, free};
use crate::assets::Icon;
use crate::parts::{Button, icon, words};
use crate::setup::{Program, ProgramKind, ProgramState, SetupOrder, SetupState, machine, order};
use crate::theme;

fn state_of(program: &Program) -> (String, gpui::Rgba) {
    match &program.state {
        ProgramState::Ready(how) => (how.clone(), theme::TEXT_2),
        ProgramState::SignedOut => ("Not signed in".to_string(), theme::WARNING),
        ProgramState::Missing => ("Not on this Mac".to_string(), theme::TEXT_2),
        ProgramState::Checking => ("Looking for it".to_string(), theme::TEXT_3),
        ProgramState::Unsure(why) => (why.clone(), theme::WARNING),
    }
}

fn controls(program: &Program) -> AnyElement {
    let (id, name) = (program.id, program.name);
    let named = |what: &str| SharedString::from(format!("{id} {what}"));
    let run = |label: &'static str, aloud: String| {
        Button::secondary(named("run"), label)
            .named(aloud)
            .on_press(move |_, _, cx| order(SetupOrder::RunInTerminal(id), cx))
    };
    let line = div().flex_none().flex().items_center().gap(px(4.0));
    let page = program.page;
    match program.state {
        ProgramState::Ready(_) => line.child(icon(Icon::Check, 16.0, theme::OK)),
        ProgramState::SignedOut => line.child(run("Sign in", format!("Sign in to {name}"))),
        ProgramState::Missing => line
            .child(
                Button::quiet(named("page"), "Website")
                    .named(format!("Website of {name}"))
                    .colour(theme::TEXT_2)
                    .on_press(move |_, _, cx| cx.open_url(page)),
            )
            .child(run("Install", format!("Install {name}"))),
        ProgramState::Checking | ProgramState::Unsure(_) => line,
    }
    .into_any_element()
}

/// A command for a terminal, to copy.
pub fn to_run(program: &str, command: impl Into<SharedString>) -> AnyElement {
    let command = command.into();
    let copied = command.to_string();
    let copy = Button::icon(
        SharedString::from(format!("copy {command}")),
        Icon::Copy,
        "Copy the command",
    )
    .named(format!("Copy the command for {program}"))
    .icon_size(14.0)
    .on_press(move |_, _, cx| {
        cx.write_to_clipboard(ClipboardItem::new_string(copied.clone()));
    });
    let code = words(command.clone(), theme::SMALL, theme::TEXT)
        .id(command.clone())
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

/// `is_needed` shows the command that the button runs.
fn program_row(program: &Program, is_needed: bool) -> Row {
    let (state, ink) = state_of(program);
    let state = words(state.clone(), theme::SMALL, ink)
        .id(SharedString::from(format!("{} state", program.id)))
        .role(Role::Status)
        .aria_label(format!("{}, {state}", program.name))
        .whitespace_normal();
    let is_ready = matches!(program.state, ProgramState::Ready(_));
    let about = match program.is_in_terminal {
        true => "Follow it in Terminal. Uncut sees when it is done.",
        false => program.about,
    };
    let about = (!is_ready).then(|| {
        words(about, theme::SMALL, theme::TEXT_3)
            .id(SharedString::from(format!("{} about", program.id)))
            .role(Role::Note)
            .aria_label(about)
            .whitespace_normal()
    });
    let text = div()
        .flex_1()
        .min_w_0()
        .child(words(program.name, theme::BODY, theme::TEXT))
        .child(state)
        .children(about);
    let view = div()
        .flex()
        .items_center()
        .gap(px(16.0))
        .py(px(7.0))
        .child(text)
        .child(controls(program));
    let line = free(program.name, program.about, view.into_any_element());
    match program.command().filter(|_| is_needed) {
        Some(command) => line.under(to_run(program.name, command)),
        None => line,
    }
}

/// Those of some kinds. One agent is enough, so the others say less once it is ready.
pub fn rows_of(state: &SetupState, kinds: &[ProgramKind]) -> Vec<Row> {
    let has_agent = state
        .programs
        .iter()
        .any(|it| it.kind == ProgramKind::Agent && matches!(it.state, ProgramState::Ready(_)));
    let shown = state.programs.iter().filter(|it| kinds.contains(&it.kind));
    shown
        .map(|it| {
            let is_spare = it.kind == ProgramKind::Agent && has_agent;
            program_row(it, !is_spare || it.state == ProgramState::SignedOut)
        })
        .collect()
}

pub fn check_again() -> Row {
    let again = Button::quiet("check-again", "Check again")
        .on_press(|_, _, cx| order(SetupOrder::CheckPrograms, cx));
    let again = div().ml(px(-8.0)).flex().child(again);
    free("Check again", "programs", again.into_any_element())
}

pub fn agents(cx: &App) -> Group {
    let mut rows = rows_of(machine(cx).read(cx).state(), &[ProgramKind::Agent]);
    rows.push(check_again());
    Group::new("Agents", rows).note("One is enough. It works with the sign-in it has.")
}

pub fn tools(cx: &App) -> Group {
    let kinds = [ProgramKind::Tool, ProgramKind::Extra];
    Group::new("Tools", rows_of(machine(cx).read(cx).state(), &kinds))
}

/// The programs with what is missing of them.
pub fn programs(cx: &App) -> Group {
    let kinds = [ProgramKind::Agent, ProgramKind::Tool];
    let mut rows = rows_of(machine(cx).read(cx).state(), &kinds);
    rows.push(check_again());
    Group::new("Programs", rows)
        .note("Claude Code or Codex does the work, with the sign-in it has.")
}
