use std::collections::HashMap;
use std::path::Path;

use anyhow::{Context, Result, bail};

/// How far two numbers may be apart when at least one of them has a fraction.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rule {
    pub absolute: f64,
    pub relative: f64,
}

impl Rule {
    pub fn accepts(self, expected: f64, actual: f64) -> bool {
        if expected == actual {
            return true;
        }
        if expected.fract() == 0.0 && actual.fract() == 0.0 {
            return false;
        }
        let gap = (expected - actual).abs();
        gap <= self.absolute || gap <= self.relative * expected.abs().max(actual.abs())
    }
}

/// The rules of tolerances.toml by name.
pub struct Tolerances(HashMap<String, Rule>);

impl Tolerances {
    pub fn read(path: &Path) -> Result<Self> {
        let text =
            std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
        Self::parse(&text).with_context(|| path.display().to_string())
    }

    /// The part of TOML the file uses: `[rules.name]`, numbers and a reason. The tables of
    /// `judge-pictures` are skipped.
    fn parse(text: &str) -> Result<Self> {
        let mut rules = HashMap::new();
        let mut current: Option<&mut Rule> = None;
        let mut is_for_pictures = false;
        for line in text.lines().map(str::trim) {
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            if line.starts_with('[') {
                is_for_pictures = line.starts_with("[pictures.");
            }
            if is_for_pictures {
                continue;
            }
            if let Some(name) = line
                .strip_prefix("[rules.")
                .and_then(|rest| rest.strip_suffix(']'))
            {
                current = Some(rules.entry(name.to_string()).or_default());
                continue;
            }
            let (key, value) = line.split_once(" = ").context("expected `key = value`")?;
            let rule = current.as_mut().context("a setting outside a rule")?;
            match key {
                "absolute" => rule.absolute = value.parse()?,
                "relative" => rule.relative = value.parse()?,
                "reason" => {}
                _ => bail!("unknown setting {key:?}"),
            }
        }
        Ok(Self(rules))
    }

    pub fn rule(&self, name: &str) -> Option<Rule> {
        self.0.get(name).copied()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_rules() {
        let text = "# note\n\n[rules.float]\nabsolute = 1e-9\nrelative = 0\nreason = \"x\"\n";
        let rule = Tolerances::parse(text).unwrap().rule("float").unwrap();
        assert_eq!(
            rule,
            Rule {
                absolute: 1e-9,
                relative: 0.0
            }
        );
        let mixed = format!("[pictures.a]\nedge = 1\n{text}");
        let mixed = Tolerances::parse(&mixed).unwrap();
        assert!(mixed.rule("float").is_some() && mixed.rule("a").is_none());
        assert!(Tolerances::parse("absolute = 1").is_err());
        assert!(Tolerances::parse("[rules.a]\nabslute = 1").is_err());
    }

    #[test]
    fn whole_numbers_must_be_equal() {
        let rule = Rule {
            absolute: 2.0,
            relative: 0.0,
        };
        assert!(!rule.accepts(1.0, 2.0));
        assert!(rule.accepts(1.0, 2.5));
        assert!(!rule.accepts(1.0, 3.5));
        assert!(rule.accepts(0.0, -0.0));
    }
}
