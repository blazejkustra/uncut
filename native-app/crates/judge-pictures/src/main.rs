//! Draws frames of projects with the Rust compositor and compares them with what the TypeScript app
//! exports, and scripts with their approved pictures. Cases are in judge/pictures.tsv and
//! judge/scenes.tsv, how far a picture may be off in judge/tolerances.toml.

mod cases;
mod compare;
mod draw;
mod scenes;
mod sheet;
mod tolerance;

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use anyhow::{Context, Result, bail};
use clap::Parser;

use crate::cases::Case;
use crate::compare::{Likeness, compare};
use crate::draw::Artist;
use crate::scenes::Stage;
use crate::tolerance::Tolerances;

const JUDGE_FOLDER: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../judge");
const REFERENCE_FRAMES: &str = "uncut-reference/native-reference/frames-sited";

#[derive(Parser)]
#[command(about = "Compares pictures of the native app with exports of the TypeScript app")]
struct Cli {
    /// The folder with `<case>.png` and `<case>.uncut` of the cases that aren't in judge/pictures,
    /// `native-reference/frames-sited` of the reference app beside this repository when it isn't
    /// given
    #[arg(long, env = "UNCUT_REFERENCE_FRAMES")]
    reference: Option<PathBuf>,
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
    /// Take what the scripts in judge/scenes draw now as right. Look at the pictures afterwards.
    #[arg(long)]
    approve: bool,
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
    if cli.approve {
        return approve(cli);
    }
    let films = judge_films(cli, &tolerances)?;
    let scenes = judge_scenes(cli, &tolerances)?;
    match (films, scenes) {
        (None, None) => bail!("no case is named like {:?}", cli.only),
        (films, scenes) => Ok(films.unwrap_or(true) && scenes.unwrap_or(true)),
    }
}

fn approve(cli: &Cli) -> Result<bool> {
    let mut stage = Stage::new(cli.judge.join("scenes"))?;
    for scene in scenes::read(&cli.judge.join("scenes.tsv"))? {
        if scene.name.contains(&cli.only) {
            stage.approve(&scene).with_context(|| scene.name.clone())?;
        }
    }
    Ok(true)
}

/// `None` when no scene is asked for.
fn judge_scenes(cli: &Cli, tolerances: &Tolerances) -> Result<Option<bool>> {
    let mut stage = Stage::new(cli.judge.join("scenes"))?;
    let (mut judged, mut passed) = (0, 0);
    for scene in scenes::read(&cli.judge.join("scenes.tsv"))? {
        if !scene.name.contains(&cli.only) {
            continue;
        }
        let verdict = stage.judge(&scene, tolerances, cli.out.as_deref());
        let verdict = verdict.with_context(|| scene.name.clone())?;
        let is_right = verdict.faults.is_empty();
        let mark = if is_right { "ok  " } else { "FAIL" };
        println!("{mark} {:<24} {}", scene.name, verdict.worst);
        for fault in &verdict.faults {
            println!("     {}: {}", fault.moment, fault.what);
        }
        judged += 1;
        passed += usize::from(is_right);
    }
    if judged == 0 {
        return Ok(None);
    }
    println!("{passed} of {judged} scenes as approved, in any order and at any size");
    Ok(Some(passed == judged))
}

/// `None` when no case is asked for.
fn judge_films(cli: &Cli, tolerances: &Tolerances) -> Result<Option<bool>> {
    let cases = cases::read(&cli.judge.join("pictures.tsv"))?;
    let folders = Folders::of(cli);
    let mut artist = Artist::new(cli.native)?;
    let mut results = Vec::new();
    let mut skipped = 0;
    for case in cases.iter().filter(|case| case.name.contains(&cli.only)) {
        let Some(folder) = folders.of_case(case) else {
            skipped += 1;
            continue;
        };
        let likeness = judge(case, folder, cli, &mut artist).with_context(|| case.name.clone())?;
        let tolerance = tolerances.of(&case.rule)?;
        results.push((case, tolerance.faults(&likeness), likeness));
    }
    if results.is_empty() && skipped == 0 {
        return Ok(None);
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
    if skipped > 0 {
        println!(
            "SKIPPED {skipped} cases: there is no {}. judge/load/sited-exports.ts makes it.",
            folders.reference.display()
        );
    }
    Ok(Some(passed == results.len() && !results.is_empty()))
}

struct Folders {
    /// In the repository.
    committed: PathBuf,
    /// Made on this Mac, too large to commit.
    reference: PathBuf,
}

impl Folders {
    fn of(cli: &Cli) -> Self {
        let made = || cli.judge.join("../../..").join(REFERENCE_FRAMES);
        Self {
            committed: cli.judge.join("pictures"),
            reference: cli.reference.clone().unwrap_or_else(made),
        }
    }

    /// Nothing when the whole reference folder is missing. A picture that isn't in it is an error.
    fn of_case(&self, case: &Case) -> Option<&Path> {
        if self.committed.join(picture_of(case)).exists() {
            return Some(&self.committed);
        }
        self.reference.is_dir().then_some(&self.reference)
    }
}

fn picture_of(case: &Case) -> String {
    format!("{}.png", case.name)
}

fn judge(case: &Case, folder: &Path, cli: &Cli, artist: &mut Artist) -> Result<Likeness> {
    let expected = sheet::read(&folder.join(picture_of(case)))?;
    let project = folder.join(format!("{}.uncut", case.name));
    let drawn = artist.draw(&project, case, expected.size)?;
    let likeness = compare(&expected, &drawn.picture, &drawn.ground);
    if let Some(folder) = &cli.out {
        let sheet = sheet::side_by_side(&expected, &drawn.picture, likeness.area);
        sheet::write(&sheet, &folder.join(picture_of(case)))?;
    }
    Ok(likeness)
}
