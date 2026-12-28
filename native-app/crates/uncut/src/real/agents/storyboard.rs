//! The storyboard between the server's file and the shots on the plan page.

use uncut_protocol::agent::{Storyboard, StoryboardBeat, StoryboardStatus};
use uncut_ui::agent::{Beat, EditedBeat};

use super::turns::ended;

/// What a shot shows, from its beginning to its end.
pub fn seen_in(beat: &StoryboardBeat) -> String {
    let parts = [&beat.entry, &beat.exit].map(|part| part.trim());
    let parts = parts.iter().filter(|part| !part.is_empty());
    let sentences: Vec<_> = parts.map(|part| ended(part)).collect();
    match sentences.is_empty() {
        true => beat.purpose.clone(),
        false => sentences.join(" "),
    }
}

fn is_the_same(shown: &Beat, beat: &StoryboardBeat) -> bool {
    shown.title == beat.title && shown.what == seen_in(beat)
}

/// The shots as the user has them, with what the agent said of those that were there.
fn beats(edited: Vec<EditedBeat>, known: &[StoryboardBeat]) -> Vec<StoryboardBeat> {
    let beats = edited.into_iter().map(|beat| {
        let old = beat.of.map(|shown| {
            let known = known.iter().find(|it| is_the_same(&shown, it));
            known.cloned().unwrap_or_else(|| StoryboardBeat {
                entry: shown.what,
                sound: shown.sound,
                assets: shown.assets,
                ..StoryboardBeat::default()
            })
        });
        let old = old.unwrap_or_default();
        let (entry, exit) = match seen_in(&old) == beat.what {
            true => (old.entry, old.exit),
            false => (beat.what, String::new()),
        };
        StoryboardBeat {
            start: beat.start,
            end: beat.end,
            title: beat.title,
            entry,
            exit,
            ..old
        }
    });
    beats.collect()
}

pub fn written(
    edited: Option<Vec<EditedBeat>>,
    note: Option<String>,
    before: Storyboard,
) -> Storyboard {
    let beats = match edited {
        Some(edited) => beats(edited, &before.beats),
        None => before.beats,
    };
    Storyboard {
        beats,
        note,
        status: StoryboardStatus::Approved,
        ..before
    }
}
