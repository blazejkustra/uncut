//! When the render thread runs.

use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::time::Duration;

use uncut_audio::HostTime;

/// Decides when the render thread runs. A display link on the Mac, a timer in tests.
pub trait Pacer: Send {
    /// First call on the render thread. Sets its priority.
    fn enter(&mut self);
    /// Ticks from now on, until `rest`.
    fn run(&mut self);
    /// No ticks and no wakeups. `wait` returns only through the waker.
    fn rest(&mut self);
    /// Blocks.
    fn wait(&mut self) -> Tick;
    /// Ends a `wait` from any thread, also one that starts later.
    fn waker(&self) -> Arc<dyn Fn() + Send + Sync>;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tick {
    /// Draw for the moment this frame reaches the screen.
    Draw(HostTime),
    Woken,
}

pub fn timer_pacer(frames_per_second: f64) -> Box<dyn Pacer> {
    Box::new(TimerPacer {
        period: 1.0 / frames_per_second,
        next: None,
        bell: Arc::default(),
    })
}

struct TimerPacer {
    period: f64,
    /// `None` at rest.
    next: Option<HostTime>,
    bell: Arc<Bell>,
}

#[derive(Default)]
struct Bell {
    rung: Mutex<bool>,
    heard: Condvar,
}

impl Bell {
    fn ring(&self) {
        *self.rung.lock().unwrap_or_else(PoisonError::into_inner) = true;
        self.heard.notify_one();
    }

    /// Whether it rang before the time was up. No limit means for ever.
    fn wait(&self, limit: Option<Duration>) -> bool {
        let rung = self.rung.lock().unwrap_or_else(PoisonError::into_inner);
        let is_silent = |rung: &mut bool| !*rung;
        let mut rung = match limit {
            None => self
                .heard
                .wait_while(rung, is_silent)
                .unwrap_or_else(PoisonError::into_inner),
            Some(limit) => {
                self.heard
                    .wait_timeout_while(rung, limit, is_silent)
                    .unwrap_or_else(PoisonError::into_inner)
                    .0
            }
        };
        std::mem::take(&mut *rung)
    }
}

impl Pacer for TimerPacer {
    fn enter(&mut self) {}

    fn run(&mut self) {
        self.next
            .get_or_insert_with(|| HostTime::now().after(self.period));
    }

    fn rest(&mut self) {
        self.next = None;
    }

    fn wait(&mut self) -> Tick {
        let Some(next) = self.next else {
            self.bell.wait(None);
            return Tick::Woken;
        };
        let left = next.0.saturating_sub(HostTime::now().0);
        if self.bell.wait(Some(Duration::from_nanos(left))) {
            return Tick::Woken;
        }
        let late = HostTime::now().0.saturating_sub(next.0) as f64 / 1e9;
        let missed = (late / self.period).floor();
        let shown = next.after((missed + 1.0) * self.period);
        self.next = Some(shown);
        Tick::Draw(shown)
    }

    fn waker(&self) -> Arc<dyn Fn() + Send + Sync> {
        let bell = Arc::clone(&self.bell);
        Arc::new(move || bell.ring())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_timer_ticks_for_the_next_frame_and_rests_until_woken() {
        let mut pacer = timer_pacer(100.0);
        pacer.run();
        let ticks: Vec<_> = (0..3).map(|_| pacer.wait()).collect();
        for tick in ticks {
            let Tick::Draw(shown) = tick else {
                panic!("nobody woke it");
            };
            assert!(shown.0 > 0);
        }
        pacer.rest();
        let wake = pacer.waker();
        wake();
        assert_eq!(pacer.wait(), Tick::Woken);
        let sleeper = std::thread::spawn(move || pacer.wait());
        std::thread::sleep(Duration::from_millis(30));
        assert!(!sleeper.is_finished());
        wake();
        assert_eq!(sleeper.join().unwrap(), Tick::Woken);
    }
}
