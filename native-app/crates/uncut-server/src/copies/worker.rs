//! The process that draws the pictures of a small copy on the GPU, so that it can be stopped at any
//! time and its memory goes with it.

use std::ffi::OsString;
use std::io::{self, Write};
use std::path::Path;
use std::process::ExitCode;
use std::time::{Duration, Instant};
use std::{env, process, thread};

use rustix::process::{Pid, getppid};
use uncut_mac::encode::{SMALL_COPY_QUALITY, draw_small_copy};
use uncut_media::MediaError;
use uncut_media::tools::Tools;

pub(super) const ARGUMENT: &str = "copy-worker";
const LONGEST_REST: Duration = Duration::from_millis(50);

/// Does the work when this process was started for it, and gives its exit code.
pub(crate) fn run_as_copy_worker() -> Option<ExitCode> {
    let mut arguments = env::args_os().skip(1);
    if arguments.next()? != ARGUMENT {
        return None;
    }
    let files: Vec<OsString> = arguments.collect();
    let [footage, copy] = &files[..] else {
        eprintln!(
            "[uncut] {ARGUMENT} is for Uncut itself: it draws the copy another Uncut asks for"
        );
        return Some(ExitCode::FAILURE);
    };
    match draw_beside_the_first_thread(Path::new(footage), Path::new(copy)) {
        Ok(()) => Some(ExitCode::SUCCESS),
        Err(error) => {
            eprintln!("{error}");
            Some(ExitCode::FAILURE)
        }
    }
}

/// The Mac's writers don't like to be waited for on the first thread.
fn draw_beside_the_first_thread(footage: &Path, copy: &Path) -> Result<(), MediaError> {
    let parent = getppid();
    let mut began = Instant::now();
    let mut tell = |seconds: f64| {
        end_without(parent);
        let _ = writeln!(io::stdout(), "out_time_us={:.0}", seconds * 1e6);
        rest_as_long_as_it_took(&mut began);
    };
    thread::scope(|scope| {
        let drawing = scope.spawn(|| {
            let tools = Tools::from_environment();
            draw_small_copy(&tools, footage, copy, &SMALL_COPY_QUALITY, &mut tell)
        });
        let broken = |_| {
            Err(MediaError::Encoder(
                "it stopped after an error of its own".into(),
            ))
        };
        drawing.join().unwrap_or_else(broken)
    })
}

/// The preview needs the same video chips while somebody edits, so half of their time stays free.
fn rest_as_long_as_it_took(began: &mut Instant) {
    thread::sleep(began.elapsed().min(LONGEST_REST));
    *began = Instant::now();
}

/// Nobody wants the copy once the program that asked for it is gone.
fn end_without(parent: Option<Pid>) {
    if getppid() != parent {
        process::exit(1);
    }
}
