//! A stream that is opened again when the display that carried it goes away.

use std::thread::{self, JoinHandle};
use std::time::Duration;

use crossbeam_channel::{Receiver, RecvTimeoutError, Sender, bounded, select};
use uncut_media::capture::CaptureProblem;
use uncut_media::trouble;

use super::{Arrival, Running};

/// While displays come and go, macOS may list none for a moment.
const TRIES: u32 = 10;
const NEXT_TRY: Duration = Duration::from_millis(500);

/// Hears why the stream stopped.
pub type Stopped = Sender<CaptureProblem>;

struct Lasting {
    /// Dropped to end the thread.
    over: Option<Sender<()>>,
    thread: Option<JoinHandle<()>>,
}

impl Drop for Lasting {
    fn drop(&mut self) {
        self.over = None;
        if let Some(thread) = self.thread.take() {
            thread.join().ok();
        }
    }
}

/// `open` opens the stream wherever it can be now.
pub fn keep_open(
    open: impl Fn(Stopped) -> Result<Running, CaptureProblem> + Send + 'static,
    arrivals: Sender<Arrival>,
) -> Result<Running, CaptureProblem> {
    let mut stream = Stream::open(&open)?;
    let (over, is_over) = bounded(0);
    let run = move || {
        loop {
            let problem = select! {
                recv(is_over) -> _ => return,
                recv(stream.stopped) -> problem => problem,
            };
            drop(stream);
            let again = match problem {
                Ok(CaptureProblem::Gone(_)) => open_again(&open, &is_over),
                Ok(problem) => Err(problem),
                Err(_) => return,
            };
            stream = match again {
                Ok(stream) => stream,
                Err(problem) => {
                    arrivals.try_send(Arrival::Ended(problem)).ok();
                    return;
                }
            };
        }
    };
    let thread = thread::Builder::new().name("uncut-lasting".into());
    let failed = |error| CaptureProblem::Failed(trouble::sentence(&error));
    Ok(Box::new(Lasting {
        over: Some(over),
        thread: Some(thread.spawn(run).map_err(failed)?),
    }))
}

struct Stream {
    _running: Running,
    stopped: Receiver<CaptureProblem>,
}

impl Stream {
    fn open(
        open: &impl Fn(Stopped) -> Result<Running, CaptureProblem>,
    ) -> Result<Self, CaptureProblem> {
        let (tell, stopped) = bounded(1);
        Ok(Self {
            _running: open(tell)?,
            stopped,
        })
    }
}

fn open_again(
    open: &impl Fn(Stopped) -> Result<Running, CaptureProblem>,
    is_over: &Receiver<()>,
) -> Result<Stream, CaptureProblem> {
    let mut again = Stream::open(open);
    for _ in 1..TRIES {
        if again.is_ok() || is_over.recv_timeout(NEXT_TRY) != Err(RecvTimeoutError::Timeout) {
            break;
        }
        again = Stream::open(open);
    }
    again
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use crossbeam_channel::unbounded;

    use super::*;

    const LONG: Duration = Duration::from_secs(8);

    type Opened = Receiver<(&'static str, Stopped)>;

    /// The displays there are, and the stream each opening gave.
    fn opener(
        displays: Vec<&'static str>,
    ) -> (
        impl Fn(Stopped) -> Result<Running, CaptureProblem> + Send + 'static,
        Opened,
    ) {
        let (tell, opened) = unbounded();
        let displays = Arc::new(Mutex::new(displays.into_iter()));
        let open = move |stopped: Stopped| {
            let display = displays.lock().unwrap().next();
            let display = display.ok_or(CaptureProblem::Failed("No display.".into()))?;
            tell.send((display, stopped)).unwrap();
            Ok(Box::new(()) as Running)
        };
        (open, opened)
    }

    fn gone() -> CaptureProblem {
        CaptureProblem::Gone("The screen or window".into())
    }

    #[test]
    fn a_stream_goes_on_with_the_next_display_until_none_is_left() {
        let (open, opened) = opener(vec!["first", "second"]);
        let (sent, arrivals) = unbounded();
        let _stream = keep_open(open, sent).unwrap();
        let (_, stopped) = opened.recv().unwrap();
        stopped.send(gone()).unwrap();
        let (display, stopped) = opened.recv_timeout(LONG).unwrap();
        assert_eq!(display, "second");
        assert!(arrivals.is_empty());
        stopped.send(gone()).unwrap();
        let Ok(Arrival::Ended(problem)) = arrivals.recv_timeout(LONG) else {
            panic!("nobody said that it ended");
        };
        assert_eq!(problem.to_string(), "No display.");
    }

    #[test]
    fn a_stream_that_the_user_stopped_stays_stopped() {
        let (open, opened) = opener(vec!["first", "second"]);
        let (sent, arrivals) = unbounded();
        let _stream = keep_open(open, sent).unwrap();
        let stop = CaptureProblem::Failed("Stopped in the menu bar.".into());
        opened.recv().unwrap().1.send(stop.clone()).unwrap();
        let told = arrivals.recv_timeout(LONG);
        assert!(matches!(told, Ok(Arrival::Ended(problem)) if problem == stop));
        assert!(opened.is_empty());
    }
}
