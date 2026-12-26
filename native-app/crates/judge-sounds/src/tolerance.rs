use std::collections::HashMap;
use std::path::Path;

use anyhow::{Context, Result, bail};

use crate::cases::text_of;
use crate::compare::Likeness;
use crate::stretched;

/// The tables of tolerances.toml for mixes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tolerance {
    mix: Mix,
    stretched: Stretched,
}

/// `[sounds.mix]`
#[derive(Clone, Copy, Debug, PartialEq)]
struct Mix {
    /// The most that the level of a 100 ms window may differ, in dB.
    level_db: f64,
    /// The most that a mix may be early or late, in samples.
    offset: f64,
    /// The most that it may be longer or shorter, in samples.
    length: f64,
}

/// `[sounds.stretched]`, for sounds that keep their pitch at another speed.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Stretched {
    /// The most that the level of a second may differ, in dB.
    level_db: f64,
    /// The most that it may be early or late in the middle of all seconds, and in the worst one.
    lag_ms: f64,
    worst_lag_ms: f64,
    pitch_cents: f64,
    /// The most that a third of an octave may differ, in dB.
    band_db: f64,
    /// The most that it may be longer or shorter, in samples.
    length: f64,
}

impl Tolerance {
    pub fn read(path: &Path) -> Result<Self> {
        Self::parse(&text_of(path)?).with_context(|| path.display().to_string())
    }

    fn parse(text: &str) -> Result<Self> {
        let [mix, stretched] =
            ["[sounds.mix]", "[sounds.stretched]"].map(|name| Table::of(text, name));
        let (mut mix, mut stretched) = (mix?, stretched?);
        let tolerance = Self {
            mix: Mix {
                level_db: mix.take("level")?,
                offset: mix.take("offset")?,
                length: mix.take("length")?,
            },
            stretched: Stretched {
                level_db: stretched.take("level")?,
                lag_ms: stretched.take("lag")?,
                worst_lag_ms: stretched.take("worst-lag")?,
                pitch_cents: stretched.take("pitch")?,
                band_db: stretched.take("band")?,
                length: stretched.take("length")?,
            },
        };
        mix.is_used_up()?;
        stretched.is_used_up()?;
        Ok(tolerance)
    }

    pub fn faults(&self, likeness: &Likeness) -> Vec<String> {
        let allowed = &self.mix;
        let mut faults = Vec::new();
        if likeness.level_db > allowed.level_db {
            faults.push(format!(
                "a window is off by more than {} dB",
                allowed.level_db
            ));
        }
        if likeness.offset.unsigned_abs() as f64 > allowed.offset {
            faults.push(format!("{} samples late", likeness.offset));
        }
        faults.extend(too_long(likeness.longer, allowed.length));
        faults
    }

    pub fn faults_of_stretched(&self, likeness: &stretched::Likeness) -> Vec<String> {
        let allowed = &self.stretched;
        let checks = [
            (likeness.level_db, allowed.level_db, "dB louder in a second"),
            (likeness.lag_ms, allowed.lag_ms, "ms late"),
            (
                likeness.worst_lag_ms,
                allowed.worst_lag_ms,
                "ms late in a second",
            ),
            (likeness.pitch_cents, allowed.pitch_cents, "cents higher"),
            (
                likeness.band_db,
                allowed.band_db,
                "dB more of some frequencies",
            ),
        ];
        let faults = checks.into_iter().filter(|(is, most, _)| is.abs() > *most);
        let faults = faults.map(|(is, _, what)| format!("{is:.1} {what}"));
        faults
            .chain(too_long(likeness.longer, allowed.length))
            .collect()
    }
}

fn too_long(longer: isize, allowed: f64) -> Option<String> {
    (longer.unsigned_abs() as f64 > allowed).then(|| format!("{longer} samples longer"))
}

struct Table<'a>(HashMap<&'a str, &'a str>);

impl<'a> Table<'a> {
    fn of(text: &'a str, name: &str) -> Result<Self> {
        let (_, table) = text
            .split_once(name)
            .with_context(|| format!("no table {name}"))?;
        let settings = table
            .lines()
            .skip(1)
            .map(str::trim)
            .take_while(|line| !line.starts_with('['));
        let settings = settings.filter(|line| !line.is_empty() && !line.starts_with('#'));
        let pairs = settings.map(|line| line.split_once(" = ").context("expected `key = value`"));
        Ok(Self(pairs.collect::<Result<_>>()?))
    }

    fn take(&mut self, key: &str) -> Result<f64> {
        let value = self.0.remove(key).with_context(|| format!("no {key}"))?;
        value.parse().with_context(|| format!("{key} = {value}"))
    }

    fn is_used_up(&self) -> Result<()> {
        match self.0.keys().find(|key| **key != "reason") {
            Some(key) => bail!("unknown setting {key:?}"),
            None => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_its_own_tables() {
        let mix = "[sounds.mix]\nlevel = 0.5\noffset = 24\nlength = 1\nreason = \"x\"\n\n";
        let stretched = "[sounds.stretched]\nlevel = 1\nlag = 7\nworst-lag = 30\npitch = 15\nband = 3\nlength = 1\n\n[pictures.a]\nedge = 3\n";
        let expected = Tolerance {
            mix: Mix {
                level_db: 0.5,
                offset: 24.0,
                length: 1.0,
            },
            stretched: Stretched {
                level_db: 1.0,
                lag_ms: 7.0,
                worst_lag_ms: 30.0,
                pitch_cents: 15.0,
                band_db: 3.0,
                length: 1.0,
            },
        };
        let text = format!("[rules.a]\nabsolute = 0\n\n{mix}{stretched}");
        assert_eq!(Tolerance::parse(&text).unwrap(), expected);
        assert!(Tolerance::parse(mix).is_err());
        assert!(Tolerance::parse(&text.replace("lag = 7", "lagg = 7")).is_err());
    }
}
