//! What a clip plays of its file, in the terms of other editors: they know no loops, and tell
//! speeds as points in time.

use uncut_model::{Frame, Item, Media, MediaKind};

use super::losses::Warnings;
use crate::source::known_length;

/// How many frames of a ramp are written as one straight line.
const RAMP_STEP: usize = 5;

pub(super) struct Part {
    /// Nothing of the file plays after it.
    pub duration: Frame,
    /// Where the clip starts in its own time: its file's, or that of the map.
    pub start: Frame,
    /// Media frames at frames of the clip's own time. Empty when the file plays as it is.
    pub map: Vec<(Frame, Frame)>,
    /// How many frames play before the last one of the file is held.
    pub moving: Frame,
}

impl Part {
    pub fn unmapped(duration: Frame) -> Self {
        Self {
            duration,
            start: 0.0,
            map: Vec::new(),
            moving: duration,
        }
    }

    pub fn new(item: &Item, media: &Media, name: &str, warnings: &mut Warnings) -> Self {
        if media.kind == MediaKind::Image {
            return Self::unmapped(item.duration);
        }
        let player = Player::new(item, media);
        if item.reverse == Some(true) && !player.is_reversed {
            warnings.insert(format!(
                "{name} plays forwards: the length of its file isn't known."
            ));
        }
        let duration = player.duration();
        if duration < item.duration {
            let why = if item.loops == Some(true) {
                "plays once: its loop is left out"
            } else {
                "ends with its file"
            };
            warnings.insert(format!("{name} {why}."));
        }
        if player.is_plain(duration) {
            return Self {
                duration,
                start: player.from,
                map: Vec::new(),
                moving: duration,
            };
        }
        let (start, map) = player.map(duration);
        Self {
            duration,
            start,
            map,
            moving: player.file_end().floor().min(duration),
        }
    }

    /// The media frame that plays `local` frames after the clip's start.
    pub fn media_frame(&self, local: Frame) -> Frame {
        let time = self.start + local;
        let after = self.map.partition_point(|(at, _)| *at <= time);
        let after = after.min(self.map.len().saturating_sub(1)).max(1);
        let (Some(from), Some(to)) = (self.map.get(after - 1), self.map.get(after)) else {
            return time;
        };
        from.1 + (to.1 - from.1) * (time - from.0) / (to.0 - from.0)
    }
}

struct Player<'a> {
    item: &'a Item,
    from: Frame,
    length: Option<Frame>,
    is_reversed: bool,
}

impl<'a> Player<'a> {
    fn new(item: &'a Item, media: &Media) -> Self {
        let length = known_length(media);
        Self {
            item,
            from: item.in_frame.unwrap_or(0.0),
            length,
            is_reversed: item.reverse == Some(true) && length.is_some(),
        }
    }

    /// The frame of the item at which its file has nothing more to play.
    fn file_end(&self) -> Frame {
        self.length.map_or(f64::INFINITY, |length| {
            self.item.local_frame((length - self.from).max(0.0))
        })
    }

    fn holds(&self) -> bool {
        self.item.hold == Some(true) && self.item.loops != Some(true)
    }

    fn duration(&self) -> Frame {
        let end = self.file_end();
        if self.holds() || end > self.item.duration - 1.0 {
            self.item.duration
        } else {
            end.floor()
        }
    }

    fn is_plain(&self, duration: Frame) -> bool {
        let is_held = self.holds() && self.file_end() < duration;
        let has_own_speed = self.item.speed_curve().is_some() || self.item.speed_at(0.0) != 1.0;
        !self.is_reversed && !is_held && !has_own_speed
    }

    /// The clip's start in its own time, and that time from the first frame of the file to the last,
    /// so that dissolves and trims find what lies beyond the clip.
    fn map(&self, duration: Frame) -> (Frame, Vec<(Frame, Frame)>) {
        let start = (self.from / self.item.speed_at(0.0)).floor();
        let end = self.length.map_or(duration, |_| self.file_end());
        let mut times = vec![-start];
        if let Some(keys) = &self.item.speed_keys {
            let steps = (0..duration as usize).step_by(RAMP_STEP);
            times.extend(steps.map(|step| step as Frame));
            let keys = keys.iter().map(|key| key.frame);
            times.extend(keys.filter(|frame| (0.0..duration).contains(frame)));
            times.push(duration);
        }
        if self.holds() && end < duration {
            let held = self.length.unwrap_or_default() - 1.0 - self.from;
            times.extend([self.item.local_frame(held).max(0.0), duration]);
        } else {
            times.push(end.floor().max(duration));
        }
        times.sort_by(f64::total_cmp);
        times.dedup();
        let map = times.into_iter();
        let map = map.map(|local| (start + local, self.media_frame(local)));
        (start, map.collect())
    }

    fn media_frame(&self, local: Frame) -> Frame {
        let frame = (self.from + self.item.source_frames(local)).max(0.0);
        let Some(length) = self.length else {
            return frame;
        };
        let last = if self.holds() { length - 1.0 } else { length };
        let frame = frame.min(last);
        if self.is_reversed {
            length - frame
        } else {
            frame
        }
    }
}
