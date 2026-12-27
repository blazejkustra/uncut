//! What a crash was, in a file for the next start: its kind and its place in the sources. The words
//! of a panic may name the user's files, so they are never read.

use std::ffi::{CStr, CString};
use std::fs::{self, OpenOptions};
use std::io::Write as _;
use std::panic::{Location, PanicHookInfo};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use serde_json::{Value, json};
use sha2::{Digest as _, Sha256};
use uncut_protocol::ClientCrash;

use super::events::Event;

const FILE: &str = "telemetry-crashes.jsonl";
const LARGEST: u64 = 64 * 1024;
const MOST_LINES: usize = 50;
const MOST_IN_A_RUN: usize = 25;
/// Files with ids that older versions made.
const OLD_IDS: [&str; 2] = ["install-id", "telemetry-id"];
const PROCESSES: [&str; 6] = ["main", "renderer", "server", "gpu", "utility", "other"];
const SIGNALS: [(i32, &str); 5] = [
    (libc::SIGSEGV, "SIGSEGV"),
    (libc::SIGBUS, "SIGBUS"),
    (libc::SIGILL, "SIGILL"),
    (libc::SIGABRT, "SIGABRT"),
    (libc::SIGTRAP, "SIGTRAP"),
];

pub struct Crashes {
    file: PathBuf,
    is_kept: Arc<AtomicBool>,
}

impl Crashes {
    pub fn in_folder(data_folder: &Path) -> Self {
        for old in OLD_IDS {
            fs::remove_file(data_folder.join(old)).ok();
        }
        Self {
            file: data_folder.join(FILE),
            is_kept: Arc::default(),
        }
    }

    /// Whether crashes from now on are written down.
    pub fn keep(&self, is_kept: bool) {
        self.is_kept.store(is_kept, Ordering::Relaxed);
    }

    /// What is written down. The file is gone afterwards.
    pub fn take(&self) -> Vec<Event> {
        let taken = self.file.with_extension(format!("{}", std::process::id()));
        if fs::rename(&self.file, &taken).is_err() {
            return Vec::new();
        }
        let is_small = fs::metadata(&taken).is_ok_and(|about| about.len() <= 2 * LARGEST);
        let text = is_small.then(|| fs::read_to_string(&taken).ok()).flatten();
        fs::remove_file(&taken).ok();
        let text = text.unwrap_or_default();
        let lines = text.lines().take(MOST_LINES);
        lines
            .filter_map(|line| known(&serde_json::from_str(line).ok()?))
            .collect()
    }

    /// Once in a process: the panics and the signals of all threads.
    pub fn watch(&self, process: &'static str) {
        let watched = Watched {
            process,
            file: self.file.clone(),
            is_kept: Arc::clone(&self.is_kept),
            for_signals: CString::new(self.file.as_os_str().as_encoded_bytes()).ok(),
            signal_lines: SIGNALS.map(|(signal, code)| (signal, signal_line(process, code))),
            seen: Mutex::default(),
        };
        if WATCHED.set(watched).is_err() {
            return;
        }
        let usual = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |panic| {
            note_panic(panic);
            usual(panic);
        }));
        watch_signals();
    }
}

struct Watched {
    process: &'static str,
    file: PathBuf,
    is_kept: Arc<AtomicBool>,
    /// Made beforehand: a signal handler may not ask for memory.
    for_signals: Option<CString>,
    signal_lines: [(i32, String); SIGNALS.len()],
    seen: Mutex<Vec<String>>,
}

static WATCHED: OnceLock<Watched> = OnceLock::new();
/// A panic that ends the app raises a signal too.
static IS_NOTED: AtomicBool = AtomicBool::new(false);

fn note_panic(panic: &PanicHookInfo<'_>) {
    let Some(watched) = WATCHED.get() else { return };
    if !watched.is_kept.load(Ordering::Relaxed) {
        return;
    }
    let is_fatal = std::thread::current().name() == Some("main");
    if is_fatal {
        IS_NOTED.store(true, Ordering::Relaxed);
    }
    let place = panic.location().map(place_of).unwrap_or_default();
    let line = json!({
        "process": watched.process,
        "error_name": "panic",
        "crash_fingerprint": fingerprint(&["panic", &place]),
        "code": place,
        "fatal": is_fatal,
    });
    let mut seen = watched.seen.lock().unwrap_or_else(PoisonError::into_inner);
    if seen.contains(&place) || seen.len() >= MOST_IN_A_RUN {
        return;
    }
    seen.push(place);
    append(&watched.file, &line);
}

/// Such as canvas-120, without folders.
fn place_of(location: &Location<'_>) -> String {
    let stem = Path::new(location.file()).file_stem().unwrap_or_default();
    let is_plain = |letter: &char| letter.is_ascii_alphanumeric() || "_-".contains(*letter);
    let stem: String = stem
        .to_string_lossy()
        .chars()
        .filter(is_plain)
        .take(30)
        .collect();
    format!("{stem}-{}", location.line())
}

