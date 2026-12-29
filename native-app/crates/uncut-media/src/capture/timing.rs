/// Which moments of the computer's clock a take holds, and where in it they are. In seconds.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Timing {
    /// From and to. The last one has no end while the take runs.
    stretches: Vec<(f64, Option<f64>)>,
}

impl Timing {
    /// Begins the take, or goes on after a pause.
    pub fn run(&mut self, now: f64) {
        if !self.is_running() {
            self.stretches.push((now, None));
        }
    }

    pub fn hold(&mut self, now: f64) {
        if let Some((from, to @ None)) = self.stretches.last_mut() {
            *to = Some(now.max(*from));
        }
    }

    pub fn is_running(&self) -> bool {
        matches!(self.stretches.last(), Some((_, None)))
    }

    pub fn has_begun(&self) -> bool {
        !self.stretches.is_empty()
    }

    /// How much of the take lies before this moment.
    pub fn until(&self, now: f64) -> f64 {
        let lengths = self.stretches.iter().map(|(from, to)| {
            let to = to.map_or(now, |to| to.min(now));
            (to - from).max(0.0)
        });
        lengths.sum()
    }

    /// The parts of [from, to) that belong to the take: when they start, how long they are, and
    /// where in the take they start.
    pub fn parts_of(&self, from: f64, to: f64) -> Vec<(f64, f64, f64)> {
        let mut before = 0.0;
        let mut parts = Vec::new();
        for (start, end) in &self.stretches {
            let end = end.unwrap_or(f64::INFINITY);
            let (first, last) = (from.max(*start), to.min(end));
            if last > first {
                parts.push((first, last - first, before + first - start));
            }
            before += end - start;
        }
        parts
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pause_is_left_out_of_the_take() {
        let mut timing = Timing::default();
        assert_eq!(timing.until(50.0), 0.0);
        timing.run(100.0);
        timing.hold(103.0);
        assert_eq!(timing.until(110.0), 3.0);
        timing.run(110.0);
        assert_eq!(timing.until(112.0), 5.0);
        assert_eq!(
            timing.parts_of(99.0, 111.0),
            [(100.0, 3.0, 0.0), (110.0, 1.0, 3.0)]
        );
    }
}
