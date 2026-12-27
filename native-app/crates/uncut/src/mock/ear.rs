//! Every sound lasts two seconds and is silent. One with "broken" in its id can't be read.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use uncut_ui::host::{Ear, Hearing, TellHearing};

const SECONDS: f64 = 2.0;

#[derive(Default)]
pub struct Clock {
    turn: Arc<AtomicU64>,
    since: Mutex<Option<Instant>>,
}

impl Clock {
    fn restart(&self, since: Option<Instant>) -> u64 {
        *self.since.lock().unwrap_or_else(PoisonError::into_inner) = since;
        self.turn.fetch_add(1, Ordering::AcqRel) + 1
    }
}

impl Ear for Clock {
    fn hear(&self, sound: &str, tell: TellHearing) {
        let turn = self.restart(Some(Instant::now()));
        if sound.contains("broken") {
            tell(Hearing::Failed("This sound can't be read.".into()));
            return;
        }
        tell(Hearing::Plays { seconds: SECONDS });
        let now = Arc::clone(&self.turn);
        thread::spawn(move || {
            thread::sleep(Duration::from_secs_f64(SECONDS));
            if now.load(Ordering::Acquire) == turn {
                tell(Hearing::Ended);
            }
        });
    }

    fn hush(&self) {
        self.restart(None);
    }

    fn heard(&self) -> Option<f64> {
        let since = *self.since.lock().unwrap_or_else(PoisonError::into_inner);
        Some(since?.elapsed().as_secs_f64())
    }

    fn outline(&self, _: &str, slices: usize) -> Option<Vec<f32>> {
        let wave = |slice: usize| 0.35 + 0.65 * (slice as f32 * 0.7).sin().abs();
        Some((0..slices).map(wave).collect())
    }
}
