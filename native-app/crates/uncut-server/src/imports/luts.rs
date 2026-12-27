//! `.cube` files among the imported files: their colour tables become looks of the project.

use std::fs;
use std::path::Path;
use std::sync::Arc;

use serde_json::{Value, json};
use uncut_core::effects::{MAX_PROJECT_LUTS, read_cube};
use uncut_model::{JsonField, Project, ProjectLut};

use super::job::{File, Left};
use crate::paths::name_of;

const MOST_BYTES: u64 = 100 * 1024 * 1024;

pub(super) struct Lut {
    file: File,
    table: Arc<ProjectLut>,
}

/// Takes the `.cube` files out of the imported files.
pub(super) fn take(files: Vec<File>, left: &mut Left) -> (Vec<Lut>, Vec<File>) {
    let (cubes, files): (Vec<_>, Vec<_>) = files.into_iter().partition(is_cube);
    let luts = cubes.into_iter().filter_map(|file| match read(&file.path) {
        Ok(table) => Some(Lut { file, table }),
        Err(problem) => {
            left.fail(file.at, &file.path, problem);
            None
        }
    });
    (luts.collect(), files)
}

fn is_cube(file: &File) -> bool {
    let ending = Path::new(&file.path).extension();
    ending.is_some_and(|ending| ending.eq_ignore_ascii_case("cube"))
}

fn read(path: &str) -> Result<Arc<ProjectLut>, String> {
    let name = name_of(path.as_ref());
    let unreadable = |_| format!("{name} couldn't be read.");
    if fs::metadata(path).map_err(unreadable)?.len() > MOST_BYTES {
        return Err(format!("{name} is too big for a LUT."));
    }
    let bytes = fs::read(path).map_err(unreadable)?;
    let table = read_cube(&String::from_utf8_lossy(&bytes), &name);
    table.map(Arc::new).map_err(|problem| problem.to_string())
}

/// The tables that the project doesn't have yet, as many as it holds.
pub(super) fn new_ones(project: &Project, luts: Vec<Lut>, left: &mut Left) -> Vec<Arc<ProjectLut>> {
    let there = project.luts.as_deref().unwrap_or_default();
    let mut added: Vec<Arc<ProjectLut>> = Vec::new();
    for Lut { file, table } in luts {
        if there.iter().chain(&added).any(|lut| lut.id == table.id) {
            left.skip(file.at, &file.path);
        } else if there.len() + added.len() >= MAX_PROJECT_LUTS {
            let problem = format!("A project holds at most {MAX_PROJECT_LUTS} LUTs.");
            left.fail(file.at, &file.path, problem);
        } else {
            added.push(table);
        }
    }
    added
}

pub(super) fn op(project: &Project, added: &[Arc<ProjectLut>]) -> Option<Value> {
    let there = project.luts.iter().flatten();
    let luts: Vec<_> = there.chain(added).map(|lut| lut.to_value()).collect();
    (!added.is_empty()).then(|| json!({ "op": "update_project", "set": { "luts": luts } }))
}
