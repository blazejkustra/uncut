//! What an agent reads that works without Uncut's window.

use std::path::Path;

use uncut_protocol::Refusal;

use crate::Asks;

const INSTRUCTIONS: &str = include_str!("instructions.txt");

pub(super) const CLOSING: &str = "Uncut is closing.";
pub(super) const NO_PROJECT: &str = "No project is open. Call project_open with a .uncut project or a folder of footage, then try again.";
pub(super) const AT_WORK: &str =
    "Something still runs in the project that is open now. Try again when it has finished.";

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
