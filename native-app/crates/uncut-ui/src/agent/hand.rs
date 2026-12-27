//! Where an agent works in the project, and how its pointer gets there.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use uncut_model::Id;

/// What an agent touches and changed in the turn it does now.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Hand {
    /// The latest, oldest first.
    pub stops: Vec<Stop>,
    /// The project's revisions after its edits.
    pub revisions: Vec<u64>,
    /// Its subagents and the critic, while they work.
    pub helpers: Vec<Helper>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Helper {
    pub id: String,
    pub name: String,
    pub at: Option<Whereabouts>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Stop {
    /// Counts up over all turns of an agent.
    pub number: (String, usize),
    pub at: Whereabouts,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Whereabouts {
    Item {
        id: Id,
        part: Part,
        /// Its track and frame, for as long as it isn't there yet.
        until_then: Option<(Option<Id>, f64)>,
    },
    Time(f64, Option<f64>),
    /// It looks at the picture of a stretch.
    Picture(f64, f64),
    Track(Id),
    Words {
        item: Option<Id>,
        media: Option<Id>,
        /// The number of the first one it is about.
        first: Option<usize>,
    },
    /// Stays where it is.
    Same,
    /// Nowhere in the project.
    Away,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Part {
    Start,
    Middle,
    End,
    /// Frames into the item.
    At(f64),
}

const GLIDE: Duration = Duration::from_millis(340);
const GLIDE_WHILE_MORE_WAIT: Duration = Duration::from_millis(250);
const REST: Duration = Duration::from_millis(300);
/// The newest stop shows at the latest this long after it came. Others are left out for that.
const MOST_BEHIND: Duration = Duration::from_millis(1500);

#[derive(Clone, Debug)]
pub struct Leg {
    pub stop: Stop,
    began: Instant,
    takes: Duration,
}

/// From 0 to 1, slower towards the end.
fn slowing(began: Instant, takes: Duration, now: Instant) -> f32 {
    if takes.is_zero() {
        return 1.0;
    }
    let part = now.duration_since(began).as_secs_f32() / takes.as_secs_f32();
    1.0 - (1.0 - part.min(1.0)).powi(3)
}

/// How far a helper's pointer is that set out then.
pub fn helper_progress(began: Instant, now: Instant, jumps: bool) -> f32 {
    slowing(began, if jumps { Duration::ZERO } else { GLIDE }, now)
}

impl Leg {
    /// How far along it is.
    pub fn progress(&self, now: Instant) -> f32 {
        slowing(self.began, self.takes, now)
    }

    fn ends(&self) -> Instant {
        self.began + self.takes + REST
    }
}

/// The way of one pointer through the stops of its agent.
#[derive(Debug, Default)]
pub struct Glide {
    last: Option<(String, usize)>,
    waiting: VecDeque<(Stop, Instant)>,
    pub leg: Option<Leg>,
}

impl Glide {
    pub fn take(&mut self, stops: &[Stop], now: Instant) {
        let seen = self.last.as_ref();
        let known = stops.iter().rposition(|stop| Some(&stop.number) == seen);
        let fresh = &stops[known.map_or(0, |at| at + 1)..];
        self.waiting
            .extend(fresh.iter().map(|stop| (stop.clone(), now)));
        if let Some(stop) = stops.last() {
            self.last = Some(stop.number.clone());
        }
    }

    /// Whether the pointer sets out for another stop.
    pub fn go_on(&mut self, now: Instant, jumps: bool) -> bool {
        if self.leg.as_ref().is_some_and(|leg| now < leg.ends()) {
            return false;
        }
        let takes = |waiting: usize| match waiting {
            _ if jumps => Duration::ZERO,
            0 | 1 => GLIDE,
            _ => GLIDE_WHILE_MORE_WAIT,
        };
        while let Some((_, came)) = self.waiting.back().filter(|_| self.waiting.len() > 1) {
            let count = self.waiting.len();
            let arrives = now + takes(count) * count as u32 + REST * (count as u32 - 1);
            if arrives <= *came + MOST_BEHIND {
                break;
            }
            self.waiting.pop_front();
        }
        let takes = takes(self.waiting.len());
        let Some((stop, _)) = self.waiting.pop_front() else {
            return false;
        };
        self.leg = Some(Leg {
            stop,
            began: now,
            takes,
        });
        true
    }

    pub fn is_gliding(&self, now: Instant) -> bool {
        self.leg.as_ref().is_some_and(|leg| leg.progress(now) < 1.0)
    }

    /// When it sets out again, if a stop waits.
    pub fn next(&self) -> Option<Instant> {
        let leg = self.leg.as_ref()?;
        (!self.waiting.is_empty()).then(|| leg.ends())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pointer_leaves_stops_out_to_keep_up_with_its_agent() {
        let stop = |number| Stop {
            number: ("turn".to_string(), number),
            at: Whereabouts::Time(number as f64, None),
        };
        let stops: Vec<Stop> = (1..=12).map(stop).collect();
        let began = Instant::now();
        let mut glide = Glide::default();
        glide.take(&stops, began);
        let mut now = began;
        let mut visited = Vec::new();
        loop {
            if glide.go_on(now, false) {
                visited.push(glide.leg.as_ref().unwrap().stop.number.1);
            }
            match glide.next() {
                Some(next) => now = next,
                None => break,
            }
        }
        assert_eq!(visited.last(), Some(&12));
        assert!(visited.len() > 1 && visited.len() < 12, "{visited:?}");
        assert!(now <= began + MOST_BEHIND);
        glide.take(&stops, now);
        assert!(!glide.go_on(now + REST * 4, false));
    }
}
