//! How many searches a source takes. Uncut stops before the source has to refuse.

use std::collections::VecDeque;

use uncut_protocol::{LibraryLimit, LibrarySource, LimitScope};
use uncut_store::iso;

pub const MINUTE: i64 = 60_000;
const HOUR: i64 = 60 * MINUTE;
const DAY: i64 = 24 * HOUR;

/// Until when nothing is asked, in milliseconds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limit {
    pub scope: LimitScope,
    pub until: i64,
}

impl Limit {
    pub fn shown(self) -> LibraryLimit {
        LibraryLimit {
            scope: self.scope,
            until: iso(self.until),
        }
    }
}

/// What an answer said about the searches that are left.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Report {
    pub minute: Option<f64>,
    pub day: Option<f64>,
    /// In seconds.
    pub retry_after: Option<f64>,
    pub is_refused: bool,
}

pub struct Limiter {
    per_minute: usize,
    per_day: usize,
    sent: VecDeque<i64>,
    stopped: Option<Limit>,
}

impl Limiter {
    pub fn new(per_minute: usize, per_day: usize) -> Self {
        Self {
            per_minute,
            per_day,
            sent: VecDeque::new(),
            stopped: None,
        }
    }

    /// As the sources write it for programs that name no user.
    pub fn of(source: LibrarySource) -> Self {
        match source {
            LibrarySource::Openverse => Self::new(20, 200),
            LibrarySource::Freesound => Self::new(60, 2000),
        }
    }

    pub fn limit(&mut self, now: i64) -> Option<Limit> {
        self.stopped = self.stopped.filter(|limit| limit.until > now);
        if self.stopped.is_some() {
            return self.stopped;
        }
        while self.sent.front().is_some_and(|sent| now - sent >= DAY) {
            self.sent.pop_front();
        }
        if self.sent.len() >= self.per_day {
            return Some(Limit {
                scope: LimitScope::Day,
                until: self.sent.front()? + DAY,
            });
        }
        let mut in_minute = self.sent.iter().filter(|sent| now - *sent < MINUTE);
        let first = *in_minute.next()?;
        (in_minute.count() + 1 >= self.per_minute).then_some(Limit {
            scope: LimitScope::Minute,
            until: first + MINUTE,
        })
    }

    /// Counts a request that is about to go out, or tells why it may not.
    pub fn take(&mut self, now: i64) -> Result<(), Limit> {
        match self.limit(now) {
            Some(limit) => Err(limit),
            None => {
                self.sent.push_back(now);
                Ok(())
            }
        }
    }

    pub fn report(&mut self, said: Report, now: i64) {
        let is_day_over = said.day.is_some_and(|day| {
            day == 0.0 || (said.is_refused && said.minute != Some(0.0) && day < 0.0)
        });
        if is_day_over {
            self.stopped = Some(Limit {
                scope: LimitScope::Day,
                until: (now.div_euclid(DAY) + 1) * DAY,
            });
        } else if said.minute == Some(0.0) || said.is_refused {
            let asked = said.retry_after.filter(|seconds| *seconds > 0.0);
            let wait = asked.map_or(MINUTE, |seconds| ((seconds * 1000.0) as i64).min(DAY));
            let scope = if wait > HOUR {
                LimitScope::Day
            } else {
                LimitScope::Minute
            };
            self.stopped = Some(Limit {
                scope,
                until: now + wait,
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOON: i64 = 1_792_065_600_000;

    #[test]
    fn it_stops_after_as_many_as_a_minute_and_a_day_take() {
        let mut limiter = Limiter::new(2, 3);
        assert_eq!(limiter.take(NOON), Ok(()));
        assert_eq!(limiter.take(NOON + 1), Ok(()));
        let limit = limiter.take(NOON + 2).unwrap_err();
        assert_eq!(
            (limit.scope, limit.until),
            (LimitScope::Minute, NOON + MINUTE)
        );
        assert_eq!(limiter.take(NOON + MINUTE + 1), Ok(()));
        let limit = limiter.take(NOON + MINUTE + 2).unwrap_err();
        assert_eq!((limit.scope, limit.until), (LimitScope::Day, NOON + DAY));
        assert_eq!(limiter.take(NOON + DAY + 1), Ok(()));
    }

    #[test]
    fn it_believes_what_the_source_says_is_left() {
        let mut limiter = Limiter::new(20, 200);
        let nothing_today = Report {
            minute: Some(5.0),
            day: Some(0.0),
            ..Report::default()
        };
        limiter.report(nothing_today, NOON);
        let limit = limiter.limit(NOON).unwrap();
        assert_eq!(limit.shown().until, "2026-10-16T00:00:00.000Z");
        assert_eq!(limit.scope, LimitScope::Day);

        let refused = |seconds| Report {
            retry_after: seconds,
            is_refused: true,
            ..Report::default()
        };
        let wait = |seconds| {
            let mut limiter = Limiter::new(20, 200);
            limiter.report(refused(seconds), NOON);
            limiter
                .limit(NOON)
                .map(|limit| (limit.scope, limit.until - NOON))
        };
        assert_eq!(wait(Some(42.0)), Some((LimitScope::Minute, 42_000)));
        assert_eq!(wait(None), Some((LimitScope::Minute, MINUTE)));
        assert_eq!(wait(Some(7200.0)), Some((LimitScope::Day, 2 * HOUR)));
        assert_eq!(wait(Some(1e12)), Some((LimitScope::Day, DAY)));
    }
}
