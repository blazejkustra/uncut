//! When the pictures of a video show, and which frame of the edit each of them is.

use uncut_media::Rate;

/// Absorbs the error of the division, so that a frame half way between two doesn't move.
const ROUNDING: f64 = 1e-6;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Times {
    project: Rate,
    pub rate: Rate,
    pub pictures: u64,
}

impl Times {
    /// For `frames` of an edit at `fps`, as a video with `wanted` pictures a second.
    pub fn new(frames: f64, fps: f64, wanted: Option<f64>) -> Self {
        let project = Rate::of(fps);
        let rate = wanted.map_or(project, Rate::of);
        let pictures = frames.ceil().max(0.0) * rate.per_second() / project.per_second();
        Self {
            project,
            rate,
            pictures: (pictures.round() as u64).max(1),
        }
    }

    /// The frame of the edit a picture shows: the last one that is nearer to it than to the next.
    pub fn frame_of(&self, picture: u64) -> f64 {
        if self.rate == self.project {
            return picture as f64;
        }
        let share = self.project.per_second() / self.rate.per_second();
        let frame = ((picture as f64 + 0.5) * share - ROUNDING).ceil() - 1.0;
        frame.max(0.0)
    }

    /// The samples of sound up to the end of a picture.
    pub fn samples_through(&self, picture: u64) -> u64 {
        self.rate.sample_of(picture as f64 + 1.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frames(times: &Times) -> Vec<f64> {
        (0..times.pictures).map(|n| times.frame_of(n)).collect()
    }

    #[test]
    fn at_the_rate_of_the_project_every_frame_shows_once() {
        let times = Times::new(100.0, 29.97, None);
        assert_eq!(
            (times.pictures, times.rate.num, times.rate.den),
            (100, 30_000, 1001)
        );
        assert_eq!(frames(&times)[99], 99.0);
        assert_eq!(times.samples_through(29), 48_048);
        assert_eq!(Times::new(100.0, 29.97, Some(29.97)), times);
    }

    #[test]
    fn another_rate_repeats_or_leaves_out_frames_and_keeps_the_length() {
        let half = Times::new(10.0, 60.0, Some(30.0));
        assert_eq!(frames(&half), [0.0, 2.0, 4.0, 6.0, 8.0]);
        let double = Times::new(4.0, 30.0, Some(60.0));
        assert_eq!(double.pictures, 8);
        assert!(frames(&double).is_sorted());
        let slower = Times::new(300.0, 30.0, Some(23.976));
        assert_eq!(slower.pictures, 240);
        assert!(slower.frame_of(239) <= 299.0);
    }
}
