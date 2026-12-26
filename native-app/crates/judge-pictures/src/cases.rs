use std::path::Path;

use anyhow::{Context, Result};

/// A frame of a project, and the rule that says how close its picture must be.
pub struct Case {
    pub name: String,
    pub frame: f64,
    pub rule: String,
    /// The folder of the project.
    pub project: String,
}

/// Lines of a name, a frame, a rule and a project, which is called as the case when it isn't given.
/// A `#` starts a note.
pub fn read(path: &Path) -> Result<Vec<Case>> {
    let text =
        std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
    let lines = text
        .lines()
        .filter(|line| !line.is_empty() && !line.starts_with('#'));
    lines
        .map(|line| case(line).with_context(|| line.to_owned()))
        .collect()
}

fn case(line: &str) -> Result<Case> {
    let mut fields = line.split('\t');
    let mut next = || {
        fields
            .next()
            .context("a name, a frame and a rule, with tabs between")
    };
    let name = next()?.to_owned();
    Ok(Case {
        frame: next()?.parse()?,
        rule: next()?.to_owned(),
        project: format!("{}.uncut", next().unwrap_or(&name)),
        name,
    })
}
