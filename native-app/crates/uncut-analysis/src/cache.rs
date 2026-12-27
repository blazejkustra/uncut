//! Results on disk, by what is in a file: `.cache/analysis/<fingerprint>/<analyzer>.json`. A file
//! that was renamed or moved keeps its results, and one that changed doesn't.

use std::fs::{self, File};
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use jiff::Timestamp;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use uncut_compat::json;
use uncut_store::{place_in_project, write_in_project};

use crate::analyzer::Analyzer;
use crate::beats::is_beats;
use crate::loudness::is_loudness;
use crate::transcript::is_transcript;
use crate::video::is_study;

const FORMAT: &str = "uncut.analysis/0";
const SAMPLE: u64 = 1 << 20;
const FINGERPRINT_BYTES: usize = 16;

/// Says which file it is: its size and three samples of 1 MB, hashed.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Fingerprint(String);

impl Fingerprint {
    pub fn of(path: &Path) -> io::Result<Self> {
        let mut file = File::open(path)?;
        let metadata = file.metadata()?;
        if !metadata.is_file() {
            return Err(io::Error::other(format!(
                "{} isn't a file.",
                path.display()
            )));
        }
        let size = metadata.len();
        let mut hash = Sha256::new();
        hash.update(format!("uncut-fingerprint/1\0{size}\0"));
        let mut sample = Vec::new();
        let middle = (size / 2).saturating_sub(SAMPLE / 2);
        for start in [0, middle, size.saturating_sub(SAMPLE)] {
            sample.clear();
            file.seek(SeekFrom::Start(start))?;
            file.by_ref()
                .take(SAMPLE.min(size))
                .read_to_end(&mut sample)?;
            hash.update(&sample);
        }
        Ok(Self(hex(&hash.finalize()[..FINGERPRINT_BYTES])))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl From<&str> for Fingerprint {
    fn from(fingerprint: &str) -> Self {
        Self(fingerprint.to_owned())
    }
}

pub(crate) fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

pub(crate) fn now() -> String {
    let now = Timestamp::now();
    now.strftime("%Y-%m-%dT%H:%M:%S.%3fZ").to_string()
}

/// The results of one file in the cache of a project.
#[derive(Clone, Debug)]
pub struct Cache {
    project: PathBuf,
    folder: PathBuf,
    fingerprint: Fingerprint,
}

impl Cache {
    pub fn of(project_folder: &Path, fingerprint: Fingerprint) -> Self {
        let analyses = project_folder.join(".cache").join("analysis");
        Self {
            project: project_folder.to_owned(),
            folder: analyses.join(fingerprint.as_str()),
            fingerprint,
        }
    }

    pub fn fingerprint(&self) -> &Fingerprint {
        &self.fingerprint
    }

    fn file(&self, analyzer: Analyzer) -> PathBuf {
        self.folder.join(format!("{}.json", analyzer.name()))
    }

    /// A result of this version. What can't be read, or looks different, isn't there.
    pub fn read(&self, analyzer: Analyzer) -> Option<Value> {
        let text = fs::read_to_string(self.file(analyzer)).ok()?;
        let mut stored = json::parse(&text).ok()?;
        let is_ours = stored["format"] == FORMAT
            && stored["analyzer"] == analyzer.name()
            && stored["version"].as_f64() == Some(f64::from(analyzer.version()))
            && stored["fingerprint"] == self.fingerprint.as_str();
        let result = stored.get_mut("result").filter(|_| is_ours)?.take();
        is_result(analyzer, &result).then_some(result)
    }

    pub(crate) fn write(&self, analyzer: Analyzer, result: &Value) -> io::Result<()> {
        let stored = json!({
            "format": FORMAT,
            "analyzer": analyzer.name(),
            "version": analyzer.version(),
            "fingerprint": self.fingerprint.as_str(),
            "createdAt": now(),
            "result": result,
        });
        let written = write_in_project(&self.project, self.file(analyzer), &format!("{stored}\n"));
        if written.is_err() && place_in_project(&self.project, &self.folder).is_ok() {
            let _ = fs::remove_dir(&self.folder);
        }
        written
    }

    /// Also removes the folder when nothing else is in it.
    pub(crate) fn remove(&self, analyzer: Analyzer) {
        if place_in_project(&self.project, &self.folder).is_err() {
            return;
        }
        let _ = fs::remove_file(self.file(analyzer));
        let _ = fs::remove_dir(&self.folder);
    }
}

fn is_result(analyzer: Analyzer, result: &Value) -> bool {
    match analyzer {
        Analyzer::Loudness => is_loudness(result),
        Analyzer::Video => is_study(result),
        Analyzer::Transcript => is_transcript(result),
        Analyzer::Beats => is_beats(result),
    }
}

/// The cached result for a file as it is now, if there is one. Nothing is analysed.
pub fn cached_result(project_folder: &Path, file: &Path, analyzer: Analyzer) -> Option<Value> {
    let fingerprint = Fingerprint::of(file).ok()?;
    Cache::of(project_folder, fingerprint).read(analyzer)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_result_belongs_to_what_is_in_the_file() {
        let project = tempfile::tempdir().unwrap();
        let file = project.path().join("a.wav");
        let moved = project.path().join("b.wav");
        fs::write(&file, vec![7; 3_000_000]).unwrap();
        let cache = Cache::of(project.path(), Fingerprint::of(&file).unwrap());
        let result = json!({ "hasAudio": false });
        cache.write(Analyzer::Loudness, &result).unwrap();
        fs::rename(&file, &moved).unwrap();
        let cached = |path: &Path| cached_result(project.path(), path, Analyzer::Loudness);
        assert_eq!(cached(&moved), Some(result));
        assert_eq!(cached(&file), None);
        assert_eq!(cached_result(project.path(), &moved, Analyzer::Beats), None);
        let mut changed = vec![7; 3_000_000];
        changed[1_500_000] = 8;
        fs::write(&moved, changed).unwrap();
        assert_eq!(cached(&moved), None);

        cache.remove(Analyzer::Loudness);
        assert!(!cache.folder.exists());
    }

    #[test]
    fn nothing_is_written_or_removed_through_a_link_out_of_the_project() {
        let project = tempfile::tempdir().unwrap();
        let elsewhere = tempfile::tempdir().unwrap();
        let cache = Cache::of(project.path(), Fingerprint::from("abc"));
        let result = json!({ "hasAudio": false });
        fs::create_dir(project.path().join(".cache")).unwrap();
        let analyses = project.path().join(".cache/analysis");
        std::os::unix::fs::symlink(elsewhere.path(), analyses).unwrap();
        assert!(cache.write(Analyzer::Loudness, &result).is_err());
        assert_eq!(fs::read_dir(elsewhere.path()).unwrap().count(), 0);
        let theirs = elsewhere.path().join("abc/loudness.json");
        fs::create_dir(theirs.parent().unwrap()).unwrap();
        fs::write(&theirs, "theirs").unwrap();
        cache.remove(Analyzer::Loudness);
        assert!(theirs.is_file());
    }

    #[test]
    fn a_result_that_looks_different_isnt_there() {
        let project = tempfile::tempdir().unwrap();
        let file = project.path().join("a.wav");
        fs::write(&file, "sound").unwrap();
        let cache = Cache::of(project.path(), Fingerprint::of(&file).unwrap());
        cache
            .write(Analyzer::Beats, &json!({ "hasAudio": true }))
            .unwrap();
        assert_eq!(cache.read(Analyzer::Beats), None);
        let path = cache.file(Analyzer::Beats);
        let old = json!({ "hasAudio": false });
        cache.write(Analyzer::Beats, &old).unwrap();
        assert_eq!(cache.read(Analyzer::Beats), Some(old));
        let text = fs::read_to_string(&path).unwrap();
        fs::write(&path, text.replace("\"version\":2", "\"version\":1")).unwrap();
        assert_eq!(cache.read(Analyzer::Beats), None);
    }
}
