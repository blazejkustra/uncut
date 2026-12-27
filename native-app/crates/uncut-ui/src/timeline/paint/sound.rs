//! What lies over a waveform: the beats, and how far the sound goes down under speech.

use gpui::{Bounds, ContentMask, PathBuilder, Window, fill, point, px, size};
use uncut_core::DuckCurve;

use super::{Look, Scene};
use crate::theme;
use crate::timeline::board::LaneKind;
use crate::timeline::heard::beats_of;
use crate::timeline::loudness::{decibels_at, level_of};

const BEAT: f32 = 5.0;

impl Look<'_> {
    /// Short lines from the top, where the beats of the music are.
    pub(super) fn paint_beats(&self, scene: &Scene, window: &mut Window) {
        if !self.is_tall() {
            return;
        }
        let per_frame = scene.scale.per_frame;
        let beats = beats_of(scene.board, self.clip, scene.beats, per_frame);
        let body = self.body();
        let ink = theme::faded(0xffffff, 0.75 * self.alpha);
        for beat in beats {
            let x = body.left() + px((beat * per_frame) as f32);
            if x < self.visible.left() || x > self.visible.right() {
                continue;
            }
            let tick = Bounds::new(point(x, self.bounds.top()), size(px(1.0), px(BEAT)));
            window.paint_quad(fill(tick, ink));
        }
    }

    /// The volume as it is heard while others speak: a dashed line under the volume's own.
    pub(super) fn paint_ducking(&self, scene: &Scene, window: &mut Window) {
        let curve = scene.curves.get(&self.lane.track.id);
        let is_shown = self.lane.kind == LaneKind::Sound && self.is_tall();
        let Some(curve) = curve.filter(|_| is_shown) else {
            return;
        };
        let body = self.body();
        let points = duck_points(curve, self.clip.start, self.clip.item.duration);
        if points.is_empty() {
            return;
        }
        let place = |local: f64| {
            let x = body.left() + px((local * scene.scale.per_frame) as f32);
            let db = decibels_at(&self.clip.item, local) + curve.at(self.clip.start + local);
            point(x, body.top() + body.size.height * level_of(db) as f32)
        };
        let mut line = PathBuilder::stroke(px(1.25)).dash_array(&[px(4.0), px(3.0)]);
        line.move_to(place(points[0]));
        for local in &points[1..] {
            line.line_to(place(*local));
        }
        let mask = ContentMask {
            bounds: self.visible,
        };
        window.with_content_mask::<()>(Some(mask), |window| {
            if let Ok(line) = line.build() {
                window.paint_path(line, theme::faded(0xffffff, 0.8 * self.alpha));
            }
        });
    }
}

/// The frames of a clip between which its ducking is straight. Empty when nothing goes down in it.
fn duck_points(curve: &DuckCurve, start: f64, duration: f64) -> Vec<f64> {
    let end = start + duration;
    let first = curve.keys.partition_point(|key| key.frame <= start);
    let last = curve.keys.partition_point(|key| key.frame < end);
    let inside = &curve.keys[first.min(last)..last];
    let goes_down =
        inside.iter().any(|key| key.db < 0.0) || curve.at(start) < 0.0 || curve.at(end - 1.0) < 0.0;
    if !goes_down {
        return Vec::new();
    }
    let keys = inside.iter().map(|key| key.frame - start);
    std::iter::once(0.0).chain(keys).chain([duration]).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use uncut_core::sound::{DuckKey, DuckSettings};

    fn curve() -> DuckCurve {
        let key = |frame, db| DuckKey { frame, db };
        DuckCurve {
            settings: DuckSettings {
                under: Vec::new(),
                amount_db: -12.0,
                attack_ms: 100.0,
                release_ms: 100.0,
                threshold_db: None,
            },
            keys: vec![
                key(100.0, 0.0),
                key(110.0, -12.0),
                key(200.0, -12.0),
                key(210.0, 0.0),
            ],
            key_tracks: Vec::new(),
            missing: Vec::new(),
        }
    }

    #[test]
    fn the_line_bends_where_the_ducking_does() {
        assert_eq!(
            duck_points(&curve(), 50.0, 200.0),
            [0.0, 50.0, 60.0, 150.0, 160.0, 200.0]
        );
        assert_eq!(duck_points(&curve(), 120.0, 30.0), [0.0, 30.0]);
    }

    #[test]
    fn a_clip_away_from_speech_has_no_line() {
        assert!(duck_points(&curve(), 0.0, 90.0).is_empty());
        assert!(duck_points(&curve(), 300.0, 90.0).is_empty());
    }
}
