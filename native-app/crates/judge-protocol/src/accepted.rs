use std::fs;
use std::path::Path;

use anyhow::{Context, Result, bail};

/// The differences of accepted.tsv.
pub struct Accepted(Vec<Difference>);

struct Difference {
    method: String,
    kind: Kind,
}

enum Kind {
    Absent(String),
    Waits,
}

impl Accepted {
    pub fn read(path: &Path) -> Result<Self> {
        let text = fs::read_to_string(path).with_context(|| path.display().to_string())?;
        let lines = text.lines().filter(|line| !line.starts_with('#'));
        let differences = lines.map(|line| difference(line).with_context(|| line.to_string()));
        Ok(Self(differences.collect::<Result<_>>()?))
    }

    /// The keys an answer of this method has to leave out.
    pub fn absent_from<'a>(&'a self, method: &'a str) -> impl Iterator<Item = &'a str> {
        self.of(method).filter_map(|kind| match kind {
            Kind::Absent(key) => Some(key.as_str()),
            Kind::Waits => None,
        })
    }

    /// Whether nobody has built the method yet.
    pub fn waits(&self, method: &str) -> bool {
        self.of(method).any(|kind| matches!(kind, Kind::Waits))
    }

    fn of<'a>(&'a self, method: &'a str) -> impl Iterator<Item = &'a Kind> {
        let same = self.0.iter().filter(move |known| known.method == method);
        same.map(|known| &known.kind)
    }
}

fn difference(line: &str) -> Result<Difference> {
    let mut columns = line.split('\t');
    let method = columns.next().context("no method")?.to_string();
    let what = columns.next().context("no difference")?;
    columns.next().context("no reason")?;
    let kind = match what.split_once(' ') {
        Some(("absent", key)) => Kind::Absent(key.to_string()),
        Some(("waits", _)) => Kind::Waits,
        _ => bail!("unknown difference {what:?}"),
    };
    Ok(Difference { method, kind })
}
