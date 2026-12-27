use std::collections::HashMap;

use serde::Deserialize;
use uncut_agent::permissions::{Disk, FileKind};

const MOST_LINKS: usize = 20;

/// The disk of a case. It doesn't tell upper from lower case, as a Mac's.
#[derive(Clone, Debug, Deserialize)]
#[serde(from = "Map")]
pub struct FakeDisk {
    known: Vec<Entry>,
    places: HashMap<String, usize>,
}

#[derive(Clone, Debug)]
struct Entry {
    path: String,
    kind: FileKind,
    link: Option<String>,
}

#[derive(Deserialize)]
struct Map {
    folders: Vec<String>,
    files: Vec<String>,
    links: HashMap<String, String>,
}

impl From<Map> for FakeDisk {
    fn from(map: Map) -> Self {
        let entry = |path: String, kind| Entry {
            path,
            kind,
            link: None,
        };
        let root = [entry("/".to_string(), FileKind::Folder)];
        let folders = map
            .folders
            .into_iter()
            .map(|it| entry(it, FileKind::Folder));
        let files = map.files.into_iter().map(|it| entry(it, FileKind::File));
        let links = map.links.into_iter().map(|(path, to)| Entry {
            link: Some(to),
            ..entry(path, FileKind::File)
        });
        let known: Vec<Entry> = root
            .into_iter()
            .chain(folders)
            .chain(files)
            .chain(links)
            .collect();
        let places = known.iter().enumerate();
        Self {
            places: places
                .map(|(at, it)| (it.path.to_lowercase(), at))
                .collect(),
            known,
        }
    }
}

impl FakeDisk {
    fn at(&self, path: &str) -> Option<&Entry> {
        self.places
            .get(&path.to_lowercase())
            .map(|at| &self.known[*at])
    }

    fn follow(&self, path: &str, links: usize) -> Option<&Entry> {
        if links > MOST_LINKS {
            return None;
        }
        let parts: Vec<&str> = path.split('/').filter(|part| !part.is_empty()).collect();
        let mut at = self.at("/")?;
        for (index, part) in parts.iter().enumerate() {
            let next = self.at(&format!("{}/{part}", at.path.trim_end_matches('/')))?;
            if let Some(link) = &next.link {
                let rest = parts[index + 1..].join("/");
                return self.follow(&format!("{link}/{rest}"), links + 1);
            }
            at = next;
        }
        Some(at)
    }
}

impl Disk for FakeDisk {
    fn real(&self, path: &str) -> Option<String> {
        self.follow(path, 0).map(|entry| entry.path.clone())
    }

    fn link(&self, path: &str) -> Option<String> {
        self.at(path)?.link.clone()
    }

    fn names(&self, folder: &str) -> Option<Vec<String>> {
        let folder = self
            .follow(folder, 0)
            .filter(|it| it.kind == FileKind::Folder)?;
        let start = format!("{}/", folder.path.trim_end_matches('/'));
        let names = self
            .known
            .iter()
            .filter_map(|entry| entry.path.strip_prefix(&start));
        let own = names.filter(|name| !name.is_empty() && !name.contains('/'));
        Some(own.map(str::to_string).collect())
    }

    fn kind(&self, path: &str) -> Option<FileKind> {
        self.follow(path, 0).map(|entry| entry.kind)
    }
}
