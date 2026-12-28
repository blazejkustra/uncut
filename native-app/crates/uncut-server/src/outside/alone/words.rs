//! What an agent reads that works without Uncut's window.

use std::path::Path;

use uncut_protocol::Refusal;

use crate::Asks;

const INSTRUCTIONS: &str = include_str!("instructions.txt");

pub(super) const CLOSING: &str = "Uncut is closing.";
pub(super) const NO_PROJECT: &str = "No project is open. Call project_open with a .uncut project or a folder of footage, then try again. To have you work on what is open in Uncut, the user turns on \"Let agents outside Uncut work on the open project\" in Uncut's Settings, Agent, Outside agents.";
pub(super) const AT_WORK: &str =
    "Something still runs in the project that is open now. Try again when it has finished.";

pub(super) const LOST: &str = "The connection to Uncut was lost before it answered, so the call may or may not have been done. Read the project before you try again.";

/// The app has the project and lets no outside agent in.
pub(super) fn door_is_shut(project: &Path) -> String {
    format!(
        "{} is open in Uncut, and Uncut doesn't let agents work in it. The user turns on \"Let agents outside Uncut work on the open project\" in Uncut's Settings, Agent, Outside agents, or closes the project there. Tell them, then try again: this server needs no restart.",
        project.display()
    )
}

/// Another project is in front in the app than the one that the agent read, if it read any.
pub(super) fn not_read(in_front: &Path, known: Option<&Path>) -> String {
    let stay = known.map(|known| {
        format!(
            " To stay with the one you read, call project_open with {}.",
            known.display()
        )
    });
    format!(
        "Nothing was done: the user works on {} in Uncut now, and you haven't read it. Call project_read to go on with it.{}",
        in_front.display(),
        stay.unwrap_or_default()
    )
}

pub(super) fn no_answer(project: &Path) -> String {
    format!(
        "{} is open in another program, and Uncut didn't answer for it. The user closes the project there, or turns \"Let agents outside Uncut work on the open project\" in Uncut's Settings, Agent, off and on again. Then try again: this server needs no restart.",
        project.display()
    )
}

/// With what the user allowed beforehand.
pub(super) fn instructions(allowed: &[Asks]) -> String {
    let flags: Vec<_> = allowed.iter().filter_map(|asks| asks.flag()).collect();
    let allowed = match flags.as_slice() {
        [] => "The user has allowed none of them.".to_string(),
        flags => format!("The user has allowed: {}.", flags.join(", ")),
    };
    INSTRUCTIONS.trim().replace("{allowed}", &allowed)
}

pub(super) fn not_opened(folder: &Path, refusal: &Refusal) -> String {
    let why = refusal.message.trim_end_matches('.');
    format!("{} can't be opened: {why}.", folder.display())
}

pub(super) fn no_folder(path: &Path) -> String {
    let shown = path.display();
    if !path.is_absolute() {
        return format!(
            "\"{shown}\" isn't a whole path. Pass the absolute path of a .uncut project or a folder of footage."
        );
    }
    format!(
        "There is nothing at {shown}. Pass the absolute path of a .uncut project or a folder of footage."
    )
}

pub(super) fn fixed(project: &Path) -> String {
    format!(
        "This MCP server works on {} alone: it was started with --project. To work on another project, the user changes or removes --project in its command.",
        project.display()
    )
}
