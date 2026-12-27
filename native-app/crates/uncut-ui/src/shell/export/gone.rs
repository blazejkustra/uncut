//! Files that the chosen part of the film needs and that aren't where they were.

use std::sync::Arc;

use uncut_core::few::first_few;
use uncut_core::{Timeline, flatten_sequences};
use uncut_model::Project;
use uncut_protocol::MissingMedia;

use super::choices::Span;
use crate::desk::Models;
use crate::missing::count_words;
use crate::parts::Button;
use crate::shell::missing::open_over;

const MOST_NAMED: usize = 3;

pub fn gone_in(
    project: &Arc<Project>,
    (from, to): Span,
    missing: &[MissingMedia],
) -> Vec<MissingMedia> {
    if missing.is_empty() {
        return Vec::new();
    }
    let flat = flatten_sequences(project).unwrap_or_else(|_| Arc::clone(project));
    let playing = Timeline::new(&flat).items_in(from..to);
    let is_played = |gone: &&MissingMedia| {
        let mut items = playing.iter();
        items.any(|it| it.item.media.as_ref() == Some(&gone.id))
    };
    missing.iter().filter(is_played).cloned().collect()
}

/// "5 files are missing: a.mp4, b.mp4, c.mp4 and 2 more."
pub fn words_of(gone: &[MissingMedia]) -> String {
    let names: Vec<_> = gone.iter().map(|gone| &gone.name).collect();
    format!(
        "{}: {}.",
        count_words(gone.len()),
        first_few(&names, MOST_NAMED)
    )
}

/// The list of all of them lies over the sheet, which stays as it is.
pub fn find_button(count: usize, models: &Models) -> Button {
    let missing = models.missing.clone();
    let name = match count > MOST_NAMED {
        true => "Show all",
        false => "Find…",
    };
    Button::secondary("find-gone", name)
        .on_press(move |_, window, cx| open_over(&missing, window, cx))
}
