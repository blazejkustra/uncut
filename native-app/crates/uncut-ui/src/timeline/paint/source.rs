//! Which moment of its media a clip plays at each of its frames, for its pictures and its wave.

use uncut_model::speed::SpeedCurve;
use uncut_model::{Item, MediaKind};

use crate::timeline::board::Clip;

pub struct Source<'a> {
    item: &'a Item,
    from: f64,
    speed: f64,
    curve: Option<SpeedCurve>,
    /// The media's length in frames, where it is known.
    length: Option<f64>,
}

impl<'a> Source<'a> {
    pub fn of(clip: &'a Clip) -> Self {
        let keys = clip.item.speed_keys.as_deref();
        Self {
            item: &clip.item,
            from: clip.source_in,
            speed: clip.speed(),
            curve: keys.and_then(SpeedCurve::new),
            length: clip.media_frames().filter(|frames| *frames > 0.0),
        }
    }

    /// The media runs along at one speed, so a frame of it stays where it is when an end is trimmed.
    pub fn is_even(&self, clip: &Clip) -> bool {
        let is_still = clip
            .media
            .as_ref()
            .is_some_and(|media| media.kind == MediaKind::Image);
        let runs_out = self
            .length
            .is_some_and(|length| self.from + clip.duration * self.speed > length + 1.0);
        is_still || (self.curve.is_none() && self.item.reverse != Some(true) && !runs_out)
    }

    /// In frames of the media.
    pub fn frame(&self, local: f64) -> f64 {
        let played = match &self.curve {
            Some(curve) => curve.source_frames(local),
            None => local * self.speed,
        };
        let frame = self.from + played;
        let Some(length) = self.length else {
            return frame;
        };
        if self.item.reverse == Some(true) {
            return (length - frame).max(0.0);
        }
        match frame >= length {
            true if self.item.loops == Some(true) => frame % length,
            true if self.item.hold == Some(true) => length - 1.0,
            _ => frame,
        }
    }

    /// Past its end a held clip shows its last picture and is silent.
    pub fn is_silent(&self, local: f64) -> bool {
        let played = match &self.curve {
            Some(curve) => curve.source_frames(local),
            None => local * self.speed,
        };
        let is_past = self
            .length
            .is_some_and(|length| self.from + played >= length);
        is_past && self.item.loops != Some(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::timeline::board::Board;
    use crate::timeline::board::tests::board;
    use serde_json::{Value, json};

    fn with(change: Value) -> Board {
        let mut item =
            json!({ "id": "a", "type": "clip", "media": "m", "in": 240, "duration": 100 });
        let fields = change.as_object().unwrap().clone();
        item.as_object_mut().unwrap().extend(fields);
        board(json!([
            { "id": "main", "kind": "video", "name": "Footage", "role": "main", "items": [item] },
        ]))
    }

    fn frames(change: Value) -> Vec<f64> {
        let board = with(change);
        let source = Source::of(board.clip("a").unwrap());
        [0.0, 50.0, 70.0]
            .map(|local| source.frame(local).round())
            .into()
    }

    #[test]
    fn a_clip_shows_what_it_plays() {
        assert_eq!(frames(json!({ "loop": true })), [240.0, 290.0, 10.0]);
        assert_eq!(frames(json!({ "hold": true })), [240.0, 290.0, 299.0]);
        assert_eq!(
            frames(json!({ "in": 20, "reverse": true })),
            [280.0, 230.0, 210.0]
        );
        let ramp = json!({ "in": 0, "speedKeys": [
            { "frame": 0, "speed": 2 }, { "frame": 50, "speed": 2 },
            { "frame": 51, "speed": 1 }, { "frame": 100, "speed": 1 },
        ]});
        assert_eq!(frames(ramp)[1], 100.0);
    }
}
