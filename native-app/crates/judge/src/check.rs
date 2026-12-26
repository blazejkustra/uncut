use anyhow::Result;
use clap::Args;
use serde_json::Value;

use crate::answer::Answerer;
use crate::cases::{self, Case, Line, Projects};
use crate::compare::answer_difference;
use crate::edits::only_applies;
use crate::files::Input;
use crate::tolerance::Tolerances;

/// Which cases to check while the crates can't answer all of a family.
#[derive(Args, Clone, Default)]
pub struct Choice {
    /// Check the cases of these functions only
    #[arg(long = "function")]
    functions: Vec<String>,
    /// Leave out the editing sessions that need more than applying ops: links, newer edits, undo
    #[arg(long)]
    only_applies: bool,
}

impl Choice {
    fn includes(&self, projects: &Projects, case: &Case) -> Result<bool> {
        let is_chosen = self.functions.is_empty() || self.functions.contains(&case.function);
        Ok(is_chosen && !(self.only_applies && needs_more(projects, case)?))
    }
}

fn needs_more(projects: &Projects, case: &Case) -> Result<bool> {
    if case.function != "edit.session" {
        return Ok(false);
    }
    let project = projects.resolve(&case.input["project"])?;
    let expected = case.expect.as_ref();
    Ok(!expected.is_some_and(|expected| only_applies(&case.input, &project, expected)))
}

#[derive(Args, Clone, Default)]
pub struct CheckOptions {
    /// Check the cases of one family
    #[arg(long)]
    family: Option<String>,
    /// Check one case
    #[arg(long)]
    only: Option<String>,
    #[command(flatten)]
    choice: Choice,
    /// Stop after this many differences
    #[arg(long, default_value_t = 20)]
    stop_after: usize,
}

impl CheckOptions {
    /// For a family that is already chosen.
    pub fn of_run(choice: Choice, stop_after: usize) -> Self {
        Self {
            choice,
            stop_after,
            ..Self::default()
        }
    }

    fn includes(&self, projects: &Projects, case: &Case) -> Result<bool> {
        let is_chosen = self
            .family
            .as_ref()
            .is_none_or(|family| family == case.family())
            && self.only.as_ref().is_none_or(|only| *only == case.id);
        Ok(is_chosen && self.choice.includes(projects, case)?)
    }
}

/// The count of cases checked so far, over all inputs.
pub struct Tally {
    options: CheckOptions,
    checked: usize,
    differing: usize,
}

impl Tally {
    pub fn new(options: CheckOptions) -> Self {
        Self {
            options,
            checked: 0,
            differing: 0,
        }
    }

    /// Answers and compares every case of the inputs, and prints each difference.
    pub fn check(
        &mut self,
        answerer: &Answerer,
        tolerances: &Tolerances,
        inputs: Vec<Input>,
    ) -> Result<()> {
        let mut projects = Projects::default();
        for line in inputs.into_iter().flat_map(cases::read) {
            if self.is_done() {
                break;
            }
            match line? {
                Line::Definition { name, project } => projects.define(name, project),
                Line::Case(case) if self.options.includes(&projects, &case)? => {
                    let actual = answerer.answer(&projects, &case);
                    let found = verdict(&projects, tolerances, &case, &actual)?;
                    self.count(&case, found);
                }
                Line::Case(_) => {}
            }
        }
        Ok(())
    }

    fn count(&mut self, case: &Case, difference: Option<String>) {
        self.checked += 1;
        if let Some(difference) = difference {
            self.differing += 1;
            println!("DIFFERS {} {difference}", case.id);
        }
    }

    pub fn is_done(&self) -> bool {
        self.differing >= self.options.stop_after
    }

    pub fn summary(&self) -> String {
        let agreeing = self.checked - self.differing;
        format!("{agreeing} of {} cases agree", self.checked)
    }

    /// Prints the count. Whether every case agrees, and there is at least one.
    pub fn finish(self) -> bool {
        println!("{}", self.summary());
        self.checked > 0 && self.differing == 0
    }
}

/// How an answer differs from what its case expects.
pub fn verdict(
    projects: &Projects,
    tolerances: &Tolerances,
    case: &Case,
    actual: &Value,
) -> Result<Option<String>> {
    match &case.expect {
        Some(expected) => answer_difference(projects, tolerances, case, expected, actual),
        None => Ok(Some("the case has no expected answer".to_string())),
    }
}
