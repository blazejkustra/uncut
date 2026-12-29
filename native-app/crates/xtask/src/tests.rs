//! Runs the test files of all crates side by side. `cargo test` runs one after the other, while most
//! of them leave the processor idle.

use std::collections::VecDeque;
use std::fs::{self, File};
use std::io::BufReader;
use std::path::PathBuf;
use std::process::{Command, ExitStatus, Stdio};
use std::sync::{Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{Context, bail, ensure};
use cargo_metadata::Message;

use crate::cargo;

const LOCAL_ONLY: &str = ".cargo/local-only.sh";
const SIDE_BY_SIDE: usize = 4;
/// They begin first, as nothing else takes as long.
const LONG: [&str; 3] = ["uncut ui", "uncut-server all", "uncut-mac all"];
/// They measure time, so they run after the others, each alone.
const ALONE: [&str; 7] = [
    "uncut-mac player",
    "uncut-mac capture",
    "uncut-mac copies",
    "uncut-engine all",
    "uncut-engine player",
    "uncut-audio live",
    "uncut-audio realtime",
];

struct TestFile {
    name: String,
    program: PathBuf,
    folder: PathBuf,
}

impl TestFile {
    /// Its words go to a file: a process that a failed test left behind would keep a pipe open.
    fn run(&self) -> anyhow::Result<bool> {
        let started = Instant::now();
        let said = self.program.with_extension("log");
        let writer = File::create(&said)?;
        let status = Command::new(cargo::workspace_root().join(LOCAL_ONLY))
            .arg(&self.program)
            .arg("--quiet")
            .current_dir(&self.folder)
            .env("CARGO_MANIFEST_DIR", &self.folder)
            .stdin(Stdio::null())
            .stderr(writer.try_clone()?)
            .stdout(writer)
            .status()
            .with_context(|| format!("starting {}", self.name))?;
        let said = String::from_utf8_lossy(&fs::read(said)?).into_owned();
        self.report(status, &said, started.elapsed());
        Ok(status.success())
    }

    fn report(&self, status: ExitStatus, said: &str, took: Duration) {
        let seconds = took.as_secs_f64();
        if status.success() {
            println!("{seconds:7.1} s  {}", self.name);
        } else {
            println!("{seconds:7.1} s  {} FAILED, {status}\n{said}", self.name);
        }
    }

    fn is_one_of(&self, names: &[&str]) -> bool {
        names.contains(&self.name.as_str())
    }
}

pub fn run() -> anyhow::Result<()> {
    let files = build()?;
    ensure!(!files.is_empty(), "there are no tests");
    let started = Instant::now();
    let count = files.len();
    let (alone, mut others): (Vec<_>, Vec<_>) =
        files.into_iter().partition(|file| file.is_one_of(&ALONE));
    others.sort_by_key(|file| !file.is_one_of(&LONG));
    let mut failed = run_all(others, SIDE_BY_SIDE)?;
    failed.extend(run_all(alone, 1)?);
    if !failed.is_empty() {
        bail!("{} test files failed: {}", failed.len(), failed.join(", "));
    }
    println!("{count} test files passed in {:.0?}", started.elapsed());
    Ok(())
}

fn build() -> anyhow::Result<Vec<TestFile>> {
    let arguments = [
        "test",
        "--workspace",
        "--tests",
        "--locked",
        "--no-run",
        "--message-format=json-render-diagnostics",
    ];
    let mut cargo = cargo::command(&arguments).stdout(Stdio::piped()).spawn()?;
    let messages = BufReader::new(cargo.stdout.take().context("cargo says nothing")?);
    let mut files = Vec::new();
    for message in Message::parse_stream(messages) {
        if let Message::CompilerArtifact(artifact) = message?
            && let Some(program) = artifact.executable.filter(|_| artifact.profile.test)
        {
            let folder = artifact.manifest_path.parent();
            let folder = folder.context("a manifest without a folder")?;
            let package = folder.file_name().unwrap_or_default();
            files.push(TestFile {
                name: format!("{package} {}", artifact.target.name),
                program: program.into(),
                folder: folder.into(),
            });
        }
    }
    ensure!(cargo.wait()?.success(), "the tests don't build");
    Ok(files)
}

/// Gives the names of those that failed.
fn run_all(files: Vec<TestFile>, side_by_side: usize) -> anyhow::Result<Vec<String>> {
    let waiting = Mutex::new(VecDeque::from(files));
    let next = || {
        let mut waiting = waiting.lock().unwrap_or_else(PoisonError::into_inner);
        waiting.pop_front()
    };
    let work = || {
        let mut failed = Vec::new();
        while let Some(file) = next() {
            if !file.run()? {
                failed.push(file.name);
            }
        }
        anyhow::Ok(failed)
    };
    thread::scope(|scope| {
        let workers: Vec<_> = (0..side_by_side).map(|_| scope.spawn(work)).collect();
        let mut failed = Vec::new();
        for worker in workers {
            failed.extend(worker.join().expect("a worker never panics")?);
        }
        Ok(failed)
    })
}
