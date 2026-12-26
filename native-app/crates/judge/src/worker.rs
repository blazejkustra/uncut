use std::cell::RefCell;
use std::panic::{AssertUnwindSafe, catch_unwind, set_hook};
use std::sync::Once;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::thread;
use std::time::Duration;

use anyhow::{Result, anyhow, bail};

const TIME_LIMIT: Duration = Duration::from_secs(10);

type Job = Box<dyn FnOnce() + Send>;

/// Runs one job at a time on a thread of its own, so that a panic or an endless loop is an answer.
#[derive(Default)]
pub struct Worker {
    jobs: RefCell<Option<Sender<Job>>>,
}

impl Worker {
    pub fn run<T: Send + 'static>(&self, job: impl FnOnce() -> T + Send + 'static) -> Result<T> {
        let (answer, answers) = channel();
        self.send(Box::new(move || {
            let _ = answer.send(catch_unwind(AssertUnwindSafe(job)));
        }))?;
        match answers.recv_timeout(TIME_LIMIT) {
            Ok(Ok(value)) => Ok(value),
            Ok(Err(panic)) => Err(anyhow!("panic: {}", panic_text(panic.as_ref()))),
            Err(RecvTimeoutError::Timeout) => {
                self.jobs.replace(None);
                bail!("no answer in {} s", TIME_LIMIT.as_secs())
            }
            Err(RecvTimeoutError::Disconnected) => bail!("the worker stopped"),
        }
    }

    fn send(&self, job: Job) -> Result<()> {
        let mut jobs = self.jobs.borrow_mut();
        let jobs = jobs.get_or_insert_with(start);
        jobs.send(job).map_err(|_| anyhow!("the worker stopped"))
    }
}

fn start() -> Sender<Job> {
    static QUIET_PANICS: Once = Once::new();
    QUIET_PANICS.call_once(|| set_hook(Box::new(|_| {})));
    let (jobs, queue): (Sender<Job>, Receiver<Job>) = channel();
    thread::spawn(move || queue.into_iter().for_each(|job| job()));
    jobs
}

fn panic_text(panic: &(dyn std::any::Any + Send)) -> String {
    let text = panic.downcast_ref::<&str>().map(ToString::to_string);
    text.or_else(|| panic.downcast_ref::<String>().cloned())
        .unwrap_or_else(|| "without a text".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_panic_is_an_error_and_the_next_job_runs() {
        let worker = Worker::default();
        let failed = worker.run(|| -> u8 { panic!("broken {}", 1) });
        assert_eq!(failed.unwrap_err().to_string(), "panic: broken 1");
        assert_eq!(worker.run(|| 7).unwrap(), 7);
    }
}
