use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

use anyhow::{Context, Result, bail};
use serde::Deserialize;
use serde_json::Value;
use uncut_audio::LoudnessGain;
use uncut_core::Envelope;

/// A project and what is known about its media. Its sound is in `<name>.flac`.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Case {
    pub name: String,
    pub project: Value,
    #[serde(default)]
    envelopes: HashMap<String, Runs>,
    /// It plays at another speed at its own pitch, so it is compared by what is heard.
    #[serde(default)]
    pub is_stretched: bool,
    pub target_lufs: Option<f64>,
    /// The gain the TypeScript app found for this target.
    pub loudness_gain_db: Option<f64>,
}

#[derive(Deserialize)]
struct Runs {
    rate: f64,
    /// So many windows of a level in dB.
    runs: Vec<(usize, f32)>,
}

impl Case {
    pub fn envelope(&self, media: &str) -> Option<Arc<Envelope>> {
        let Runs { rate, runs } = self.envelopes.get(media)?;
        let windows = runs
            .iter()
            .flat_map(|(count, db)| std::iter::repeat_n(*db, *count));
        Some(Arc::new(Envelope::new(*rate, windows.collect())))
    }

    pub fn note(&self, own: Option<LoudnessGain>) -> String {
        let (Some(own), Some(theirs)) = (own, self.loudness_gain_db) else {
            return String::new();
        };
        format!(
            "gain {} dB to {:.1} LUFS, the TypeScript app's {theirs} dB",
            own.gain_db, own.lufs
        )
    }
}

pub fn read(path: &Path) -> Result<Vec<Case>> {
    let lines = text_of(path)?;
    lines
        .lines()
        .map(|line| serde_json::from_str(line).with_context(|| path.display().to_string()))
        .collect()
}

/// Cases that can't pass before another lane is done: lines of a name and the lane.
pub struct Waiting(HashMap<String, String>);

impl Waiting {
    pub fn read(path: &Path) -> Result<Self> {
        let text = text_of(path)?;
        let lines = text.lines().filter(|line| !line.starts_with('#'));
        let pairs = lines.map(|line| {
            let (name, lane) = line.split_once('\t').context("a name and a lane")?;
            Ok((name.to_owned(), lane.to_owned()))
        });
        Ok(Self(pairs.collect::<Result<_>>()?))
    }

    pub fn lane_of(&self, name: &str) -> Option<&str> {
        self.0.get(name).map(String::as_str)
    }
}

/// Meant differences: lines of a name, what the judge says of the case, and why.
pub struct Accepted(HashMap<String, String>);

impl Accepted {
    pub fn read(path: &Path) -> Result<Self> {
        let text = text_of(path)?;
        let lines = text.lines().filter(|line| !line.starts_with('#'));
        let pairs = lines.map(|line| match line.split('\t').collect::<Vec<_>>()[..] {
            [name, said, _why] => Ok((name.to_owned(), said.to_owned())),
            _ => bail!("expected a name, a difference and a reason: {line}"),
        });
        Ok(Self(pairs.collect::<Result<_>>()?))
    }

    pub fn of(&self, name: &str) -> Option<&str> {
        self.0.get(name).map(String::as_str)
    }
}

pub fn text_of(path: &Path) -> Result<String> {
    std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))
}
