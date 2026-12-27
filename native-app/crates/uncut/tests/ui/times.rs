//! Where the time of a scenario goes: `UNCUT_TIMES` names a file that gets a line for each app.

use std::collections::BTreeMap;
use std::io::Write as _;
use std::time::{Duration, Instant};

pub struct Times {
    began: Instant,
    started: Duration,
    orders: BTreeMap<String, (usize, Duration)>,
}

impl Times {
    pub fn new() -> Self {
        Self {
            began: Instant::now(),
            started: Duration::ZERO,
            orders: BTreeMap::new(),
        }
    }

    pub fn has_started(&mut self) {
        self.started = self.began.elapsed();
    }

    pub fn add(&mut self, order: &str, took: Duration) {
        let entry = self.orders.entry(order.to_string()).or_default();
        entry.0 += 1;
        entry.1 += took;
    }
}

impl Drop for Times {
    fn drop(&mut self) {
        let Some(path) = std::env::var_os("UNCUT_TIMES") else {
            return;
        };
        let whole = self.began.elapsed().as_millis();
        let thread = std::thread::current();
        let name = thread.name().unwrap_or("?");
        let mut line = format!("{whole}\t{name}\tstart {}", self.started.as_millis());
        for (order, (count, took)) in &self.orders {
            line += &format!("\t{order} {count}x {}", took.as_millis());
        }
        let file = std::fs::File::options()
            .create(true)
            .append(true)
            .open(path);
        if let Ok(mut file) = file {
            writeln!(file, "{line}").ok();
        }
    }
}
