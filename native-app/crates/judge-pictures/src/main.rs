//! Draws frames of projects with the Rust compositor and compares them with what the TypeScript app
//! exports, and scripts with their approved pictures. Cases are in judge/pictures.tsv,
//! judge/components.tsv, judge/effects.tsv, judge/shaders.tsv, judge/captions.tsv and
//! judge/scenes.tsv, how far a picture may be off in judge/tolerances.toml.

mod cases;
mod compare;
mod draw;
mod scenes;
mod sheet;
mod speed;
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

/// Cases whose reference pictures were made together.
struct Set {
    list: &'static str,
    /// In the folder of reference pictures.
    folder: &'static str,
    made_by: &'static str,
}

const SETS: [Set; 5] = [
    Set {
        list: "pictures.tsv",
        folder: "frames-sited",
        made_by: "judge/load/sited-exports.ts",
    },
    Set {
        list: "components.tsv",
        folder: "components",
        made_by: "judge/load/component-exports.ts",
    },
    Set {
        list: "effects.tsv",
        folder: "effects",
        made_by: "judge/load/effect-exports.ts",
    },
    Set {
        list: "shaders.tsv",
        folder: "shaders",
        made_by: "judge/load/shader-exports.ts",
    },
    Set {
        list: "captions.tsv",
        folder: "captions",
        made_by: "judge/load/caption-exports.ts",
    },
];
const REFERENCES: &str = "uncut-reference/native-reference";

#[derive(Parser)]
#[command(about = "Compares pictures of the native app with exports of the TypeScript app")]
struct Cli {
    /// The folder with the pictures and projects of the cases that aren't in judge/pictures,
    /// `native-reference` of the reference app beside this repository when it isn't given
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
    /// Only the cases of this list, named without ".tsv"
    #[arg(long)]
    set: Option<String>,
    /// Decode with VideoToolbox and draw its pictures without a copy, as the Mac app does
    #[arg(long)]
    native: bool,
    /// Take what the scripts in judge/scenes draw now as right. Look at the pictures afterwards.
    #[arg(long)]
    approve: bool,
    /// Measure how long frames of the scenes, components and effects take instead of judging them
    #[arg(long)]
    speed: bool,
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
    if cli.speed {
        return speed::measure(cli);
    }
    let mut verdicts = Vec::new();
    let is_asked = |list: &str| {
        let set = cli.set.as_deref();
        set.is_none_or(|set| list.trim_end_matches(".tsv") == set)
    };
    for set in SETS.iter().filter(|set| is_asked(set.list)) {
        verdicts.extend(judge_films(cli, &tolerances, set)?);
    }
    if is_asked("scenes") {
        verdicts.extend(judge_scenes(cli, &tolerances)?);
    }
    if verdicts.is_empty() {
        bail!("no case is named like {:?}", cli.only);
    }
    Ok(verdicts.into_iter().all(|is_right| is_right))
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
        println!(
            "{mark} {:<24} {}   as an export {}",
            scene.name, verdict.worst, verdict.worst_size
        );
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
fn judge_films(cli: &Cli, tolerances: &Tolerances, set: &Set) -> Result<Option<bool>> {
    let cases = cases::read(&cli.judge.join(set.list))?;
    let folders = Folders::of(cli, set);
    let mut artist = Artist::new(cli.native)?;
    let others = [artist.twin(cli.native)?, artist.twin(cli.native)?];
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
        let verdict = Verdict::of(case, faults);
        println!(
            "{} {:<24} {likeness}  {}",
            verdict.mark(),
            case.name,
            faults.join(", ")
        );
        match (verdict, &case.open) {
            (Verdict::Open, Some(why)) => println!("     known and open: {why}"),
            (Verdict::Right, Some(_)) => println!("     no longer open: its note can go"),
            _ => {}
        }
    }
    let count = |wanted| {
        let verdicts = results
            .iter()
            .map(|(case, faults, _)| Verdict::of(case, faults));
        verdicts.filter(|verdict| *verdict == wanted).count()
    };
    let (passed, open, failed) = (
        count(Verdict::Right),
        count(Verdict::Open),
        count(Verdict::Wrong),
    );
    println!("{passed} of {} within their tolerances", results.len());
    if open > 0 {
        println!("{open} known and open, which don't count as passed");
    }
    if skipped > 0 {
        println!(
            "SKIPPED {skipped} cases: there is no {}. {} makes it.",
            folders.reference.display(),
            set.made_by
        );
    }
    let changed = drawn_in_another_order(&cases, &folders, cli, others)?;
    for name in &changed {
        println!("FAIL {name}: another picture when drawn in another order");
    }
    Ok(Some(
        failed == 0 && !results.is_empty() && changed.is_empty(),
    ))
}

#[derive(Clone, Copy, PartialEq)]
enum Verdict {
    Right,
    /// Outside its rule, as the list of the cases says.
    Open,
    Wrong,
}

impl Verdict {
    fn of(case: &Case, faults: &[String]) -> Self {
        match (faults.is_empty(), &case.open) {
            (true, _) => Self::Right,
            (false, Some(_)) => Self::Open,
            (false, None) => Self::Wrong,
        }
    }

    fn mark(self) -> &'static str {
        match self {
            Self::Right => "ok  ",
            Self::Open => "OPEN",
            Self::Wrong => "FAIL",
        }
    }
}

/// The cases whose picture depends on what was drawn before them.
fn drawn_in_another_order(
    cases: &[Case],
    folders: &Folders,
    cli: &Cli,
    [mut artist, mut other]: [Artist; 2],
) -> Result<Vec<String>> {
    let wanted = cases.iter().filter(|case| case.name.contains(&cli.only));
    let wanted: Vec<_> = wanted
        .filter_map(|case| Some((case, folders.of_case(case)?.join(&case.project))))
        .collect();
    let in_order: Result<Vec<_>> = wanted
        .iter()
        .map(|(case, folder)| artist.sketch(folder, case))
        .collect();
    let in_order = in_order?;
    let mut changed = Vec::new();
    for index in shuffled(wanted.len()) {
        let (case, folder) = &wanted[index];
        if other.sketch(folder, case)? != in_order[index] {
            changed.push(case.name.clone());
        }
    }
    Ok(changed)
}

/// Every index once, far from the one before it.
fn shuffled(count: usize) -> impl Iterator<Item = usize> {
    const STRIDE: usize = 7919;
    (0..count).map(move |index| (index * STRIDE + count / 2) % count)
}

struct Folders {
    /// In the repository.
    committed: PathBuf,
    /// Made on this Mac, too large to commit.
    reference: PathBuf,
}

impl Folders {
    fn of(cli: &Cli, set: &Set) -> Self {
        let made = || cli.judge.join("../../..").join(REFERENCES);
        Self {
            committed: cli.judge.join("pictures"),
            reference: cli.reference.clone().unwrap_or_else(made).join(set.folder),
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
    let project = folder.join(&case.project);
    let drawn = artist.draw(&project, case, expected.size)?;
    let likeness = compare(&expected, &drawn.picture, &drawn.ground);
    if let Some(folder) = &cli.out {
        let sheet = sheet::side_by_side(&expected, &drawn.picture, likeness.area);
        sheet::write(&sheet, &folder.join(picture_of(case)))?;
    }
    Ok(likeness)
}
