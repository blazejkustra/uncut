//! What is said about recordings and the pieces of the picture they go with.

use uncut_compat::number::{round, to_fixed};
use uncut_model::{Frame, Id};

use super::pieces::{Host, second_at};
use crate::plan::desk::{Desk, Spot};
use crate::sound::sound_media;

impl Desk {
    /// Where the pieces are that nothing can be lined up with.
    pub(super) fn skipped_note(&self, host: &Host) -> Option<String> {
        let times = host.picture.skipped.iter();
        let times = times.map(|spot| self.span(spot.start, spot.end()));
        let times: Vec<_> = times.collect();
        (!times.is_empty()).then(|| {
            format!(
                "{} plays backwards, in a loop or at a changing speed from {}, so nothing was lined up there.",
                host.name,
                and_list(&times)
            )
        })
    }

    pub(super) fn silent_note(&self, items: &[Id]) -> Option<String> {
        match &self.silent(items)[..] {
            [] => None,
            [name] => Some(format!("{name} has no sound, so it was left out.")),
            many => Some(format!(
                "{} videos have no sound, so they were left out.",
                many.len()
            )),
        }
    }

    pub(super) fn clock_note(&self, name: &str, pace: f64) -> String {
        let lost = if pace > 0.0 { "loses" } else { "gains" };
        let by = to_fixed((pace * 600.0).abs(), 2);
        format!(
            "The clock that recorded {name} {lost} {by} s in 10 min, so its speed was adjusted."
        )
    }

    /// What is heard with each piece of the clips that others are lined up with, and from where in
    /// its file. A line for each.
    pub fn heard_with_pieces(&self, items: &[Id]) -> Vec<String> {
        let cast = self.cast(&self.with_all_pieces(items));
        let members = cast.owns.iter().chain(&cast.parties);
        let members = members.flat_map(|recording| &recording.members);
        let mut heard: Vec<Spot> = members
            .filter(|spot| sound_media(self.project(), spot.item).is_some())
            .copied()
            .collect();
        heard.sort_by(|one, other| one.start.total_cmp(&other.start));
        let pictures = cast.hosts.iter().map(|host| &host.picture);
        let pieces = pictures.flat_map(|it| it.pieces().chain(&it.skipped));
        let mut pieces: Vec<_> = pieces.collect();
        pieces.sort_by(|one, other| one.start.total_cmp(&other.start));
        let line = |piece: &&Spot| {
            let sounds = heard.iter().filter_map(|spot| self.heard_with(piece, spot));
            let sounds: Vec<_> = sounds.collect();
            let sounds = match &sounds[..] {
                [] => "nothing is heard".to_owned(),
                sounds => sounds.join(", "),
            };
            let when = self.span(piece.start, piece.end());
            format!("{} at {when}: {sounds}.", piece.item.id)
        };
        pieces.iter().map(line).collect()
    }

    fn heard_with(&self, piece: &Spot, sound: &Spot) -> Option<String> {
        let from = sound.start.max(piece.start);
        let to = sound.end().min(piece.end());
        if to <= from {
            return None;
        }
        let name = self.name(sound);
        let in_file = clock(second_at(sound, from, self.fps()));
        let when = self.span(from, to);
        Some(format!("{name} from {in_file} of its file ({when})"))
    }

    fn span(&self, from: Frame, to: Frame) -> String {
        let [from, to] = [from, to].map(|frame| clock(frame / self.fps()));
        format!("{from} to {to}")
    }
}

/// "1:02.5"
fn clock(seconds: f64) -> String {
    let tenths = round(seconds * 10.0);
    let minutes = (tenths / 600.0).floor();
    let rest = to_fixed((tenths - minutes * 600.0) / 10.0, 1);
    format!("{minutes}:{rest:0>4}")
}

/// "one, two and three"
pub(super) fn and_list(names: &[String]) -> String {
    match names {
        [] => String::new(),
        [one] => one.clone(),
        [first @ .., last] => format!("{} and {last}", first.join(", ")),
    }
}

pub(super) fn unsure_note(names: &[String]) -> Option<String> {
    match names {
        [] => None,
        [one] => Some(format!(
            "{one} doesn't share a sound with them, so it stayed."
        )),
        [one, other] => Some(format!(
            "{one} and {other} don't share a sound with them, so they stayed."
        )),
        many => Some(format!(
            "{} others don't share a sound with them, so they stayed.",
            many.len()
        )),
    }
}

pub(super) fn uneven_note(names: &[String]) -> Option<String> {
    let (play, they) = match names {
        [] => return None,
        [_] => ("plays", "it"),
        _ => ("play", "they"),
    };
    let names = and_list(names);
    Some(format!(
        "{names} {play} backwards, in a loop or at a changing speed, so {they} stayed."
    ))
}
