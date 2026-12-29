use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use anyhow::bail;
use signal_hook::consts::TERM_SIGNALS;

use crate::lock::MachineLock;
use crate::{cargo, check_deps, children, licences, writes};

const CARGO_STEPS: [&[&str]; 6] = [
    &["fmt", "--all", "--check"],
    &[
        "clippy",
        "--workspace",
        "--all-targets",
        "--locked",
        "--",
        "-D",
        "warnings",
    ],
    &["xtask", "test"],
    &[
        "run",
        "--package",
        "judge",
        "--locked",
        "--quiet",
        "--",
        "check",
        "judge/cases",
    ],
    &["run", "--package", "judge-pictures", "--locked", "--quiet"],
    &[
        "run",
        "--package",
        "judge-sounds",
        "--locked",
        "--quiet",
        "--",
        "--faults",
    ],
];

pub fn run() -> anyhow::Result<()> {
    let interrupted = watch_signals()?;
    let is_interrupted = || interrupted.load(Ordering::Relaxed);
    let _lock = MachineLock::acquire("xtask gate", is_interrupted)?;
    let started = Instant::now();
    children::run(&cargo::workspace_root())?;
    writes::run(&cargo::workspace_root())?;
    for args in CARGO_STEPS {
        println!("gate: cargo {}", args.join(" "));
        run_step(cargo::command(args), is_interrupted)?;
    }
    let manifest = cargo::workspace_manifest();
    check_deps::run(&manifest)?;
    licences::run(&manifest)?;
    println!("gate: passed in {:.0?}", started.elapsed());
    Ok(())
}

fn watch_signals() -> anyhow::Result<Arc<AtomicBool>> {
    let interrupted = Arc::new(AtomicBool::new(false));
    for signal in TERM_SIGNALS {
        signal_hook::flag::register(*signal, Arc::clone(&interrupted))?;
    }
    Ok(interrupted)
}

fn run_step(mut command: Command, interrupted: impl Fn() -> bool) -> anyhow::Result<()> {
    let mut child = command.spawn()?;
    loop {
        if let Some(status) = child.try_wait()? {
            if status.success() {
                return Ok(());
            }
            bail!("gate failed: {command:?} ended with {status}");
        }
        if interrupted() {
            child.kill()?;
            child.wait()?;
            bail!("gate interrupted");
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}
