use regex::Regex;

use super::reads::{Zones, is_plain};
use crate::js::patterns;
use crate::permissions::paths::{inside, is_owned};
use crate::posix::{basename, join};

patterns! {
    NAME_WITH_STARS = r"^[^\[\]{}=\\$`~]+$";
}

/// Whether a `cp` only takes files of the project or this project's saved output into the project,
/// and never onto a file of Uncut's own. `real` gives a path without links.
pub(super) fn is_into_project(
    args: &[String],
    real: &dyn Fn(&str) -> String,
    zones: &Zones,
) -> bool {
    let (options, words): (Vec<&str>, Vec<&str>) = args
        .iter()
        .map(String::as_str)
        .partition(|arg| arg.starts_with('-'));
    if options.iter().any(|option| *option != "-p") {
        return false;
    }
    let Some((to, sources)) = words
        .split_last()
        .filter(|(_, sources)| !sources.is_empty())
    else {
        return false;
    };
    let may_land = |path: &str| {
        let path = real(path);
        inside(&path, zones.project) && !is_owned(&path, zones.project)
    };
    let may_read = |path: &str| {
        let path = real(path);
        inside(&path, zones.project) || (zones.is_readable)(&path)
    };
    if !is_plain(to) || !may_land(to) {
        return false;
    }
    sources.iter().all(|source| {
        let files = files_of(source, real, zones);
        files.is_some_and(|files| {
            files
                .iter()
                .all(|file| may_read(file) && may_land(&format!("{to}/{}", basename(file))))
        })
    })
}

/// The files a source stands for: itself, or every file its last part with stars could match.
fn files_of(source: &str, real: &dyn Fn(&str) -> String, zones: &Zones) -> Option<Vec<String>> {
    if is_plain(source) {
        return Some(vec![source.to_string()]);
    }
    let (folder, name) = match source.rsplit_once('/') {
        Some(("", name)) => ("/", name),
        Some((folder, name)) => (folder, name),
        None => (".", source),
    };
    let is_glob = NAME_WITH_STARS.is_match(name) && name.contains(['*', '?']);
    if !is_plain(folder) || !is_glob {
        return None;
    }
    let folder = real(folder);
    let names = (zones.names)(&folder)?;
    let matching: Vec<&String> = names.iter().filter(|it| matches(name, it)).collect();
    if matching.is_empty() || matching.iter().any(|name| name.starts_with('-')) {
        return None;
    }
    Some(matching.iter().map(|name| join(&folder, name)).collect())
}

/// A `?` is judged as a `*`: how much of a name it stands for depends on the shell's language.
fn matches(glob: &str, name: &str) -> bool {
    let parts: Vec<String> = glob.split(['*', '?']).map(regex::escape).collect();
    let glob = Regex::new(&format!("(?s)^{}$", parts.join(".*")));
    glob.is_ok_and(|glob| glob.is_match(name))
}
