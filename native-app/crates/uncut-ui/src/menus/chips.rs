//! What a message can point at, from the menus.

use uncut_model::{Media, MediaKind, Track};

use crate::agent::{Chip, ChipKind};
use crate::number::clock;

pub fn track_chip(track: &Track) -> Chip {
    Chip {
        kind: ChipKind::Track(track.id.clone()),
        label: track.name.clone(),
        frame: None,
        picture: None,
    }
}

pub fn media_chip(media: &Media) -> Chip {
    Chip {
        kind: ChipKind::Media(media.id.clone()),
        label: media.name.clone(),
        frame: None,
        picture: (media.kind != MediaKind::Audio).then(|| (media.id.clone(), 0.0)),
    }
}

pub fn range_chip((from, to): (f64, f64), fps: f64) -> Chip {
    Chip {
        kind: ChipKind::Range(from, to),
        label: format!("{} to {}", clock(from / fps), clock(to / fps)),
        frame: Some(from),
        picture: None,
    }
}
