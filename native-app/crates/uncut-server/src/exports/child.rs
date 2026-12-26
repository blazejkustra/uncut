//! The parent's end of an export process.

use std::ffi::OsStr;
use std::io::{self, BufRead, BufReader, Write};
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use crossbeam_channel::{Receiver, RecvTimeoutError, bounded};
use uncut_engine::clean_up_after;
use uncut_media::Cancel;
use uncut_media::tools::tool_environment;

use super::order::{Told, WorkOrder};
use super::worker::ARGUMENT;

const CANCEL_CHECK: Duration = Duration::from_millis(50);
/// It cleans up after itself in this time, or is killed.
const TIME_TO_STOP: Duration = Duration::from_secs(5);

/// Runs an export to its end. `news` gets what happens on the way, and the last word is the answer.
pub(super) fn run(
    program: &Path,
    tools_path: &OsStr,
    order: &WorkOrder,
    cancel: &Cancel,
    mut news: impl FnMut(Told),
) -> Told {
    let mut worker = match Worker::start(program, tools_path, order) {
        Ok(worker) => worker,
        Err(error) => {
            let message = format!("The export couldn't start: {error}");
            return Told::Failed { message };
        }
    };
    let last = worker.listen(cancel, &mut news);
    drop(worker);
    last.unwrap_or_else(|| {
        clean_up_after(&order.output);
        if cancel.is_cancelled() {
            return Told::Cancelled;
        }
        let message = "The export stopped unexpectedly.".into();
        Told::Failed { message }
    })
}

struct Worker {
    child: Child,
    /// Its end stops the work.
    input: Option<ChildStdin>,
    lines: Receiver<Told>,
    reader: Option<JoinHandle<()>>,
}

impl Worker {
    fn start(program: &Path, tools_path: &OsStr, order: &WorkOrder) -> io::Result<Self> {
        let mut command = Command::new(program);
        command
            .arg(ARGUMENT)
            .env_clear()
            .envs(tool_environment(std::env::vars_os()))
            .env("PATH", tools_path)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .process_group(0);
        if cfg!(target_os = "linux") {
            // Mesa's software adapter would take every core of the host, also in a container with few.
            let cores = thread::available_parallelism().map_or(1, usize::from);
            command.env("LP_NUM_THREADS", cores.to_string());
        }
        let mut child = command.spawn()?;
        let (input, output) = (child.stdin.take(), child.stdout.take());
        let (Some(input), Some(output)) = (input, output) else {
            return Err(io::ErrorKind::BrokenPipe.into());
        };
        let (tell, lines) = bounded(16);
        let reader = thread::Builder::new()
            .name("uncut-export-news".into())
            .spawn(move || {
                let told = BufReader::new(output).lines().map_while(Result::ok);
                for told in told.filter_map(|line| serde_json::from_str(&line).ok()) {
                    if tell.send(told).is_err() {
                        return;
                    }
                }
            })?;
        let mut worker = Self {
            child,
            input: Some(input),
            lines,
            reader: Some(reader),
        };
        worker.send(order)?;
        Ok(worker)
    }

    fn send(&mut self, order: &WorkOrder) -> io::Result<()> {
        let Some(input) = &mut self.input else {
            return Ok(());
        };
        let line = serde_json::to_string(order)?;
        input.write_all(line.as_bytes())?;
        input.write_all(b"\n")?;
        input.flush()
    }

    /// The last word, or none when it died before.
    fn listen(&mut self, cancel: &Cancel, news: &mut dyn FnMut(Told)) -> Option<Told> {
        let mut stopping = None;
        loop {
            match self.lines.recv_timeout(CANCEL_CHECK) {
                Ok(told @ (Told::Preparing { .. } | Told::Rendering { .. })) => news(told),
                Ok(last) => return Some(last),
                Err(RecvTimeoutError::Disconnected) => return None,
                Err(RecvTimeoutError::Timeout) => {}
            }
            if cancel.is_cancelled() && stopping.is_none() {
                self.input = None;
                stopping = Some(Instant::now());
            }
            if stopping.is_some_and(|since| since.elapsed() > TIME_TO_STOP) {
                let _ = self.child.kill();
                return None;
            }
        }
    }
}

impl Drop for Worker {
    /// After its last word it only has to exit. Without one it is killed.
    fn drop(&mut self) {
        self.input = None;
        let since = Instant::now();
        while matches!(self.child.try_wait(), Ok(None)) {
            if since.elapsed() > TIME_TO_STOP {
                let _ = self.child.kill();
                let _ = self.child.wait();
                break;
            }
            thread::sleep(Duration::from_millis(2));
        }
        self.lines = bounded(0).1;
        if let Some(reader) = self.reader.take() {
            let _ = reader.join();
        }
    }
}
