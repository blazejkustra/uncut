//! Where programs are found on a Mac, whatever started Uncut.

use std::ffi::OsStr;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use crate::js::patterns;

const MOST_ALIASES: usize = 8;

patterns! {
    WHOLE_VERSION = r"^v\d+\.\d+\.\d+$";
    PART_OF_VERSION = r"^v?\d+(\.\d+){0,2}$";
}

pub(super) fn find(name: &str, path: &OsStr) -> Option<PathBuf> {
    let folders = std::env::split_paths(path).filter(|folder| !folder.as_os_str().is_empty());
    let mut files = folders.map(|folder| folder.join(name));
    files.find(|file| is_program(file))
}

pub(super) fn is_program(file: &Path) -> bool {
    let is_executable =
        |found: fs::Metadata| found.is_file() && found.permissions().mode() & 0o111 != 0;
    fs::metadata(file).is_ok_and(is_executable)
}

/// Every absolute folder once, in the order they come.
pub(super) fn merge<'a>(parts: impl IntoIterator<Item = &'a str>) -> String {
    let mut merged: Vec<&str> = Vec::new();
    for folder in parts.into_iter().flat_map(|part| part.split(':')) {
        let folder = folder.trim();
        if folder.starts_with('/') && !merged.contains(&folder) {
            merged.push(folder);
        }
    }
    merged.join(":")
}

/// Where developer tools are installed when no shell says so.
pub(super) fn usual_folders(home: &Path, node_versions: &Path) -> String {
    let mut folders = vec![
        "/opt/homebrew/bin".to_string(),
        "/opt/homebrew/sbin".to_string(),
        "/usr/local/bin".to_string(),
        home.join(".local/bin").display().to_string(),
    ];
    folders.extend(node_folders(node_versions));
    folders.extend(["/usr/bin", "/bin", "/usr/sbin", "/sbin"].map(str::to_string));
    folders.join(":")
}

/// nvm's folders, where `npm install -g` puts programs: its default version first, then the newest.
fn node_folders(nvm: &Path) -> Vec<String> {
    let installed = nvm.join("versions/node");
    let mut versions: Vec<String> = fs::read_dir(&installed)
        .into_iter()
        .flatten()
        .filter_map(|entry| entry.ok()?.file_name().into_string().ok())
        .filter(|name| WHOLE_VERSION.is_match(name))
        .collect();
    versions.sort_by_key(|name| std::cmp::Reverse(numbers_of(name)));
    if let Some(preferred) = version_of(nvm, &versions, "default") {
        versions.retain(|name| *name != preferred);
        versions.insert(0, preferred);
    }
    let folders = versions.iter().map(|name| installed.join(name).join("bin"));
    folders.map(|folder| folder.display().to_string()).collect()
}

fn numbers_of(version: &str) -> Vec<u64> {
    let parts = version.trim_start_matches('v').split('.');
    parts.map(|part| part.parse().unwrap_or_default()).collect()
}

fn version_of(nvm: &Path, versions: &[String], alias: &str) -> Option<String> {
    let mut name = alias.to_string();
    for _ in 0..=MOST_ALIASES {
        if name == "node" || name == "stable" {
            return versions.first().cloned();
        }
        if PART_OF_VERSION.is_match(&name) {
            let wanted = format!("v{}", name.trim_start_matches('v'));
            let is_it = |version: &&String| {
                **version == wanted || version.starts_with(&format!("{wanted}."))
            };
            return versions.iter().find(is_it).cloned();
        }
        name = fs::read_to_string(nvm.join("alias").join(&name))
            .ok()?
            .trim()
            .to_string();
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folders_come_once_and_only_absolute_ones() {
        let merged = merge(["/a:/b::relative", " /b :/c"]);
        assert_eq!(merged, "/a:/b:/c");
    }

    #[test]
    fn the_default_version_of_node_comes_before_newer_ones() {
        let nvm = tempfile::tempdir().unwrap();
        for version in ["v9.1.0", "v24.1.0", "v22.3.0", "latest"] {
            fs::create_dir_all(nvm.path().join("versions/node").join(version)).unwrap();
        }
        fs::create_dir_all(nvm.path().join("alias/lts")).unwrap();
        fs::write(nvm.path().join("alias/default"), "lts/jod\n").unwrap();
        fs::write(nvm.path().join("alias/lts/jod"), "22\n").unwrap();
        let folders = node_folders(nvm.path());
        let names = ["v22.3.0", "v24.1.0", "v9.1.0"];
        assert_eq!(folders.len(), names.len());
        for (folder, name) in folders.iter().zip(names) {
            assert!(folder.contains(name), "{folder} should be of {name}");
        }
    }
}
