use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use serde_json::Value;

use crate::answer::Answerer;
use crate::cases::{self, Case, Line, Projects};
use crate::check::verdict;
use crate::files;
use crate::tolerance::Tolerances;

/// How the cases of one family or feature went.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Counts {
    passed: usize,
    failed: usize,
    missing: usize,
}

#[derive(Clone, Copy)]
enum Outcome {
    Passed,
    Failed,
    /// Rust has no function for the case yet.
    Missing,
}

impl Counts {
    fn add(&mut self, outcome: Outcome) {
        match outcome {
            Outcome::Passed => self.passed += 1,
            Outcome::Failed => self.failed += 1,
            Outcome::Missing => self.missing += 1,
        }
    }
}

/// A row of FEATURES.tsv.
struct Feature {
    id: String,
    is_judged: bool,
    is_accepted: bool,
}

/// Prints the report. Whether every case that Rust can answer passed.
pub fn print(
    answerer: &Answerer,
    tolerances: &Tolerances,
    paths: &[PathBuf],
    features: &Path,
) -> Result<bool> {
    let features = read_features(features)?;
    let (families, by_feature) = count(answerer, tolerances, paths)?;
    print_counts("Families", &families);
    print_counts("Features", &by_feature);
    let accepted = features
        .iter()
        .filter(|feature| feature.is_accepted)
        .count();
    println!("\nAccepted differences: {accepted}");
    print_without_case(&features, &by_feature);
    Ok(families.values().all(|counts| counts.failed == 0))
}

type CountsByName = BTreeMap<String, Counts>;

fn count(
    answerer: &Answerer,
    tolerances: &Tolerances,
    paths: &[PathBuf],
) -> Result<(CountsByName, CountsByName)> {
    let mut families = CountsByName::new();
    let mut features = CountsByName::new();
    let mut projects = Projects::default();
    for line in files::open(paths)?.into_iter().flat_map(cases::read) {
        let case = match line? {
            Line::Definition { name, project } => {
                projects.define(name, project);
                continue;
            }
            Line::Case(case) => case,
        };
        let outcome = outcome(answerer, tolerances, &projects, &case)?;
        let family = families.entry(case.family().to_string()).or_default();
        family.add(outcome);
        let names: BTreeSet<_> = case.covers.iter().chain([&case.feature]).collect();
        for name in names {
            features.entry(name.clone()).or_default().add(outcome);
        }
    }
    Ok((families, features))
}

fn outcome(
    answerer: &Answerer,
    tolerances: &Tolerances,
    projects: &Projects,
    case: &Case,
) -> Result<Outcome> {
    if !answerer.knows(&case.function) {
        return Ok(Outcome::Missing);
    }
    let actual: Value = answerer.answer(projects, case);
    Ok(match verdict(projects, tolerances, case, &actual)? {
        None => Outcome::Passed,
        Some(_) => Outcome::Failed,
    })
}

fn print_counts(title: &str, counts: &CountsByName) {
    println!("\n{title}\n{:>9}{:>9}{:>9}", "passed", "failed", "missing");
    for (name, counts) in counts {
        let Counts {
            passed,
            failed,
            missing,
        } = counts;
        println!("{passed:>9}{failed:>9}{missing:>9}  {name}");
    }
}

fn print_without_case(features: &[Feature], judged: &CountsByName) {
    let without: Vec<_> = features
        .iter()
        .filter(|feature| feature.is_judged && !judged.contains_key(&feature.id))
        .collect();
    println!("\nRows judged by data that have no case: {}", without.len());
    for feature in without {
        println!("  {}", feature.id);
    }
}

fn read_features(path: &Path) -> Result<Vec<Feature>> {
    let text = std::fs::read_to_string(path).with_context(|| path.display().to_string())?;
    let mut rows = text
        .lines()
        .map(|line| line.split('\t').collect::<Vec<_>>());
    let names = rows.next().context("FEATURES.tsv is empty")?;
    let column = |name: &str| {
        let position = names.iter().position(|column| *column == name);
        position.with_context(|| format!("no column {name:?} in {}", path.display()))
    };
    let (id, judge, status) = (column("id")?, column("judge")?, column("status")?);
    rows.enumerate()
        .map(|(index, row)| {
            let cell = |column: usize| {
                row.get(column)
                    .with_context(|| format!("{}, row {}: too short", path.display(), index + 2))
            };
            Ok(Feature {
                id: cell(id)?.to_string(),
                is_judged: cell(judge)?.contains("data diff"),
                is_accepted: cell(status)?.starts_with("accepted"),
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_rows_by_the_names_of_their_columns() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("FEATURES.tsv");
        let text = "id\tjudge\tstatus\na\tdata diff\ttodo\nb\tmanual\taccepted: smaller\n";
        std::fs::write(&path, text).unwrap();
        let features = read_features(&path).unwrap();
        assert!(features[0].is_judged && !features[0].is_accepted);
        assert!(!features[1].is_judged && features[1].is_accepted);
        std::fs::write(&path, "id\tjudge\na\tb\n").unwrap();
        assert!(read_features(&path).is_err());
    }
}
