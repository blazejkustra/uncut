use std::fs::File;
use std::io::{BufRead, BufReader, stdin};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};

pub const JUDGE_FOLDER: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../judge");
pub const MODULES_FOLDER: &str =
    concat!(env!("CARGO_MANIFEST_DIR"), "/../../../spec/modules/builtin");

/// A stream of lines and where it comes from.
pub struct Input {
    pub name: String,
    pub lines: Box<dyn BufRead>,
}

/// Every case file under the paths, in the order of their names, or standard input without paths.
pub fn open(paths: &[PathBuf]) -> Result<Vec<Input>> {
    if paths.is_empty() {
        return Ok(vec![Input {
            name: "standard input".to_string(),
            lines: Box::new(BufReader::new(stdin())),
        }]);
    }
    let mut files = Vec::new();
    for path in paths {
        find_case_files(path, &mut files)?;
    }
    files.iter().map(|path| open_file(path)).collect()
}

pub fn open_file(path: &Path) -> Result<Input> {
    let file = File::open(path).with_context(|| format!("opening {}", path.display()))?;
    Ok(Input {
        name: path.display().to_string(),
        lines: Box::new(BufReader::new(file)),
    })
}

fn find_case_files(path: &Path, files: &mut Vec<PathBuf>) -> Result<()> {
    if path.is_dir() {
        let mut entries: Vec<_> = path
            .read_dir()?
            .map(|entry| entry.map(|entry| entry.path()))
            .collect::<std::io::Result<_>>()?;
        entries.sort();
        for entry in entries {
            if !entry.ends_with(".DS_Store") {
                find_case_files(&entry, files)?;
            }
        }
    } else if !path.exists() {
        bail!("{} doesn't exist", path.display());
    } else if path
        .extension()
        .is_some_and(|extension| extension == "jsonl")
    {
        files.push(path.to_path_buf());
    }
    Ok(())
}

/// A family's committed cases, and the regressions of every family when there are any.
pub fn family_cases(judge: &Path, family: &str) -> Result<Vec<PathBuf>> {
    let cases = judge.join("cases");
    let own = cases.join(family);
    if !own.is_dir() {
        bail!("no family {family:?}: {} doesn't exist", own.display());
    }
    let regressions = cases.join("regressions");
    Ok([own, regressions]
        .into_iter()
        .filter(|path| path.is_dir())
        .collect())
}
