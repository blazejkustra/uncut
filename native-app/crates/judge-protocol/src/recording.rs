use std::fs;
use std::path::Path;

use anyhow::{Context, Result};
use serde::Deserialize;
use serde_json::Value;

#[derive(Deserialize)]
struct Raw {
    connection: String,
    id: u64,
    #[serde(flatten)]
    said: Said,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Said {
    Request { method: String, payload: Value },
    Reply(Value),
    Error(Value),
    Event(Value),
    File(Placed),
}

/// A file that has to be there from now on.
#[derive(Deserialize)]
pub struct Placed {
    pub path: String,
    /// None is the tone of protocol/sounds.json.
    pub text: Option<String>,
    #[serde(default)]
    pub runs: bool,
}

/// One line of a recording. Its number counts from 1.
pub struct Line {
    pub number: usize,
    pub connection: String,
    pub id: u64,
    pub said: Said,
}

pub fn read(path: &Path) -> Result<Vec<Line>> {
    let text = fs::read_to_string(path).with_context(|| path.display().to_string())?;
    let lines = text.lines().enumerate().map(|(index, line)| {
        let number = index + 1;
        let raw: Raw = serde_json::from_str(line).with_context(|| format!("line {number}"))?;
        Ok(Line {
            number,
            connection: raw.connection,
            id: raw.id,
            said: raw.said,
        })
    });
    lines.collect()
}
