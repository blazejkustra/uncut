//! The parent's end of an export process.

use std::ffi::OsStr;
use std::io::{self, BufRead, BufReader, Write};
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use crossbeam_channel::{Receiver, RecvTimeoutError, bounded};
use uncut_compat::trouble;
use uncut_engine::clean_up_after;
use uncut_media::Cancel;
use uncut_media::tools::tool_environment;

use super::order::{Stage, Told, WorkOrder};
use super::worker::ARGUMENT;

const CANCEL_CHECK: Duration = Duration::from_millis(50);
/// It cleans up after itself in this time, or is killed.
const TIME_TO_STOP: Duration = Duration::from_secs(5);

/// How long an export may go without news before it counts as stuck.
#[derive(Clone, Copy)]
pub(super) struct Patience {
    /// While it makes pictures, it tells of them many times a second.
    pub pictures: Duration,
    /// Measuring the sound and closing the file say nothing until they are done, and a long film
    /// on a slow disk takes its time.
    pub other_steps: Duration,
}

impl Default for Patience {
    fn default() -> Self {
        Self {
            pictures: Duration::from_secs(60),
            other_steps: Duration::from_secs(30 * 60),
        }
    }
}

impl Patience {
    fn after(self, news: &Told) -> Duration {
        match news {
            Told::Rendering { progress, .. } if *progress < 1.0 => self.pictures,
            _ => self.other_steps,
        }
    }
}

/// Runs an export to its end. `news` gets what happens on the way, and the last word is the answer.
pub(super) fn run(
    program: &Path,
    tools_path: &OsStr,
    order: &WorkOrder,
    cancel: &Cancel,
    patience: Patience,
    mut news: impl FnMut(Told),
) -> Told {
    let mut worker = match Worker::start(program, tools_path, order) {
        Ok(worker) => worker,
        Err(error) => {
            let message = format!("The export couldn't start: {}.", trouble::reason(&error));
            return Told::Failed {
                message,
                at: Stage::Unknown,
            };
        }
    };
    let last = worker.listen(cancel, patience, &mut news);
    drop(worker);
    last.unwrap_or_else(|end| {
        clean_up_after(&order.output);
        let message = match end {
            _ if cancel.is_cancelled() => return Told::Cancelled,
            End::Died => "The export stopped unexpectedly.",
            End::Stuck => {
                "The export got stuck and was stopped. Nothing was saved. Try again, and restart \
                 Uncut if it happens again."
            }
        };
        Told::Failed {
            message: message.into(),
            at: Stage::default(),
        }
    })
}

/// How a worker ends without a last word that counts.
enum End {
    Died,
    Stuck,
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

    /// The last word.
    fn listen(
        &mut self,
        cancel: &Cancel,
        patience: Patience,
        news: &mut dyn FnMut(Told),
    ) -> Result<Told, End> {
        let (mut last_news, mut limit) = (Instant::now(), patience.other_steps);
        let mut stopping = None;
        let mut is_stuck = false;
        loop {
            match self.lines.recv_timeout(CANCEL_CHECK) {
                Ok(told @ (Told::Preparing { .. } | Told::Rendering { .. })) => {
                    (last_news, limit) = (Instant::now(), patience.after(&told));
                    news(told);
                }
                Ok(Told::Cancelled | Told::Failed { .. }) if is_stuck => return Err(End::Stuck),
                Ok(last) => return Ok(last),
                Err(RecvTimeoutError::Disconnected) if is_stuck => return Err(End::Stuck),
                Err(RecvTimeoutError::Disconnected) => return Err(End::Died),
                Err(RecvTimeoutError::Timeout) => {}
            }
            is_stuck = is_stuck || last_news.elapsed() > limit;
            if (is_stuck || cancel.is_cancelled()) && stopping.is_none() {
                self.input = None;
                stopping = Some(Instant::now());
            }
            if stopping.is_some_and(|since| since.elapsed() > TIME_TO_STOP) {
                let _ = self.child.kill();
                return Err(if is_stuck { End::Stuck } else { End::Died });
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

#[cfg(test)]
mod tests {
    use std::fs;
    use std::os::unix::fs::PermissionsExt;

    use serde_json::Value;
    use uncut_protocol::{ExportCodec, ExportEncoder, ExportQuality};

    use super::*;

    const SHORT: Patience = Patience {
        pictures: Duration::from_millis(300),
        other_steps: Duration::from_millis(1500),
    };

    fn order(output: &Path) -> WorkOrder {
        WorkOrder {
            folder: output.parent().unwrap().to_owned(),
            project: Value::Null,
            output: output.to_owned(),
            overwrite: false,
            size: (640, 360),
            fps: None,
            codec: ExportCodec::H264,
            encoder: ExportEncoder::Hardware,
            quality: ExportQuality::Draft,
            bitrate: None,
            alpha: false,
            sound: true,
            target_lufs: None,
            motion_blur: None,
            burn_captions: true,
            subtitles_files: Vec::new(),
            subtitle_tracks: Vec::new(),
            review: None,
            is_measured: false,
        }
    }

    /// Does what a script says in place of the worker, and gives the answer, the news that came
    /// before it and the time it took.
    fn run_script(script: &str) -> (Told, usize, Duration) {
        let folder = tempfile::tempdir().unwrap();
        let program = folder.path().join("worker");
        let half = "{\"is\":\"rendering\",\"progress\":0.5,\"eta\":null}";
        let whole = "{\"is\":\"rendering\",\"progress\":1.0,\"eta\":null}";
        let done = "{\"is\":\"done\",\"encoder\":\"hardware\",\"warnings\":[]}";
        let text = format!(
            "#!/bin/sh\nread -r order\nhalf='{half}'\nwhole='{whole}'\ndone='{done}'\n{script}\n"
        );
        fs::write(&program, text).unwrap();
        fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();
        let path = std::env::var_os("PATH").unwrap();
        let order = order(&folder.path().join("video.mp4"));
        let (start, mut heard) = (Instant::now(), 0);
        let count = |_| heard += 1;
        let told = run(&program, &path, &order, &Cancel::default(), SHORT, count);
        (told, heard, start.elapsed())
    }

    fn is_stuck(told: &Told) -> bool {
        matches!(told, Told::Failed { message, .. } if message.starts_with("The export got stuck"))
    }

    #[test]
    fn an_export_without_progress_is_stopped() {
        let (told, heard, took) = run_script("echo \"$half\"; cat; exit 1");
        assert!(is_stuck(&told), "{told:?}");
        assert_eq!(heard, 1);
        assert!(took < TIME_TO_STOP, "{took:?}");
    }

    #[test]
    fn a_worker_that_does_not_stop_is_killed() {
        let (told, _, took) = run_script("echo \"$half\"; exec sleep 60");
        assert!(is_stuck(&told), "{told:?}");
        assert!(took < TIME_TO_STOP * 2, "{took:?}");
    }

    #[test]
    fn slow_but_steady_work_and_a_long_end_are_left_alone() {
        let steps = "for i in 1 2 3 4 5 6; do echo \"$half\"; sleep 0.1; done";
        let (told, heard, _) = run_script(&format!(
            "sleep 0.6; {steps}; echo \"$whole\"; sleep 0.6; echo \"$done\""
        ));
        assert!(matches!(told, Told::Done { .. }), "{told:?}");
        assert_eq!(heard, 7);
    }
}
