use crate::{Ease, Spring, mix};

/// How a value moves from one key to the next.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Pace {
    /// Arrives at the next key's frame.
    Ease(Ease),
    /// Runs in real time from its key, and may still move after the next key's frame.
    Spring(Spring),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Key {
    pub frame: f64,
    pub value: f64,
    /// Of the move that leaves this key.
    pub pace: Pace,
}

/// A value over time, from one or more keys.
#[derive(Clone, Debug, PartialEq)]
pub struct KeyCurve(Vec<Key>);

impl KeyCurve {
    /// None without keys. Of two keys on one frame the later one counts.
    pub fn new(keys: impl IntoIterator<Item = Key>) -> Option<Self> {
        let mut sorted: Vec<Key> = keys.into_iter().collect();
        sorted.sort_by(|a, b| a.frame.total_cmp(&b.frame));
        let mut kept: Vec<Key> = Vec::with_capacity(sorted.len());
        for key in sorted {
            if kept.last().is_some_and(|last| last.frame == key.frame) {
                kept.pop();
            }
            kept.push(key);
        }
        (!kept.is_empty()).then_some(Self(kept))
    }

    /// By frame, one per frame.
    pub fn keys(&self) -> &[Key] {
        &self.0
    }

    /// The value at a frame. Before the first key and after the last it holds theirs.
    pub fn at(&self, frame: f64, frames_per_second: f64) -> f64 {
        let first = self.0[0];
        if frame <= first.frame {
            return first.value;
        }
        let has_springs = self.0.iter().any(|key| matches!(key.pace, Pace::Spring(_)));
        if has_springs {
            self.sum_of_moves(frame, frames_per_second)
        } else {
            self.between_keys(frame, frames_per_second)
        }
    }

    fn between_keys(&self, frame: f64, frames_per_second: f64) -> f64 {
        let after = self.0.partition_point(|key| key.frame <= frame);
        let from = self.0[after - 1];
        self.0.get(after).map_or(from.value, |to| {
            let share = from.progress(to, frame, frames_per_second);
            mix(from.value, to.value, share)
        })
    }

    /// Every move adds its own step, so one that starts before a spring has settled takes over its
    /// speed.
    fn sum_of_moves(&self, frame: f64, frames_per_second: f64) -> f64 {
        let moves = self.0.iter().zip(&self.0[1..]);
        moves.take_while(|(from, _)| frame > from.frame).fold(
            self.0[0].value,
            |value, (from, to)| {
                let step = to.value - from.value;
                value + step * from.progress(to, frame, frames_per_second)
            },
        )
    }
}

impl Key {
    /// How much of the move to the next key is done at a frame after this one.
    fn progress(&self, next: &Self, frame: f64, frames_per_second: f64) -> f64 {
        let frames = frame - self.frame;
        match self.pace {
            Pace::Spring(spring) => spring.value_at(frames / frames_per_second),
            Pace::Ease(_) if frame >= next.frame => 1.0,
            Pace::Ease(ease) => ease.at(frames / (next.frame - self.frame)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(frame: f64, value: f64, pace: Pace) -> Key {
        Key { frame, value, pace }
    }

    const LINEAR: Pace = Pace::Ease(Ease::Linear);

    #[test]
    fn a_curve_holds_its_ends_and_moves_between() {
        let curve =
            KeyCurve::new([key(20.0, 30.0, LINEAR), key(10.0, 10.0, LINEAR)]).expect("two keys");
        let values = [0.0, 10.0, 15.0, 20.0, 99.0].map(|frame| curve.at(frame, 30.0));
        assert_eq!(values, [10.0, 10.0, 20.0, 30.0, 30.0]);
    }

    #[test]
    fn the_later_of_two_keys_on_a_frame_counts() {
        let curve = KeyCurve::new([key(5.0, 1.0, LINEAR), key(5.0, 2.0, LINEAR)]);
        assert_eq!(curve.expect("a key").at(5.0, 30.0), 2.0);
        assert_eq!(KeyCurve::new([]), None);
    }

    #[test]
    fn a_spring_goes_on_past_the_next_key() {
        let bounce = Pace::Spring(Spring::BOUNCE);
        let curve = KeyCurve::new([key(0.0, 0.0, bounce), key(5.0, 1.0, LINEAR)]);
        let past = curve.expect("two keys").at(8.0, 30.0);
        assert_eq!(past, Spring::BOUNCE.value_at(8.0 / 30.0));
        assert_ne!(past, 1.0);
    }
}
