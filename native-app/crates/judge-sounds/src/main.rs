//! Mixes projects with the Rust engine and compares them with the mixes the TypeScript app exports.
//! Cases and their sounds are in judge/sounds, how far a mix may be off in judge/tolerances.toml.

mod cases;
mod compare;
mod faults;
mod mix;
mod tolerance;

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use anyhow::{Context, Result, bail};
use clap::Parser;

use crate::cases::{Case, Waiting};
use crate::compare::{Likeness, compare};
use crate::faults::Fault;
use crate::mix::Mixer;
use crate::tolerance::Tolerance;

const JUDGE_FOLDER: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../judge");

#[derive(Parser)]
#[command(about = "Compares mixes of the native app with exports of the TypeScript app")]
struct Cli {
    /// The judge's folder
    #[arg(long, default_value = JUDGE_FOLDER)]
    judge: PathBuf,
    /// Only cases whose name contains this
    #[arg(long, default_value = "")]
    only: String,
    /// Where the own mixes go, as raw 32-bit stereo at 48 kHz
    #[arg(long)]
    out: Option<PathBuf>,
    /// Also spoils the mixes in known ways, each of which a case has to notice
    #[arg(long)]
    faults: bool,
}

fn main() -> ExitCode {
    match run(&Cli::parse()) {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(error) => {
            eprintln!("judge-sounds: {error:#}");
            ExitCode::from(2)
        }
    }
}

fn run(cli: &Cli) -> Result<bool> {
    let tolerance = Tolerance::read(&cli.judge.join("tolerances.toml"))?;
    let folder = cli.judge.join("sounds");
    let mut cases = cases::read(&folder.join("cases.jsonl"))?;
    cases.retain(|case| case.name.contains(&cli.only));
    if cases.is_empty() {
        bail!("no case has {:?} in its name", cli.only);
    }
    let waiting = Waiting::read(&folder.join("waiting.tsv"))?;
    let judge = Judge {
        mixer: Mixer::new(&folder.join("media.json"))?,
        folder: &folder,
        out: cli.out.as_deref(),
        tolerance,
    };
    let mut is_right = judge.check_all(&cases, &waiting)?;
    if cli.faults {
        is_right &= judge.catches_all_faults(&cases, &waiting)?;
    }
    Ok(is_right)
}

struct Judge<'a> {
    mixer: Mixer,
    folder: &'a Path,
    out: Option<&'a Path>,
    tolerance: Tolerance,
}

impl Judge<'_> {
    fn check_all(&self, cases: &[Case], waiting: &Waiting) -> Result<bool> {
        println!(
            "loudest difference of a 100 ms window in dB, offset in samples, level of what is left when one is taken from the other"
        );
        let (mut passed, mut waited) = (0, 0);
        for case in cases {
            let (likeness, missing) = self.judge(case, None)?;
            let faults = self.tolerance.faults(&likeness);
            let verdict = match (waiting.lane_of(&case.name), missing.as_slice()) {
                (Some(lane), [_, ..]) => {
                    waited += 1;
                    format!("wait {} for lane {lane}", missing.join(", "))
                }
                (Some(_), []) => {
                    "FAIL nothing is missing any more: take it out of waiting.tsv".to_owned()
                }
                (None, [_, ..]) => format!("FAIL the mix leaves out {}", missing.join(", ")),
                (None, []) if faults.is_empty() => {
                    passed += 1;
                    format!("ok   {}", case.note())
                }
                (None, []) => format!("FAIL {}", faults.join(", ")),
            };
            println!("{:<30} {likeness}  {verdict}", case.name);
        }
        println!(
            "{passed} of {} within their tolerances, {waited} waiting for effects that aren't there yet",
            cases.len()
        );
        Ok(passed + waited == cases.len() && passed > 0)
    }

    /// Each fault must be caught by a case that isn't waiting.
    fn catches_all_faults(&self, cases: &[Case], waiting: &Waiting) -> Result<bool> {
        let judged: Vec<_> = cases
            .iter()
            .filter(|case| waiting.lane_of(&case.name).is_none())
            .collect();
        let mut missed = 0;
        for fault in Fault::ALL {
            let caught = self.first_to_catch(fault, &judged)?;
            missed += usize::from(caught.is_none());
            let verdict = caught.map_or_else(
                || "MISSED".to_owned(),
                |(case, reasons)| format!("caught by {case}: {reasons}"),
            );
            println!("{:<22} {verdict}", fault.name());
        }
        println!("{} faults, {missed} missed", Fault::ALL.len());
        Ok(missed == 0)
    }

    fn first_to_catch<'c>(
        &self,
        fault: Fault,
        cases: &[&'c Case],
    ) -> Result<Option<(&'c str, String)>> {
        for case in cases {
            let (likeness, _) = self.judge(case, Some(fault))?;
            let reasons = self.tolerance.faults(&likeness);
            if !reasons.is_empty() {
                return Ok(Some((&case.name, reasons.join(", "))));
            }
        }
        Ok(None)
    }

    fn judge(&self, case: &Case, fault: Option<Fault>) -> Result<(Likeness, Vec<String>)> {
        let expected = self
            .mixer
            .decode(&self.folder.join(format!("{}.flac", case.name)));
        let expected = expected.with_context(|| format!("the sound of {}", case.name))?;
        let mixed = self.mixer.mix(case, fault);
        let mixed = mixed.with_context(|| format!("mixing {}", case.name))?;
        if let (Some(folder), None) = (self.out, fault) {
            let samples = mixed.sound.iter().flatten();
            let bytes: Vec<u8> = samples.flat_map(|side| side.to_le_bytes()).collect();
            std::fs::write(folder.join(format!("{}.f32le", case.name)), bytes)?;
        }
        Ok((compare(&expected, &mixed.sound), mixed.missing))
    }
}
