use std::collections::HashSet;
use std::sync::Arc;

use uncut_model::timeline::gap_of;
use uncut_model::{Frame, Item, Track, TrackKind};

/// Where a track beside the main one is taken.
#[derive(Debug, Default)]
pub(super) struct Busy {
    /// By start.
    spans: Vec<(Frame, Frame)>,
    /// The latest end of the spans up to each one.
    ends: Vec<Frame>,
}

impl Busy {
    /// `except`: an item that makes room for itself.
    pub fn new(track: &Track, except: Option<&str>) -> Self {
        let others = track.items.iter();
        let others = others.filter(|item| Some(item.id.as_str()) != except);
        Self::of(others.map(|item| span_of(item)))
    }

    pub fn of(spans: impl Iterator<Item = (Frame, Frame)>) -> Self {
        let mut spans: Vec<_> = spans.collect();
        spans.sort_by(|one, other| one.0.total_cmp(&other.0));
        let mut latest = f64::NEG_INFINITY;
        let ends = spans.iter().map(|(_, end)| {
            latest = latest.max(*end);
            latest
        });
        Self {
            ends: ends.collect(),
            spans,
        }
    }

    pub fn is_free(&self, start: Frame, duration: Frame) -> bool {
        let before = self
            .spans
            .partition_point(|(busy, _)| *busy < start + duration);
        before
            .checked_sub(1)
            .is_none_or(|last| self.ends[last] <= start)
    }

    fn end(&self) -> Frame {
        self.ends.last().copied().unwrap_or(0.0)
    }

    /// The start nearest to the one wanted at which an item of this length has room.
    pub fn nearest_free(&self, wanted: Frame, duration: Frame) -> Frame {
        let fits = |start: Frame| start >= 0.0 && self.is_free(start, duration);
        if fits(wanted) {
            return wanted;
        }
        let beside = self
            .spans
            .iter()
            .flat_map(|(start, end)| [start - duration, *end]);
        let mut best = f64::max(0.0, self.end());
        for start in [0.0].into_iter().chain(beside) {
            if (start - wanted).abs() < (best - wanted).abs() && fits(start) {
                best = start;
            }
        }
        best
    }

    pub fn spans(&self) -> &[(Frame, Frame)] {
        &self.spans
    }
}

pub(super) fn span_of(item: &Item) -> (Frame, Frame) {
    let start = item.start.unwrap_or(0.0);
    (start, start + item.duration)
}

pub(crate) fn is_free(track: &Track, start: Frame, duration: Frame) -> bool {
    let end = start + duration;
    track.items.iter().all(|item| {
        let (busy, busy_end) = span_of(item);
        end <= busy || busy_end <= start
    })
}

/// The slot among main items that one whose middle is at `middle` goes into.
pub(super) fn slot_at<'a>(items: impl IntoIterator<Item = &'a Arc<Item>>, middle: Frame) -> usize {
    let mut end = 0.0;
    let mut slot = 0;
    for item in items {
        let start = end + gap_of(item);
        if start + item.duration / 2.0 < middle {
            slot += 1;
        }
        end = start + item.duration;
    }
    slot
}

/// `base`, or the first of `base 2`, `base 3` and so on that no track is called.
pub(crate) fn free_name<'a>(names: impl Iterator<Item = &'a str>, base: &str) -> String {
    let used: HashSet<_> = names.collect();
    if !used.contains(base) {
        return base.to_owned();
    }
    let mut numbered = (2_u64..).map(|number| format!("{base} {number}"));
    let name = numbered.find(|name| !used.contains(name.as_str()));
    name.expect("a set in memory leaves a number free")
}

/// What a new track of a kind is called.
pub(super) fn track_name(kind: TrackKind) -> &'static str {
    match kind {
        TrackKind::Video => "Video",
        TrackKind::Text => "Text",
        TrackKind::Audio => "Audio",
    }
}

/// What the id of a new track of a kind starts with.
pub(super) fn track_id_base(kind: TrackKind) -> &'static str {
    match kind {
        TrackKind::Video => "video-track",
        TrackKind::Text => "text-track",
        TrackKind::Audio => "audio-track",
    }
}
