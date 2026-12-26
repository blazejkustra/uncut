//! The decoded frames of a lane, and which one is missing next. No threads and no decoder here.

use std::sync::Arc;

use crate::pool::Place;
use crate::{Frame, MediaTime};

/// How many frames before the one shown are kept when somebody goes backwards. A step back needs
/// all frames since the sync sample decoded again, so they are made in batches.
const MOST_BEHIND: usize = 48;
const BYTES_BEHIND: u64 = 96 * 1024 * 1024;
const AHEAD_WHEN_BACKWARD: usize = 2;

pub(super) struct Entry {
    pub frame: Arc<Frame>,
    /// The times at which this frame is the one to show. Wider than the frame's own where its
    /// neighbours are damaged, before the first and after the last.
    pub from: MediaTime,
    pub until: MediaTime,
    pub _place: Place,
}

impl Entry {
    fn covers(&self, at: MediaTime) -> bool {
        self.from <= at && at < self.until
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Direction {
    #[default]
    Forward,
    Backward,
}

/// The part of the file to read next.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Need {
    pub from: MediaTime,
    /// Read on until the frames reach this time.
    pub to: MediaTime,
}

#[derive(Default)]
pub(super) struct Shelf {
    /// By time. They don't overlap, and there may be gaps.
    entries: Vec<Entry>,
}

impl Shelf {
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn at(&self, at: MediaTime) -> Option<&Entry> {
        self.position(at).map(|index| &self.entries[index])
    }

    /// The last frame that starts by then.
    pub fn before(&self, at: MediaTime) -> Option<&Entry> {
        let later = self.entries.partition_point(|entry| entry.from <= at);
        self.entries[..later].last()
    }

    fn position(&self, at: MediaTime) -> Option<usize> {
        let later = self.entries.partition_point(|entry| entry.from <= at);
        let index = later.checked_sub(1)?;
        self.entries[index].covers(at).then_some(index)
    }

    /// Puts a frame where nothing lies yet. One that is there already gives the new one back.
    pub fn insert(&mut self, mut entry: Entry) -> Option<Entry> {
        let index = self
            .entries
            .partition_point(|other| other.from < entry.from);
        if let Some(next) = self.entries.get(index) {
            if next.from == entry.from {
                return Some(entry);
            }
            entry.until = entry.until.min(next.from);
        }
        if let Some(previous) = index.checked_sub(1).map(|index| &mut self.entries[index]) {
            previous.until = previous.until.min(entry.from);
        }
        self.entries.insert(index, entry);
        None
    }

    /// Lets the frame that ends at `end` last until `until`. False when there is none.
    pub fn extend(&mut self, end: MediaTime, until: MediaTime) -> bool {
        let entry = self.entries.iter_mut().find(|entry| entry.until == end);
        entry.map(|entry| entry.until = until).is_some()
    }

    pub fn clear(&mut self) -> Vec<Entry> {
        std::mem::take(&mut self.entries)
    }

    /// The neighbours without a gap around `at`: the first and the last one's place.
    fn chain(&self, at: MediaTime) -> Option<(usize, usize, usize)> {
        let shown = self.position(at)?;
        let touches = |index: usize| self.entries[index].until == self.entries[index + 1].from;
        let mut first = shown;
        while first > 0 && touches(first - 1) {
            first -= 1;
        }
        let mut last = shown;
        while last + 1 < self.entries.len() && touches(last) {
            last += 1;
        }
        Some((first, shown, last))
    }

    /// Takes out what is of no more use around `at`. Without a frame for `at` the ones just before
    /// it stay: as a stand-in, or as a batch that is being made.
    pub fn prune(&mut self, at: MediaTime, window: &Window) -> Vec<Entry> {
        let kept = match self.chain(at) {
            Some((_, shown, last)) => {
                let first = shown.saturating_sub(window.behind());
                first..=last.min(shown + window.ahead() - 1)
            }
            None => match self.entries.iter().rposition(|entry| entry.from <= at) {
                Some(index) => index.saturating_sub(window.behind())..=index,
                None => return self.drain_far(at, window),
            },
        };
        let mut index = 0;
        self.entries
            .extract_if(.., |_| {
                index += 1;
                !kept.contains(&(index - 1))
            })
            .collect()
    }

    /// Frames right after `at` are about to be needed. Others were for another place.
    fn drain_far(&mut self, at: MediaTime, window: &Window) -> Vec<Entry> {
        let soon = at.plus(window.span(window.ahead()));
        self.entries
            .extract_if(.., |entry| entry.from > soon)
            .collect()
    }

    pub fn missing(&self, at: MediaTime, window: &Window) -> Option<Need> {
        let Some((first, shown, last)) = self.chain(at) else {
            let from = at.minus(window.span(window.batch()));
            return Some(Need { from, to: at });
        };
        let begin = self.entries[first].from;
        if window.direction == Direction::Backward
            && (shown - first) * 2 < window.behind()
            && begin > window.first
        {
            let from = begin.minus(window.span(window.batch()));
            return Some(Need { from, to: begin });
        }
        let end = self.entries[last].until;
        let is_short = last - shown + 1 < window.ahead();
        (is_short && end < MediaTime::FOREVER).then_some(Need { from: end, to: end })
    }
}

/// How many frames a lane wants around the one shown.
#[derive(Clone, Copy, Debug)]
pub(super) struct Window {
    pub direction: Direction,
    /// With the one shown, while going forward.
    pub ahead: usize,
    pub frame_bytes: u64,
    /// How long a frame lasts, usually.
    pub frame: MediaTime,
    /// When the first frame of the file begins.
    pub first: MediaTime,
    /// The share of the memory: no more frames than this.
    pub most: usize,
}

impl Window {
    fn ahead(&self) -> usize {
        match self.direction {
            Direction::Forward => self.ahead.clamp(1, self.most),
            Direction::Backward => AHEAD_WHEN_BACKWARD
                .min(self.ahead)
                .clamp(1, self.most.div_ceil(2)),
        }
    }

    /// All frames together.
    pub fn frames(&self) -> usize {
        self.ahead() + self.behind()
    }

    fn behind(&self) -> usize {
        match self.direction {
            Direction::Forward => 0,
            Direction::Backward => {
                let fitting = BYTES_BEHIND / self.frame_bytes.max(1);
                let wanted = (fitting as usize).clamp(2, MOST_BEHIND);
                wanted.min(self.most - self.ahead())
            }
        }
    }

    /// How many frames are made at once on the way back.
    fn batch(&self) -> usize {
        self.behind().div_ceil(2)
    }

    fn span(&self, frames: usize) -> MediaTime {
        MediaTime::new(
            self.frame.ticks().saturating_mul(frames as i64),
            self.frame.scale(),
        )
    }
}