fn append(file: &Path, line: &Value) {
    if fs::metadata(file).is_ok_and(|about| about.len() > LARGEST) {
        return;
    }
    if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(file) {
        writeln!(file, "{line}").ok();
    }
}

fn fingerprint(parts: &[&str]) -> String {
    let sum = Sha256::digest(parts.join("\n"));
    sum.iter()
        .take(8)
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn watch_signals() {
    for (signal, _) in SIGNALS {
        // SAFETY: the handler has the signature that these flags ask for, and the struct is whole.
        unsafe {
            let mut action: libc::sigaction = std::mem::zeroed();
            action.sa_sigaction = note_signal as extern "C" fn(i32) as usize;
            action.sa_flags = libc::SA_ONSTACK | libc::SA_RESETHAND;
            libc::sigemptyset(&raw mut action.sa_mask);
            libc::sigaction(signal, &raw const action, std::ptr::null_mut());
        }
    }
}

fn signal_line(process: &str, code: &str) -> String {
    let line = json!({
        "process": process,
        "error_name": "crashed",
        "code": code,
        "fatal": true,
    });
    format!("{line}\n")
}

/// Only calls that are allowed in a signal handler. The signal ends the app once this returns.
extern "C" fn note_signal(signal: i32) {
    let watched = WATCHED.get();
    let kept = watched.filter(|it| it.is_kept.load(Ordering::Relaxed));
    let is_new = !IS_NOTED.swap(true, Ordering::Relaxed);
    if let (Some(watched), true) = (kept, is_new) {
        let line = watched.signal_lines.iter().find(|it| it.0 == signal);
        if let (Some(file), Some((_, line))) = (&watched.for_signals, line) {
            write_plainly(file, line.as_bytes());
        }
    }
    // SAFETY: raising is allowed here, and the usual handler is back.
    unsafe { libc::raise(signal) };
}

fn write_plainly(file: &CStr, line: &[u8]) {
    let flags = libc::O_WRONLY | libc::O_CREAT | libc::O_APPEND | libc::O_CLOEXEC;
    // SAFETY: the name ends with a zero, and the bytes outlive the call.
    unsafe {
        let to = libc::open(file.as_ptr(), flags, 0o600);
        if to >= 0 {
            libc::write(to, line.as_ptr().cast(), line.len());
            libc::close(to);
        }
    }
}

fn is_name(text: &str) -> bool {
    let is_plain = |byte: u8| byte.is_ascii_alphanumeric() || b"_-".contains(&byte);
    text.len() <= 64
        && text.starts_with(|first: char| first.is_ascii_alphabetic())
        && text.bytes().all(is_plain)
}

fn is_fingerprint(text: &str) -> bool {
    let is_hex = |byte: u8| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte);
    text.len() == 16 && text.bytes().all(is_hex)
}

fn is_code(text: &str) -> bool {
    let is_plain = |byte: u8| byte.is_ascii_alphanumeric() || b"_-".contains(&byte);
    (1..=40).contains(&text.len()) && text.bytes().all(is_plain)
}

/// A line of the file, with only what may be told.
fn known(line: &Value) -> Option<Event> {
    let text = |name: &str, is_fine: fn(&str) -> bool| {
        let text = line.get(name)?.as_str().filter(|text| is_fine(text))?;
        Some(json!(text))
    };
    let facts = vec![
        ("process", text("process", |it| PROCESSES.contains(&it))?),
        ("error_name", text("error_name", is_name)?),
        (
            "crash_fingerprint",
            text("crash_fingerprint", is_fingerprint).unwrap_or_default(),
        ),
        ("code", text("code", is_code).unwrap_or_default()),
        ("fatal", json!(line.get("fatal").and_then(Value::as_bool))),
    ];
    Some(Event {
        name: "app:crash",
        facts,
    })
}

pub fn of_client(crash: &ClientCrash) -> Option<Event> {
    known(&json!({
        "process": "renderer",
        "error_name": crash.name,
        "crash_fingerprint": crash.fingerprint,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_written_crash_is_read_once_and_without_strange_words() {
        let folder = tempfile::tempdir().unwrap();
        let crashes = Crashes::in_folder(folder.path());
        let file = folder.path().join(FILE);
        append(
            &file,
            &json!({ "process": "main", "error_name": "panic", "code": "/Users/ana/film", "message": "secret" }),
        );
        write_plainly(
            &CString::new(file.to_str().unwrap()).unwrap(),
            signal_line("main", "SIGSEGV").as_bytes(),
        );
        append(
            &file,
            &json!({ "process": "ana's film", "error_name": "x" }),
        );
        let taken = crashes.take();
        assert_eq!(taken.len(), 2);
        let words = format!("{taken:?}");
        assert!(words.contains("SIGSEGV") && !words.contains("ana") && !words.contains("secret"));
        assert!(crashes.take().is_empty() && fs::read_dir(folder.path()).unwrap().count() == 0);
    }
}
