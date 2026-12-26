//! How much the agent may spend on the user's keys. The estimate counts from before the request,
//! so that two calls at once can't both pass the limit.

use uncut_compat::number::{parse, to_fixed};

/// An estimate above this many dollars waits for the user's answer.
pub const ASK_ABOVE: f64 = 1.0;
/// The most one turn may spend.
pub const MOST_PER_TURN: f64 = 10.0;

/// "$0.05".
pub fn dollars(amount: f64) -> String {
    format!("${}", to_fixed(amount, 2))
}

/// To a tenth of a cent.
pub fn rounded(amount: f64) -> f64 {
    parse(&to_fixed(amount, 3))
}

/// What a turn has spent, in dollars.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Spend {
    /// By turns that this one goes on from, whose limit it shares.
    pub before: Option<f64>,
    pub now: f64,
}

/// Part of the spend until the real cost is known.
#[must_use]
#[derive(Debug, PartialEq)]
pub struct Reserved {
    estimate: f64,
}

impl Spend {
    fn all(&self) -> f64 {
        self.before.unwrap_or_default() + self.now
    }

    pub fn needs_an_answer(estimate: f64) -> bool {
        estimate > ASK_ABOVE
    }

    /// Why the estimate is too much, or nothing.
    pub fn refusal(&self, estimate: f64) -> Option<String> {
        let is_over = estimate > 0.0 && self.all() + estimate > MOST_PER_TURN;
        is_over.then(|| {
            let whose = if self.before.is_some() {
                "session"
            } else {
                "turn"
            };
            format!(
                "That would take this {whose} past {} of estimated spend ({} so far). Nothing was \
                 generated; the user can generate more from the Generate tab.",
                dollars(MOST_PER_TURN),
                dollars(self.all())
            )
        })
    }

    pub fn reserve(&mut self, estimate: f64) -> Result<Reserved, String> {
        if let Some(refusal) = self.refusal(estimate) {
            return Err(refusal);
        }
        self.now = rounded(self.now + estimate);
        Ok(Reserved { estimate })
    }

    /// The real cost takes the place of the estimate.
    pub fn settle(&mut self, reserved: Reserved, cost: f64) {
        self.now = rounded((self.now - reserved.estimate + cost).max(0.0));
    }

    /// After a failure. Once a request went out the service may have billed it.
    pub fn give_back(&mut self, reserved: Reserved, was_sent: bool) {
        if !was_sent {
            self.settle(reserved, 0.0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_turn_stops_at_its_limit() {
        let mut spend = Spend::default();
        for _ in 0..3 {
            let reserved = spend.reserve(3.2).unwrap();
            spend.settle(reserved, 3.2);
        }
        assert_eq!(spend.now, 9.6);
        assert_eq!(
            spend.reserve(0.5).unwrap_err(),
            "That would take this turn past $10.00 of estimated spend ($9.60 so far). Nothing was \
             generated; the user can generate more from the Generate tab."
        );
        assert!(spend.reserve(0.4).is_ok());
        assert!(spend.reserve(0.0).is_ok());
    }

    #[test]
    fn an_estimate_counts_while_the_request_runs() {
        let mut spend = Spend::default();
        let first = spend.reserve(6.0).unwrap();
        assert!(spend.reserve(6.0).is_err());
        spend.give_back(first, false);
        assert_eq!(spend.now, 0.0);
        let second = spend.reserve(6.0).unwrap();
        spend.give_back(second, true);
        assert_eq!(spend.now, 6.0);
    }

    #[test]
    fn a_session_shares_one_limit() {
        let mut spend = Spend {
            before: Some(9.0),
            now: 0.0,
        };
        assert!(
            spend
                .reserve(2.0)
                .unwrap_err()
                .contains("this session past $10.00")
        );
        assert!(!Spend::needs_an_answer(1.0) && Spend::needs_an_answer(1.6));
    }
}
