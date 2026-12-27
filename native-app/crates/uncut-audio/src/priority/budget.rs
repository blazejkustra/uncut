use std::time::Duration;

/// Of one processor, in the long run.
pub const SHARE: f64 = 0.2;
/// The most in a row: what a share of 100 ms is.
const MOST: Duration = Duration::from_millis(20);
/// What has to be there again before the thread is urgent once more.
const ENOUGH: Duration = Duration::from_millis(10);
/// What is kept for work that has to be done at once.
const KEPT: Duration = Duration::from_millis(5);

/// The processor time that a thread may take before all others. Whatever a project asks of it, the
/// rest of the computer goes on.
#[derive(Debug)]
pub struct Budget {
    /// In seconds. Below zero after work that took more than there was.
    left: f64,
    is_spent: bool,
}

impl Default for Budget {
    fn default() -> Self {
        Self {
            left: MOST.as_secs_f64(),
            is_spent: false,
        }
    }
}

impl Budget {
    /// Whether the thread may be urgent after it has worked for `used` of the last `passed`. What it
    /// does as an ordinary one costs nothing.
    pub fn allows(&mut self, passed: Duration, used: Duration) -> bool {
        let earned = passed.as_secs_f64() * SHARE;
        let used = if self.is_spent { Duration::ZERO } else { used };
        self.left = (self.left + earned - used.as_secs_f64()).min(MOST.as_secs_f64());
        self.is_spent = if self.is_spent {
            self.left < ENOUGH.as_secs_f64()
        } else {
            self.left <= 0.0
        };
        !self.is_spent
    }

    /// Whether there is time for work that can wait. An ordinary thread always has it.
    pub fn has_spare(&self) -> bool {
        self.is_spent || self.left > KEPT.as_secs_f64()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BLOCK: Duration = Duration::from_millis(1);

    /// Urgent time in a row and altogether, of a thread that never rests for `blocks` blocks.
    fn urgent_time(blocks: u32) -> (Duration, Duration) {
        let mut budget = Budget::default();
        let (mut in_a_row, mut longest, mut whole) = (BLOCK, BLOCK, BLOCK);
        for _ in 0..blocks {
            if budget.allows(BLOCK, BLOCK) {
                in_a_row += BLOCK;
                whole += BLOCK;
            } else {
                in_a_row = Duration::ZERO;
            }
            longest = longest.max(in_a_row);
        }
        (longest, whole)
    }

    #[test]
    fn work_without_a_rest_keeps_to_its_share() {
        let (longest, whole) = urgent_time(10_000);
        assert!(longest <= Duration::from_millis(26), "{longest:?} in a row");
        assert!(whole <= Duration::from_millis(2100), "{whole:?} of 10 s");
    }

    #[test]
    fn a_light_mix_stays_urgent() {
        let mut budget = Budget::default();
        let refill = |budget: &mut Budget| {
            (0..5).all(|_| budget.allows(BLOCK, BLOCK))
                && budget.allows(Duration::from_millis(45), Duration::ZERO)
        };
        assert!((0..100).all(|_| refill(&mut budget)));
    }

    #[test]
    fn work_that_can_wait_never_takes_the_urgency_away() {
        let mut budget = Budget::default();
        let mut is_urgent = true;
        for _ in 0..100 {
            is_urgent &= budget.allows(BLOCK, BLOCK);
            while budget.has_spare() && is_urgent {
                is_urgent &= budget.allows(BLOCK, BLOCK);
            }
            is_urgent &= budget.allows(BLOCK * 7, Duration::ZERO);
        }
        assert!(is_urgent);
    }

    #[test]
    fn a_thread_that_was_too_busy_is_urgent_again_after_a_rest() {
        let mut budget = Budget::default();
        assert!(!budget.allows(BLOCK * 100, BLOCK * 100));
        assert!(!budget.allows(Duration::from_millis(300), Duration::ZERO));
        assert!(budget.allows(Duration::from_millis(60), Duration::ZERO));
    }
}
