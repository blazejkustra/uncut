//! The `[pictures.*]` tables of tolerances.toml.

use std::collections::HashMap;
use std::path::Path;

use anyhow::{Context, Result, bail};

use crate::compare::Likeness;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Tolerance {
    /// The least structural similarity of the grey pictures.
    pub similarity: f64,
    /// The most that the mean colour of a region may differ, of 255.
    pub colour: f64,
    /// The most pixels that an edge of the drawn box may be off.
    pub edge: f64,
}

pub struct Tolerances(HashMap<String, Tolerance>);

impl Tolerances {
    pub fn read(path: &Path) -> Result<Self> {
        let text =
            std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
        Self::parse(&text).with_context(|| path.display().to_string())
    }

    fn parse(text: &str) -> Result<Self> {
        let mut found: HashMap<String, Tolerance> = HashMap::new();
        let mut table: Option<String> = None;
        for line in text.lines().map(str::trim) {
            if line.starts_with('[') {
                let name = line.strip_prefix("[pictures.");
                table = name
                    .and_then(|name| name.strip_suffix(']'))
                    .map(str::to_owned);
                continue;
            }
            let Some(name) = &table else { continue };
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let (key, value) = line.split_once(" = ").context("expected `key = value`")?;
            let tolerance = found.entry(name.clone()).or_default();
            match key {
                "similarity" => tolerance.similarity = value.parse()?,
                "colour" => tolerance.colour = value.parse()?,
                "edge" => tolerance.edge = value.parse()?,
                "reason" => {}
                _ => bail!("unknown setting {key:?}"),
            }
        }
        Ok(Self(found))
    }

    pub fn of(&self, rule: &str) -> Result<Tolerance> {
        let found = self.0.get(rule).copied();
        found.with_context(|| format!("no rule [pictures.{rule}]"))
    }
}

impl Tolerance {
    pub fn faults(&self, likeness: &Likeness) -> Vec<String> {
        let mut faults = Vec::new();
        if likeness.similarity < self.similarity {
            faults.push(format!("similarity below {}", self.similarity));
        }
        if likeness.colour > self.colour {
            faults.push(format!("a region is off by more than {}", self.colour));
        }
        if likeness.edge > self.edge {
            faults.push(format!(
                "the drawn box is off by more than {} px",
                self.edge
            ));
        }
        faults
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TEXT: &str = "[rules.a]\nabsolute = 0\n\n[pictures.plain]\nsimilarity = 0.9\ncolour = 2\nedge = 1\nreason = \"x\"\n";

    #[test]
    fn reads_only_the_rules_of_pictures() {
        let tolerances = Tolerances::parse(TEXT).unwrap();
        let expected = Tolerance {
            similarity: 0.9,
            colour: 2.0,
            edge: 1.0,
        };
        assert_eq!(tolerances.of("plain").unwrap(), expected);
        assert!(tolerances.of("a").is_err());
        assert!(Tolerances::parse("[pictures.a]\ncolor = 1").is_err());
    }
}
