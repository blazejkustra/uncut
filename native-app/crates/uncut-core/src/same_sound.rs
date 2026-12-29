//! Two recordings of the same thing, and how their times go together.

/// Where the second `t` of one recording is in another that heard the same: at
/// `t + offset + pace * t`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SameSound {
    pub offset: f64,
    /// How much longer a second takes on the clock of the other recorder, in seconds. 0 when they
    /// run alike as far as can be heard.
    pub pace: f64,
}

impl SameSound {
    pub fn at(self, seconds: f64) -> f64 {
        seconds + self.offset + self.pace * seconds
    }

    /// Seen from the other recording.
    pub fn turned(self) -> Self {
        let pace = 1.0 / (1.0 + self.pace) - 1.0;
        Self {
            offset: -self.offset * (1.0 + pace),
            pace,
        }
    }

    /// Seen from a third recording, whose times go with those of the other one like `next`.
    pub fn then(self, next: Self) -> Self {
        Self {
            offset: next.at(self.offset),
            pace: (1.0 + self.pace) * (1.0 + next.pace) - 1.0,
        }
    }
}
