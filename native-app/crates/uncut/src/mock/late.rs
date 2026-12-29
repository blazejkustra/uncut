//! Answers that come late, in the order they were asked for.

use std::sync::mpsc::{Sender, channel};
use std::thread;
use std::time::{Duration, Instant};

type Job = (Instant, Box<dyn FnOnce() + Send>);

#[derive(Clone)]
pub struct Late(Sender<Job>);

impl Default for Late {
    fn default() -> Self {
        let (send, jobs) = channel::<Job>();
        thread::spawn(move || {
            for (due, job) in jobs {
                thread::sleep(due.saturating_duration_since(Instant::now()));
                job();
            }
        });
        Self(send)
    }
}

impl Late {
    pub fn after(&self, time: Duration, job: impl FnOnce() + Send + 'static) {
        self.0.send((Instant::now() + time, Box::new(job))).ok();
    }
}
