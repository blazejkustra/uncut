//! Answers the judge's cases with the Rust crates and compares them with what the TypeScript app
//! answers. The format is in judge/FORMAT.txt.

mod answer;
mod cases;
mod check;
mod checks;
mod compare;
mod edits;
mod effects;
mod files;
mod frames;
mod generate;
mod interchange;
mod keymap;
mod library;
mod plans;
mod report;
mod session;
mod sounds;
mod spoken;
mod tolerance;
mod worker;

use std::path::PathBuf;
use std::process::ExitCode;

use anyhow::Result;
use clap::{Args, Parser, Subcommand};

use crate::answer::Answerer;
use crate::check::{CheckOptions, Tally};
use crate::generate::Seeds;
use crate::tolerance::Tolerances;

#[derive(Parser)]
#[command(about = "Compares the native app with the TypeScript app, case by case")]
struct Cli {
    /// The judge's folder, with its cases, tolerances and TypeScript side
    #[arg(long, global = true, default_value = files::JUDGE_FOLDER)]
    judge: PathBuf,
    /// The built-in modules
    #[arg(long, global = true, default_value = files::MODULES_FOLDER)]
    modules: PathBuf,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Print the answer to every case, one JSON line each
    Answer {
        /// Case files or folders (default: standard input)
        paths: Vec<PathBuf>,
        /// Answer one case
        #[arg(long)]
        only: Option<String>,
    },
    /// Answer every case and compare it with its expected answer
    Check {
        /// Case files or folders (default: standard input)
        paths: Vec<PathBuf>,
        #[command(flatten)]
        options: CheckOptions,
    },
    /// Check a family's committed cases, those of past bugs and, with --seeds, fresh random ones
    Run {
        #[arg(long)]
        family: String,
        #[command(flatten)]
        seeds: Seeds,
        /// Check the cases of these functions only
        #[arg(long = "function")]
        functions: Vec<String>,
        /// Stop after this many differences
        #[arg(long, default_value_t = 20)]
        stop_after: usize,
    },
    /// Write random cases with the TypeScript side
    Generate(GenerateArgs),
    /// Compare two files of answers
    Diff {
        expected: PathBuf,
        actual: PathBuf,
        /// The cases both files answer
        #[arg(long, required = true, num_args = 1..)]
        cases: Vec<PathBuf>,
        #[arg(long)]
        tolerances: Option<PathBuf>,
    },
    /// Count passed and failed cases per family and feature, and list features without a case
    Report {
        /// Case files or folders (default: every committed case)
        paths: Vec<PathBuf>,
        /// FEATURES.tsv
        #[arg(long)]
        features: PathBuf,
    },
}

#[derive(Args)]
struct GenerateArgs {
    #[arg(long)]
    family: String,
    #[command(flatten)]
    seeds: Seeds,
    /// Default: standard output
    #[arg(long)]
    out: Option<PathBuf>,
}

fn main() -> ExitCode {
    match run(Cli::parse()) {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(error) => {
            eprintln!("judge: {error:#}");
            ExitCode::from(2)
        }
    }
}

fn run(cli: Cli) -> Result<bool> {
    let tolerances = |path: Option<PathBuf>| {
        Tolerances::read(&path.unwrap_or_else(|| cli.judge.join("tolerances.toml")))
    };
    let answerer = || Answerer::new(&cli.modules);
    match cli.command {
        Command::Answer { paths, only } => {
            answer::print_answers(&answerer()?, files::open(&paths)?, only.as_deref())?;
            Ok(true)
        }
        Command::Check { paths, options } => {
            let mut tally = Tally::new(options);
            tally.check(&answerer()?, &tolerances(None)?, files::open(&paths)?)?;
            Ok(tally.finish())
        }
        Command::Run {
            family,
            seeds,
            functions,
            stop_after,
        } => {
            let mut tally = Tally::new(CheckOptions::of_run(functions, stop_after));
            let (answerer, tolerances) = (answerer()?, tolerances(None)?);
            let committed = files::family_cases(&cli.judge, &family)?;
            tally.check(&answerer, &tolerances, files::open(&committed)?)?;
            println!("committed cases: {}", tally.summary());
            if let Some(mut generator) = seeds.start(&cli.judge, &family)? {
                tally.check(&answerer, &tolerances, vec![generator.input()?])?;
                if !tally.is_done() {
                    generator.finish()?;
                }
            }
            Ok(tally.finish())
        }
        Command::Generate(args) => generate::write(&cli.judge, &args),
        Command::Diff {
            expected,
            actual,
            cases,
            tolerances: path,
        } => compare::diff_files(&expected, &actual, &cases, &tolerances(path)?),
        Command::Report { paths, features } => {
            let paths = if paths.is_empty() {
                vec![cli.judge.join("cases")]
            } else {
                paths
            };
            report::print(&answerer()?, &tolerances(None)?, &paths, &features)
        }
    }
}
