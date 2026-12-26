//! Draws frames of projects with the Rust compositor and compares them with what the TypeScript app
//! exports. Cases are in judge/pictures.tsv, how far a picture may be off in judge/tolerances.toml.

mod cases;
mod compare;
mod draw;
mod sheet;
mod tolerance;

use std::path::PathBuf;
use std::process::ExitCode;

use anyhow::{Context, Result};
use clap::Parser;

use crate::cases::Case;
use crate::compare::{Likeness, compare};
use crate::draw::Artist;
use crate::tolerance::Tolerances;

const JUDGE_FOLDER: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../judge");

#[derive(Parser)]
#[command(about = "Compares pictures of the native app with exports of the TypeScript app")]
struct Cli {
    /// The folder with `<case>.png` and `<case>.uncut` of the cases that aren't in judge/pictures
    #[arg(long, env = "UNCUT_REFERENCE_FRAMES")]
    reference: PathBuf,
    /// Where the reference, the own picture and their difference go, side by side
    #[arg(long)]
    out: Option<PathBuf>,
    /// The judge's folder
    #[arg(long, default_value = JUDGE_FOLDER)]
    judge: PathBuf,
    /// Only cases whose name contains this
    #[arg(long, default_value = "")]
    only: String,
    /// Decode with VideoToolbox and draw its pictures without a copy, as the Mac app does
    #[arg(long)]
    native: bool,
}

fn main() -> ExitCode {
    match run(&Cli::parse()) {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(error) => {
            eprintln!("judge-pictures: {error:#}");
            ExitCode::from(2)
        }
    }
}

fn run(cli: &Cli) -> Result<bool> {
    let tolerances = Tolerances::read(&cli.judge.join("tolerances.toml"))?;
    let cases = cases::read(&cli.judge.join("pictures.tsv"))?;
    let mut artist = Artist::new(cli.native)?;
    let mut results = Vec::new();
    for case in cases.iter().filter(|case| case.name.contains(&cli.only)) {
        let likeness = judge(case, cli, &mut artist).with_context(|| case.name.clone())?;
        let tolerance = tolerances.of(&case.rule)?;
        results.push((case, tolerance.faults(&likeness), likeness));
    }
    results.sort_by(|a, b| a.2.similarity.total_cmp(&b.2.similarity));
    println!("worst first: similarity, largest difference of a region, difference of the box");
    for (case, faults, likeness) in &results {
        let verdict = if faults.is_empty() { "ok  " } else { "FAIL" };
        println!(
            "{verdict} {:<24} {likeness}  {}",
            case.name,
            faults.join(", ")
        );
    }
    let passed = results
        .iter()
        .filter(|(_, faults, _)| faults.is_empty())
        .count();
    println!("{passed} of {} within their tolerances", results.len());
    Ok(passed == results.len() && !results.is_empty())
}

fn judge(case: &Case, cli: &Cli, artist: &mut Artist) -> Result<Likeness> {
    let picture = format!("{}.png", case.name);
    let committed = cli.judge.join("pictures");
    let folder = if committed.join(&picture).exists() {
        &committed
    } else {
        &cli.reference
    };
    let expected = sheet::read(&folder.join(&picture))?;
    let project = folder.join(format!("{}.uncut", case.name));
    let drawn = artist.draw(&project, case, expected.size)?;
    let likeness = compare(&expected, &drawn.picture, &drawn.ground);
    if let Some(folder) = &cli.out {
        let sheet = sheet::side_by_side(&expected, &drawn.picture, likeness.area);
        sheet::write(&sheet, &folder.join(&picture))?;
    }
    Ok(likeness)
}
