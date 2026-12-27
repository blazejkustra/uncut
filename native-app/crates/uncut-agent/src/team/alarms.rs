//! Things that have to happen at a time. Nothing runs while none is set.

use std::time::Instant;

use crate::session::SessionId;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Alarm {
    /// Live text is shown a few times a second at most.
    Publish,
    /// A session has had no turn for long.
    Idle(SessionId),
    /// A program that should have ended.
    Kill(SessionId),
    /// A program that should have said that it is ready.
    Handshake(SessionId),
    /// A turn that should have stopped.
    Interrupt(SessionId),
    /// A card that waited long enough.
    Card(String),
    /// An outside agent that has called nothing for a while.
    Outside,
}

#[derive(Debug, Default)]
pub(super) struct Alarms(Vec<(Instant, Alarm)>);

impl Alarms {
    /// In the place of the same alarm at another time.
    pub fn set(&mut self, at: Instant, alarm: Alarm) {
        self.cancel(&alarm);
        self.0.push((at, alarm));
    }

    pub fn is_set(&self, alarm: &Alarm) -> bool {
        self.0.iter().any(|(_, set)| set == alarm)
    }

    pub fn cancel(&mut self, alarm: &Alarm) {
        self.0.retain(|(_, set)| set != alarm);
    }

    pub fn next(&self) -> Option<Instant> {
        self.0.iter().map(|(at, _)| *at).min()
    }

    pub fn take_due(&mut self, now: Instant) -> Option<Alarm> {
        let due = self.0.iter().enumerate().filter(|(_, (at, _))| *at <= now);
        let (first, _) = due.min_by_key(|(_, (at, _))| *at)?;
        Some(self.0.swap_remove(first).1)
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    #[test]
    fn alarms_ring_in_order_and_once() {
        let now = Instant::now();
        let mut alarms = Alarms::default();
        alarms.set(now + Duration::from_secs(9), Alarm::Idle(1));
        alarms.set(now + Duration::from_secs(1), Alarm::Kill(1));
        alarms.set(now, Alarm::Idle(1));
        assert_eq!(alarms.next(), Some(now));
        assert_eq!(alarms.take_due(now), Some(Alarm::Idle(1)));
        assert_eq!(alarms.take_due(now), None);
        assert_eq!(
            alarms.take_due(now + Duration::from_secs(2)),
            Some(Alarm::Kill(1))
        );
        assert_eq!(alarms.next(), None);
    }
}
