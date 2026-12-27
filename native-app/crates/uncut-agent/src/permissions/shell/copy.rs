use regex::Regex;

use super::reads::{Zones, is_plain};
use crate::js::patterns;
use crate::permissions::paths::inside;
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
        zones
            .may_write(&path)
            .then(|| (zones.writes)(&path))
            .is_some()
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
            files.iter().all(|file| {
                let target = format!("{to}/{}", basename(file));
                let may_land = match is_passed_over(source, file) {
                    true => zones.may_write(&real(&target)),
                    false => may_land(&target),
                };
                may_read(file) && may_land
            })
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

/// Shells leave names with a dot out of `*`, unless they are set not to.
fn is_passed_over(source: &str, file: &str) -> bool {
    !is_plain(source) && !basename(source).starts_with('.') && basename(file).starts_with('.')
}

/// A `?` is judged as a `*`: how much of a name it stands for depends on the shell's language. Some
/// shells don't tell upper from lower case.
fn matches(glob: &str, name: &str) -> bool {
    let parts: Vec<String> = glob.split(['*', '?']).map(regex::escape).collect();
    let glob = Regex::new(&format!("(?si)^{}$", parts.join(".*")));
    glob.is_ok_and(|glob| glob.is_match(name))
}
