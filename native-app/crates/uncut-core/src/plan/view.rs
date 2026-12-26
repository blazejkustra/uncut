//! What the timeline shows of clips and marks without changing them.

use uncut_compat::number::round;
use uncut_model::{Frame, Id, Item, ItemType, MediaKind};

use super::desk::Desk;
use crate::edit::{FrameRange, whole_source_frames};

/// The second of its media that a clip shows at a share of its length on the timeline.
pub fn media_second_at(item: &Item, fps: f64, share: f64, media_seconds: f64) -> f64 {
    let from = item.in_frame.unwrap_or(0.0) / fps;
    let local = share * item.duration;
    let mut second = from + item.source_frames(local) / fps;
    if media_seconds > 0.0 {
        if item.reverse == Some(true) {
            second = f64::max(0.0, media_seconds - second);
        }
        if item.loops == Some(true) && second >= media_seconds {
            second -= (second / media_seconds).floor() * media_seconds;
        }
    }
    second
}

/// The part of its media that an item plays, on a strip of all of it.
#[derive(Clone, Debug, PartialEq)]
pub struct SlipWindow<'a> {
    pub item: &'a Item,
    /// In frames of the media, like `from` and `length`.
    pub media_length: Frame,
    pub from: Frame,
    pub length: Frame,
    /// How far the item slips, in its own frames.
    pub earliest: Frame,
    pub latest: Frame,
    /// Why it can't slip.
    pub problem: Option<String>,
}

impl Desk {
    /// None when an item has no media whose length is known.
    pub fn slip_window(&self, item: &str) -> Option<SlipWindow<'_>> {
        let spot = self.find(item)?;
        let item = spot.item;
        let media = self.media_of(item)?;
        let is_played = matches!(item.item_type, ItemType::Clip | ItemType::Audio)
            && matches!(media.kind, MediaKind::Video | MediaKind::Audio);
        let media_length = crate::source::known_length(media).filter(|_| is_played)?;
        let from = item.in_frame.unwrap_or(0.0);
        let limits = self.slip_limits(&item.id);
        // A loop and a held clip never run out: they still start inside the media.
        let inside = item.local_frame(media_length - 1.0 - from).floor();
        let (earliest, latest) = match &limits {
            Ok(limits) => (limits.earliest, limits.latest.min(inside).max(0.0)),
            Err(_) => (0.0, 0.0),
        };
        Some(SlipWindow {
            item,
            media_length,
            from,
            length: item.source_frames(item.duration),
            earliest,
            latest,
            problem: limits.err(),
        })
    }

    /// The range between the marks: from the start or to the end where one isn't set.
    pub fn marked_span(&self, marks: (Option<Frame>, Option<Frame>)) -> Option<FrameRange> {
        let (from, to) = marks;
        (from.is_some() || to.is_some()).then(|| FrameRange {
            from: from.unwrap_or(0.0),
            to: to.unwrap_or_else(|| self.end()),
        })
    }

    /// From the first of these items to the end of the last. Captions don't count.
    pub fn span_of_items(&self, items: &[Id]) -> Option<FrameRange> {
        let spots = self.find_all(items).into_iter();
        let spots = spots.filter(|spot| spot.item.item_type != ItemType::Captions);
        let spans = spots.map(|spot| FrameRange {
            from: spot.start,
            to: spot.end(),
        });
        spans.reduce(|one, other| FrameRange {
            from: one.from.min(other.from),
            to: one.to.max(other.to),
        })
    }
}

impl SlipWindow<'_> {
    /// The frame of the media that the window starts at after a slip.
    pub fn start_at(&self, slipped: Frame) -> Frame {
        self.from + whole_source_frames(self.item, slipped)
    }

    /// The slip that starts the window nearest to a frame of the media.
    pub fn slip_to(&self, start: Frame) -> Frame {
        let slipped = round(self.item.local_frame(start - self.from));
        slipped.max(self.earliest).min(self.latest)
    }
}
