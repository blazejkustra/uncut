use std::path::Path;

use anyhow::{Context, Result, bail};

use crate::cases::text_of;
use crate::compare::Likeness;

const TABLE: &str = "[sounds.mix]";

/// The table of tolerances.toml for mixes.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Tolerance {
    /// The most that the level of a 100 ms window may differ, in dB.
    level_db: f64,
    /// The most that a mix may be early or late, in samples.
    offset: f64,
    /// The most that it may be longer or shorter, in samples.
    length: f64,
}

impl Tolerance {
    pub fn read(path: &Path) -> Result<Self> {
        Self::parse(&text_of(path)?).with_context(|| path.display().to_string())
    }

    fn parse(text: &str) -> Result<Self> {
        let (_, table) = text.split_once(TABLE).context("no table for mixes")?;
        let mut tolerance = Self::default();
        let settings = table
            .lines()
            .skip(1)
            .map(str::trim)
            .take_while(|line| !line.starts_with('['));
        for line in settings.filter(|line| !line.is_empty() && !line.starts_with('#')) {
            let (key, value) = line.split_once(" = ").context("expected `key = value`")?;
            match key {
                "level" => tolerance.level_db = value.parse()?,
                "offset" => tolerance.offset = value.parse()?,
                "length" => tolerance.length = value.parse()?,
                "reason" => {}
                _ => bail!("unknown setting {key:?}"),
            }
        }
        Ok(tolerance)
    }

    pub fn faults(&self, likeness: &Likeness) -> Vec<String> {
        let mut faults = Vec::new();
        if likeness.level_db > self.level_db {
            faults.push(format!("a window is off by more than {} dB", self.level_db));
        }
        if likeness.offset.unsigned_abs() as f64 > self.offset {
            faults.push(format!("{} samples late", likeness.offset));
        }
        if likeness.longer.unsigned_abs() as f64 > self.length {
            faults.push(format!("{} samples longer", likeness.longer));
        }
        faults
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_its_own_table() {
        let text = "[rules.a]\nabsolute = 0\n\n[sounds.mix]\nlevel = 0.5\noffset = 24\nlength = 1\nreason = \"x\"\n\n[pictures.a]\nedge = 3\n";
        let expected = Tolerance {
            level_db: 0.5,
            offset: 24.0,
            length: 1.0,
        };
        assert_eq!(Tolerance::parse(text).unwrap(), expected);
        assert!(Tolerance::parse("[rules.a]\n").is_err());
    }
}
