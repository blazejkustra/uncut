//! Sends the requests of a recorded session to the native server over its WebSocket and compares
//! what comes back with what the TypeScript app answered. The rules are in judge/FORMAT.txt.

mod accepted;
mod compare;
mod connection;
mod media;
mod recording;
mod replay;
mod server;
mod sounds;

use std::panic::resume_unwind;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::thread::{self, ScopedJoinHandle};

use anyhow::{Context, Result};
use clap::Parser;

use crate::accepted::Accepted;
use crate::replay::{Replay, Verdict};

const SESSIONS: [&str; 3] = ["session.jsonl", "plugins.jsonl", "loudness.jsonl"];
/// Needs a server that asks the judge for sounds, which only the one built into it does.
const LIBRARY: &str = "library.jsonl";
const JUDGE_FOLDER: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../judge");

#[derive(Parser)]
#[command(about = "Compares the native server with a recorded session of the TypeScript app")]
struct Cli {
    /// Recorded sessions (default: those in the protocol folder of the judge's folder)
    recordings: Vec<PathBuf>,
    /// The judge's folder
    #[arg(long, default_value = JUDGE_FOLDER)]
    judge: PathBuf,
    /// The `uncut-server` to ask (default: the one built into this program)
    #[arg(long)]
    server: Option<PathBuf>,
}

fn main() -> ExitCode {
    if let Some(code) = uncut_server::run_as_export_worker() {
        return code;
    }
    if server::is_asked_to_serve() {
        return uncut_server::cli::run_with(server::with_sounds_of_the_judge);
    }
    match run(Cli::parse()) {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(error) => {
            eprintln!("judge-protocol: {error:#}");
            ExitCode::from(2)
        }
    }
}

fn run(cli: Cli) -> Result<bool> {
    let folder = cli.judge.join("protocol");
    let accepted = Accepted::read(&folder.join("accepted.tsv"))?;
    let media = media::make(&folder.join("media.json"))?;
    let recordings = if cli.recordings.is_empty() {
        let library = cli.server.is_none().then_some(LIBRARY);
        let names = SESSIONS.into_iter().chain(library);
        names.map(|name| folder.join(name)).collect()
    } else {
        cli.recordings
    };
    let replay = |path: &PathBuf| -> Result<Verdict> {
        let lines = recording::read(path)?;
        let replay = Replay::new(&accepted, &folder, media.path(), cli.server.as_deref())?;
        replay.run(&lines).with_context(|| shown(path))
    };
    let verdicts: Vec<Result<Verdict>> = thread::scope(|scope| {
        let sessions: Vec<_> = recordings
            .iter()
            .map(|path| scope.spawn(|| replay(path)))
            .collect();
        sessions.into_iter().map(finished).collect()
    });
    let mut do_all_agree = true;
    for (path, verdict) in recordings.iter().zip(verdicts) {
        let verdict = verdict?;
        for difference in &verdict.differences {
            println!("DIFFERS {difference}");
        }
        println!("{}: {}", shown(path), verdict.summary());
        do_all_agree &= verdict.differences.is_empty();
    }
    Ok(do_all_agree)
}

fn finished<T>(work: ScopedJoinHandle<'_, T>) -> T {
    work.join().unwrap_or_else(|panic| resume_unwind(panic))
}

fn shown(path: &Path) -> String {
    path.display().to_string()
}
