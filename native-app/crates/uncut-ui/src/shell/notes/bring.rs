//! Review notes from the file or the text that a review page gives, and what the agent is asked
//! about them.

use std::fs;

use gpui::{App, PathPromptOptions, Window};
use uncut_core::review::{FILE_MAX, FORMAT, Import, import_notes, read_notes};

use crate::agent::Chip;
use crate::desk::{Models, Section};
use crate::menus::{Ask, ask_panel, open_library};
use crate::number::clock;
use crate::session::Session;
use crate::shell::chat::{moment_chip, place_of};

const NO_PROJECT: &str = "Open the project that these notes are for first.";
const UNREADABLE: &str = "That file couldn't be read.";
const NO_AGENT: &str = "No agent is ready yet. Set one up in the chat.";
const ALL_NOTES: &str = "Address the open review notes.";

fn say(text: impl Into<gpui::SharedString>, models: &Models, window: &mut Window, cx: &mut App) {
    let text = text.into();
    models
        .session
        .update(cx, |_, cx| Session::say(text, window, cx));
}

fn told(import: &Import) -> String {
    let added = match (import.added, import.already) {
        (0, _) => "These notes are here already.".to_owned(),
        (1, 0) => "1 review note imported.".to_owned(),
        (added, 0) => format!("{added} review notes imported."),
        (added, already) => format!("{added} new review notes imported, {already} were here."),
    };
    let warnings = import.warnings.iter().map(String::as_str);
    let lines: Vec<&str> = std::iter::once(added.as_str()).chain(warnings).collect();
    lines.join(" ")
}

fn import_text(text: &str, models: &Models, window: &mut Window, cx: &mut App) {
    let Some(board) = models.session.read(cx).kept_board() else {
        return say(NO_PROJECT, models, window, cx);
    };
    let import = read_notes(text).and_then(|handed| import_notes(&board.project, &handed));
    let import = match import {
        Ok(import) => import,
        Err(why) => return say(why, models, window, cx),
    };
    let words = told(&import);
    if let Some(plan) = import.plan {
        models.session.update(cx, |session, cx| {
            session.edit(Ok(plan.into()), window, cx);
        });
    }
    open_library(Section::Notes, models, window, cx);
    say(words, models, window, cx);
}

/// The text of a JSON file with review notes in it.
fn notes_in(path: &str) -> Option<String> {
    let is_json = path.to_ascii_lowercase().ends_with(".json");
    let size = fs::metadata(path).ok().filter(|_| is_json)?.len();
    let text = (size <= FILE_MAX as u64).then(|| fs::read_to_string(path).ok())??;
    text.contains(FORMAT).then_some(text)
}

/// Imports the review notes among files, and whether nothing else is left of them.
pub fn take_notes(
    paths: &mut Vec<String>,
    models: &Models,
    window: &mut Window,
    cx: &mut App,
) -> bool {
    let texts: Vec<String> = paths.iter().filter_map(|path| notes_in(path)).collect();
    if texts.is_empty() {
        return false;
    }
    paths.retain(|path| notes_in(path).is_none());
    for text in texts {
        import_text(&text, models, window, cx);
    }
    paths.is_empty()
}

/// Imports the notes that were copied from a review page. False when the clipboard has none.
pub fn paste_notes(models: &Models, window: &mut Window, cx: &mut App) -> bool {
    let text = cx.read_from_clipboard().and_then(|it| it.text());
    let Some(text) = text.filter(|text| text.contains(FORMAT)) else {
        return false;
    };
    import_text(&text, models, window, cx);
    true
}

pub fn choose_notes(models: &Models, window: &mut Window, cx: &mut App) {
    let chosen = cx.prompt_for_paths(PathPromptOptions {
        files: true,
        directories: false,
        multiple: false,
        prompt: Some("Import".into()),
    });
    let models = models.clone();
    window
        .spawn(cx, async move |cx| {
            let Ok(Ok(Some(paths))) = chosen.await else {
                return;
            };
            let Some(path) = paths.first() else {
                return;
            };
            let text = fs::read_to_string(path);
            cx.update(|window, cx| match text {
                Ok(text) => import_text(&text, &models, window, cx),
                Err(_) => say(UNREADABLE, &models, window, cx),
            })
            .ok();
        })
        .detach();
}

/// Sends the agent a message about one note, or about all that are open. The notes themselves go
/// along with every message, marked as other people's words.
pub fn ask_about_note(note: Option<&str>, models: &Models, window: &mut Window, cx: &mut App) {
    let board = models.session.read(cx).kept_board();
    let found = board.as_ref().and_then(|board| {
        let mut notes = board.project.review_notes.iter().flatten();
        notes.find(|it| Some(it.id.as_str()) == note)
    });
    let (text, chips): (String, Vec<Chip>) = match (found, &board) {
        (Some(note), Some(board)) => (
            format!(
                "Address the review note at {}.",
                clock(note.frame / board.fps)
            ),
            vec![moment_chip(note.frame, board.fps)],
        ),
        _ => (ALL_NOTES.to_owned(), Vec::new()),
    };
    let place = place_of(models, cx);
    let is_sent = models
        .talk
        .update(cx, |talk, cx| talk.send_with(&text, chips, place, cx));
    ask_panel(Ask::WriteMessage, models, cx);
    if !is_sent {
        say(NO_AGENT, models, window, cx);
    }
}
