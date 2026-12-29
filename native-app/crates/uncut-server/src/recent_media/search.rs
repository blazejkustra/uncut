use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use regex::Regex;
use uncut_protocol::{FootageKind, MediaOrigin, RecentMediaSearch};

use super::entry::Entry;
use crate::paths::name_of;

const USUALLY_FOUND: f64 = 30.0;
const MOST_FOUND: f64 = 100.0;

#[allow(clippy::expect_used)]
static WORD: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"[\p{L}\p{N}]+").expect("a pattern that is written here"));

/// What the open project has already.
#[derive(Debug, Default)]
pub struct Open {
    pub folder: Option<PathBuf>,
    pub files: HashSet<PathBuf>,
}

/// The media that every word is found in, the newest first. Copies of one file show once.
pub fn found(entries: &[Entry], asked: &RecentMediaSearch, open: &Open) -> Vec<Entry> {
    let words = words_of(asked.query.as_deref().unwrap_or_default());
    let kind = asked.kind.as_ref().map(|kind| kind.to_lowercase());
    let limit = asked.limit.filter(|limit| !limit.is_nan());
    let limit = limit.unwrap_or(USUALLY_FOUND).clamp(1.0, MOST_FOUND) as usize;
    let mut oldest_first: Vec<&Entry> = entries.iter().collect();
    oldest_first.sort_by_key(|entry| entry.time());
    let mut seen = HashSet::new();
    let mut originals = Vec::new();
    for entry in oldest_first {
        let bytes = entry.bytes.map(f64::to_bits);
        if seen.insert((entry.media.name.as_str(), bytes)) {
            originals.push(entry);
        }
    }
    let is_asked = |entry: &&Entry| {
        !open.has(entry)
            && kind.as_ref().is_none_or(|kind| is_of_kind(entry, kind))
            && has_words(entry, &words)
    };
    let newest_first = originals.into_iter().rev();
    newest_first.filter(is_asked).take(limit).cloned().collect()
}

impl Open {
    fn has(&self, entry: &Entry) -> bool {
        let path = Path::new(&entry.media.path);
        let folder = self.folder.as_deref();
        let is_its =
            |folder| Path::new(&entry.media.project.dir) == folder || path.starts_with(folder);
        folder.is_some_and(is_its) || self.files.contains(path)
    }
}

fn words_of(query: &str) -> Vec<String> {
    let query = query.to_lowercase();
    let words = WORD.find_iter(&query);
    words.map(|word| word.as_str().to_owned()).collect()
}

fn is_of_kind(entry: &Entry, asked: &str) -> bool {
    kind_name(entry.media.kind) == asked || origin_name(entry.media.origin) == asked
}

fn has_words(entry: &Entry, words: &[String]) -> bool {
    if words.is_empty() {
        return true;
    }
    let media = &entry.media;
    let more = match media.origin {
        MediaOrigin::Capture => "recording take screen simulator emulator",
        MediaOrigin::Generated => "generation",
        MediaOrigin::Import => "",
    };
    let texts = [
        &media.name,
        &name_of(Path::new(&media.path)),
        &media.project.name,
        media.device.as_deref().unwrap_or_default(),
        media.app.as_deref().unwrap_or_default(),
        origin_name(media.origin),
        kind_name(media.kind),
        more,
    ];
    let text = texts.join(" ").to_lowercase();
    words.iter().all(|word| text.contains(word))
}

fn kind_name(kind: FootageKind) -> &'static str {
    match kind {
        FootageKind::Video => "video",
        FootageKind::Image => "image",
        FootageKind::Audio => "audio",
    }
}

fn origin_name(origin: MediaOrigin) -> &'static str {
    match origin {
        MediaOrigin::Capture => "capture",
        MediaOrigin::Import => "import",
        MediaOrigin::Generated => "generated",
    }
}
