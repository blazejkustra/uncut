use std::sync::Arc;

use uncut_model::timeline::main_starts;
use uncut_model::{Frame, ItemType, Track};

/// Where everything is on the timeline.
#[derive(Clone, Debug, PartialEq)]
pub struct Layout {
    starts: Vec<Vec<Frame>>,
    /// Where the last item ends, at least 1. Captions don't count: they play over speech only.
    pub duration: Frame,
}

impl Layout {
    pub fn new(tracks: &[Arc<Track>]) -> Self {
        let starts: Vec<_> = tracks.iter().map(|track| starts_of(track)).collect();
        let duration = tracks
            .iter()
            .zip(&starts)
            .flat_map(|(track, starts)| track.items.iter().zip(starts))
            .filter(|(item, _)| item.item_type != ItemType::Captions)
            .map(|(item, start)| start + item.duration)
            .fold(1.0, f64::max);
        Self { starts, duration }
    }

    /// The start of every item of a track, in the track's order.
    pub fn starts(&self, track: usize) -> &[Frame] {
        &self.starts[track]
    }
}

fn starts_of(track: &Track) -> Vec<Frame> {
    if track.is_main() {
        return main_starts(&track.items);
    }
    let starts = track.items.iter().map(|item| item.start.unwrap_or(0.0));
    starts.collect()
}
