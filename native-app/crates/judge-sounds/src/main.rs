//! Mixes projects with the Rust engine and compares them with the mixes the TypeScript app exports.
//! Cases and their sounds are in judge/sounds, how far a mix may be off in judge/tolerances.toml.

mod cases;
mod compare;
mod faults;
mod mix;
mod stretched;
mod tolerance;

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use anyhow::{Context, Result, bail};
use clap::Parser;
use serde_json::{Value, json};

use crate::cases::{Accepted, Case, Waiting};
use crate::compare::compare;
use crate::faults::Fault;
use crate::mix::{Mixed, Mixer, Sound};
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
    /// Compares two sounds instead, raw 32-bit stereo at 48 kHz, and says how they differ as JSON
    #[arg(long, num_args = 2, value_names = ["EXPECTED", "OWN"])]
    pair: Option<Vec<PathBuf>>,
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
    if let Some([expected, own]) = cli.pair.as_deref() {
        println!("{}", compare_files(expected, own, &tolerance)?);
        return Ok(true);
    }
    let folder = cli.judge.join("sounds");
    let mut cases = cases::read(&folder.join("cases.jsonl"))?;
    cases.retain(|case| case.name.contains(&cli.only));
    if cases.is_empty() {
        bail!("no case has {:?} in its name", cli.only);
    }
    let waiting = Waiting::read(&folder.join("waiting.tsv"))?;
    let judge = Judge {
        mixer: Mixer::new(&folder.join("media.json"))?,
        accepted: Accepted::read(&folder.join("accepted.tsv"))?,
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

fn compare_files(expected: &Path, own: &Path, tolerance: &Tolerance) -> Result<Value> {
    let likeness = compare(&read_raw(expected)?, &read_raw(own)?);
    Ok(json!({
        "levelDb": likeness.level_db,
        "offset": likeness.offset,
        "longer": likeness.longer,
        "faults": tolerance.faults(&likeness),
    }))
}

fn read_raw(path: &Path) -> Result<Vec<[f32; 2]>> {
    let bytes = std::fs::read(path).with_context(|| path.display().to_string())?;
    let (samples, _) = bytes.as_chunks::<8>();
    let side = |bytes: &[u8]| f32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
    let pairs = samples
        .iter()
        .map(|pair| [side(&pair[..4]), side(&pair[4..])]);
    Ok(pairs.collect())
}

struct Judge<'a> {
    mixer: Mixer,
    accepted: Accepted,
    folder: &'a Path,
    out: Option<&'a Path>,
    tolerance: Tolerance,
}

/// How a mix compares to the one it should be.
struct Verdict {
    likeness: String,
    faults: Vec<String>,
    mixed: Mixed,
}

impl Judge<'_> {
    fn check_all(&self, cases: &[Case], waiting: &Waiting) -> Result<bool> {
        println!(
            "loudest difference of a 100 ms window in dB, offset in samples, level of what is left when one is taken from the other"
        );
        let (mut passed, mut waited, mut accepted) = (0, 0, 0);
        for case in cases {
            let Verdict {
                likeness,
                faults,
                mixed,
            } = self.judge(case, None)?;
            let missing = &mixed.missing;
            let verdict = match (waiting.lane_of(&case.name), missing.as_slice()) {
                (Some(lane), [_, ..]) => {
                    waited += 1;
                    format!("wait {} for lane {lane}", missing.join(", "))
                }
                (Some(_), []) => {
                    "FAIL nothing is missing any more: take it out of waiting.tsv".to_owned()
                }
                (None, [_, ..]) => format!("FAIL the mix leaves out {}", missing.join(", ")),
                (None, []) if self.accepted.of(&case.name) == Some(&faults.join(", ")) => {
                    accepted += 1;
                    format!("ok   accepted: {}", faults.join(", "))
                }
                (None, []) if self.accepted.of(&case.name).is_some() => format!(
                    "FAIL not the difference in accepted.tsv: {}",
                    faults.join(", ")
                ),
                (None, []) if faults.is_empty() => {
                    passed += 1;
                    format!("ok   {}", case.note(mixed.gain))
                }
                (None, []) => format!("FAIL {}", faults.join(", ")),
            };
            println!("{:<30} {likeness}  {verdict}", case.name);
        }
        println!(
            "{passed} of {} within their tolerances, {accepted} accepted, {waited} waiting for effects that aren't there yet",
            cases.len()
        );
        Ok(passed + accepted + waited == cases.len() && passed > 0)
    }

    /// Each fault must be caught by a case that is neither waiting nor accepted.
    fn catches_all_faults(&self, cases: &[Case], waiting: &Waiting) -> Result<bool> {
        let judged: Vec<_> = cases
            .iter()
            .filter(|case| waiting.lane_of(&case.name).is_none())
            .filter(|case| self.accepted.of(&case.name).is_none())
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
            let reasons = self.judge(case, Some(fault))?.faults;
            if !reasons.is_empty() {
                return Ok(Some((&case.name, reasons.join(", "))));
            }
        }
        Ok(None)
    }

    fn judge(&self, case: &Case, fault: Option<Fault>) -> Result<Verdict> {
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
        let (likeness, faults) = self.compare(case, &expected, &mixed.sound);
        Ok(Verdict {
            likeness,
            faults,
            mixed,
        })
    }

    fn compare(&self, case: &Case, expected: &Sound, mixed: &Sound) -> (String, Vec<String>) {
        if case.is_stretched {
            let likeness = stretched::compare(expected, mixed);
            let faults = self.tolerance.faults_of_stretched(&likeness);
            return (likeness.to_string(), faults);
        }
        let likeness = compare(expected, mixed);
        (likeness.to_string(), self.tolerance.faults(&likeness))
    }
}
