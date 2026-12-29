//! What a server wrote while nobody watched: `server.log` in its data folder.

use std::fs::{self, File, OpenOptions};
use std::io::{self, IsTerminal, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use tracing_subscriber::Layer as _;
use tracing_subscriber::filter::LevelFilter;
use tracing_subscriber::layer::SubscriberExt as _;
use tracing_subscriber::util::SubscriberInitExt as _;

const NAME: &str = "server.log";
/// Past this the file becomes `server.log.1`, and the one that was there before is gone.
const LARGEST: u64 = 5 * 1024 * 1024;

/// Writes to stderr and to the log of the data folder from now on.
pub(crate) fn start(data_folder: &Path) {
    start_with(data_folder, LevelFilter::INFO);
}

/// Only trouble goes to stderr, for a program that may never read what is written there.
pub(crate) fn start_quietly(data_folder: &Path) {
    start_with(data_folder, LevelFilter::WARN);
}

fn start_with(data_folder: &Path, level: LevelFilter) {
    let to_stderr = tracing_subscriber::fmt::layer()
        .with_writer(io::stderr)
        .with_ansi(io::stderr().is_terminal());
    let log = ServerLog::at(data_folder.join(NAME), LARGEST);
    let to_file = tracing_subscriber::fmt::layer()
        .with_writer(move || log.clone())
        .with_ansi(false);
    tracing_subscriber::registry()
        .with(to_stderr.with_filter(level))
        .with(to_file.with_filter(LevelFilter::INFO))
        .init();
}

#[derive(Clone)]
struct ServerLog(Arc<Mutex<Log>>);

struct Log {
    path: PathBuf,
    largest: u64,
    open: Option<(File, u64)>,
}

impl ServerLog {
    fn at(path: PathBuf, largest: u64) -> Self {
        Self(Arc::new(Mutex::new(Log {
            path,
            largest,
            open: None,
        })))
    }
}

impl Log {
    fn open(&self) -> io::Result<(File, u64)> {
        if let Some(folder) = self.path.parent() {
            fs::create_dir_all(folder)?;
        }
        let mut options = OpenOptions::new();
        let file = options.create(true).append(true).mode(0o600);
        let file = file.open(&self.path)?;
        let size = file.metadata()?.len();
        Ok((file, size))
    }

    fn append(&mut self, text: &[u8]) -> io::Result<()> {
        let is_full = self
            .open
            .as_ref()
            .is_some_and(|(_, size)| *size > self.largest);
        if is_full {
            self.open = None;
            fs::rename(&self.path, self.path.with_extension("log.1"))?;
        }
        let (mut file, size) = match self.open.take() {
            Some(open) => open,
            None => self.open()?,
        };
        file.write_all(text)?;
        self.open = Some((file, size + text.len() as u64));
        Ok(())
    }
}

/// A disk that is full never stops the server, so nothing here fails.
impl Write for ServerLog {
    fn write(&mut self, text: &[u8]) -> io::Result<usize> {
        let mut log = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let _ = log.append(text);
        Ok(text.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_full_log_moves_aside_and_one_old_one_is_kept() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("data").join(NAME);
        let mut log = ServerLog::at(path.clone(), 10);
        for line in ["the first line\n", "the second line\n", "the third line\n"] {
            log.write_all(line.as_bytes()).unwrap();
        }
        assert_eq!(fs::read_to_string(&path).unwrap(), "the third line\n");
        let old = fs::read_to_string(path.with_extension("log.1")).unwrap();
        assert_eq!(old, "the second line\n");
        assert_eq!(fs::read_dir(path.parent().unwrap()).unwrap().count(), 2);
    }
}
