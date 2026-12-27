//! The flows of a project: what Argent does on a device while it is recorded.

use std::path::{Component, Path, PathBuf};
use std::{fs, io};

use uncut_compat::trouble;
use uncut_store::{folder_in_project, place_in_project};

pub(super) const FOLDER: &str = "flows";

/// The names of the saved ones.
pub(super) fn names(project: &Path) -> Vec<String> {
    let entries = fs::read_dir(project.join(FOLDER)).into_iter().flatten();
    let files = entries
        .flatten()
        .map(|entry| PathBuf::from(entry.file_name()));
    let files = files.filter(|file| is_flow(file));
    let names = files.filter_map(|file| Some(file.file_stem()?.to_str()?.to_owned()));
    let mut names: Vec<_> = names.filter(|name| !name.starts_with('.')).collect();
    names.sort();
    names
}

/// A saved flow by its name, or a flow file by its place in the project.
pub(super) fn find(project: &Path, flow: &str) -> Result<PathBuf, String> {
    let asked = Path::new(flow);
    let is_plain = |part: Component<'_>| matches!(part, Component::Normal(_));
    if !asked.components().all(is_plain) {
        return Err(format!(
            "The flow {flow} has to be a saved flow's name or a file in the project's {FOLDER} folder."
        ));
    }
    let is_name = !flow.contains('/') && !is_flow(asked);
    let place = if is_name {
        Path::new(FOLDER).join(format!("{flow}.yaml"))
    } else {
        asked.to_path_buf()
    };
    if !is_flow(&place) {
        return Err(format!("The flow {flow} isn't a .yaml file."));
    }
    let file = place_in_project(project, &place).map_err(|error| trouble::sentence(&error))?;
    if !file.is_file() {
        return Err(format!("There's no flow at {}.", place.display()));
    }
    Ok(file)
}

/// Keeps a copy in the flows folder, unless it is there under this name. Its place in the project.
pub(super) fn keep(project: &Path, flow: &Path, name: Option<&str>) -> Result<String, String> {
    let couldnt =
        |error: io::Error| format!("The flow couldn't be saved: {}.", trouble::reason(&error));
    let folder = folder_in_project(project, FOLDER).map_err(couldnt)?;
    let project = project.canonicalize().map_err(couldnt)?;
    let shown = |file: &Path| {
        file.strip_prefix(&project)
            .unwrap_or(file)
            .display()
            .to_string()
    };
    if name.is_none() && flow.starts_with(&folder) {
        return Ok(shown(flow));
    }
    let own = flow.file_stem().unwrap_or_default().to_string_lossy();
    let is_plain = |sign: char| sign.is_ascii_alphanumeric() || "_-".contains(sign);
    let words = name.unwrap_or(&own).split(|sign| !is_plain(sign));
    let words: Vec<_> = words.filter(|word| !word.is_empty()).collect();
    let name = match words.as_slice() {
        [] => "flow".to_owned(),
        words => words.join("-"),
    };
    let place = place_in_project(&project, Path::new(FOLDER).join(format!("{name}.yaml")));
    let place = place.map_err(couldnt)?;
    if place != flow {
        fs::copy(flow, &place).map_err(couldnt)?;
    }
    Ok(shown(&place))
}

fn is_flow(file: &Path) -> bool {
    let kind = file.extension().unwrap_or_default();
    kind.eq_ignore_ascii_case("yaml") || kind.eq_ignore_ascii_case("yml")
}
