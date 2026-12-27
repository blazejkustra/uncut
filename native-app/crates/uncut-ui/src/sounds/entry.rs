//! A sound of the library in a list, wherever it comes from.

use std::sync::Arc;

use gpui::SharedString;
use uncut_core::library::{BundledSound, SoundFile, find_bundled, find_files, length_label};
use uncut_protocol::{FolderSound, LibraryHit, LibraryLicence, SoundFolder};

use super::listening::Outline;

const KIBIBYTE: f64 = 1024.0;

#[derive(Clone, Debug, PartialEq)]
pub struct Sound {
    /// `sfx:`, `openverse:`, `freesound:` or `folder:` and its own id.
    pub id: String,
    pub title: SharedString,
    /// Who made it, how long it is and where it is from.
    pub facts: Vec<String>,
    pub seconds: Option<f64>,
    /// None for the user's own files.
    pub licence: Option<LibraryLicence>,
    /// Its page on the internet.
    pub page: Option<String>,
    pub outline: Option<Outline>,
}

pub fn licence_name(licence: LibraryLicence) -> &'static str {
    match licence {
        LibraryLicence::Cc0 => "CC0",
        LibraryLicence::By => "CC BY",
    }
}

fn file_size(bytes: u64) -> String {
    let kibibytes = bytes as f64 / KIBIBYTE;
    match kibibytes >= KIBIBYTE {
        true => format!("{:.1} MB", kibibytes / KIBIBYTE),
        false => format!("{} KB", kibibytes.round().max(1.0)),
    }
}

pub fn bundled(query: &str, category: Option<&str>) -> Vec<Sound> {
    let found = find_bundled(query, category);
    found.into_iter().map(Sound::from).collect()
}

impl From<&BundledSound> for Sound {
    fn from(sound: &BundledSound) -> Self {
        let peaks = sound.peaks.iter().map(|peak| f32::from(*peak) / 100.0);
        Self {
            id: format!("sfx:{}", sound.id),
            title: sound.title.clone().into(),
            facts: vec![sound.author.clone(), length_label(sound.seconds)],
            seconds: Some(sound.seconds),
            licence: Some(LibraryLicence::Cc0),
            page: Some(sound.source.clone()).filter(|page| page.starts_with("https://")),
            outline: Some(Arc::new(peaks.collect())),
        }
    }
}

impl From<&LibraryHit> for Sound {
    fn from(hit: &LibraryHit) -> Self {
        let source = super::wire_name(hit.source);
        let length = hit.seconds.filter(|seconds| *seconds > 0.0);
        let provider = hit.provider.clone().filter(|provider| provider != source);
        let facts = [
            Some(hit.creator.clone()),
            length.map(length_label),
            provider,
        ];
        Self {
            id: format!("{source}:{}", hit.id),
            title: hit.title.clone().into(),
            facts: facts.into_iter().flatten().collect(),
            seconds: length,
            licence: Some(hit.licence),
            page: Some(hit.landing_url.clone()),
            outline: None,
        }
    }
}

/// The files of the user's folders that answer a search. Of the Music app each names its artist and
/// album, of other folders the folder.
pub fn of_folders(folders: &[&SoundFolder], query: &str) -> Vec<Sound> {
    let files: Vec<(&SoundFolder, &FolderSound)> = folders
        .iter()
        .flat_map(|folder| folder.sounds.iter().map(move |sound| (*folder, sound)))
        .collect();
    let words = files.iter().map(|(_, sound)| SoundFile {
        name: &sound.name,
        path: &sound.rel,
        extension: &sound.ext,
    });
    let found = find_files(query.trim(), words);
    found
        .into_iter()
        .map(|at| of_file(files[at].0, files[at].1))
        .collect()
}

fn of_file(folder: &SoundFolder, sound: &FolderSound) -> Sound {
    let place = match folder.system {
        Some(_) => {
            let folders = sound
                .rel
                .rsplit_once('/')
                .map_or("", |(folders, _)| folders);
            folders.replace('/', ", ")
        }
        None => folder.name.clone(),
    };
    let facts = [place, sound.ext.clone(), file_size(sound.bytes)];
    Sound {
        id: format!("folder:{}", sound.id),
        title: sound.name.clone().into(),
        facts: facts.into_iter().filter(|fact| !fact.is_empty()).collect(),
        seconds: None,
        licence: None,
        page: None,
        outline: None,
    }
}

#[cfg(test)]
mod tests {
    use uncut_protocol::SystemFolder;

    use super::*;

    fn folder(name: &str, system: Option<SystemFolder>, files: &[&str]) -> SoundFolder {
        let sound = |rel: &&str| {
            let name = rel.rsplit('/').next().unwrap();
            let (name, ext) = name.rsplit_once('.').unwrap();
            FolderSound {
                id: (*rel).to_string(),
                folder: name.to_string(),
                name: name.to_string(),
                rel: (*rel).to_string(),
                ext: ext.to_string(),
                bytes: 3 * 1024 * 1024,
            }
        };
        SoundFolder {
            id: name.to_string(),
            path: format!("/{name}"),
            name: name.to_string(),
            sounds: files.iter().map(sound).collect(),
            missing: None,
            truncated: None,
            system,
            skipped: None,
        }
    }

    #[test]
    fn files_say_where_they_are_from() {
        let own = folder("Samples", None, &["doors/creak.wav", "bell.wav"]);
        let music = folder(
            "Music",
            Some(SystemFolder::Music),
            &["Artist/Album/Song.m4a"],
        );
        let found = of_folders(&[&own], "creak");
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].facts[0], "Samples");
        assert_eq!(of_folders(&[&own], "").len(), 2);
        let songs = of_folders(&[&music], "");
        assert_eq!(songs[0].facts, ["Artist, Album", "m4a", "3.0 MB"]);
    }

    #[test]
    fn a_bundled_sound_brings_its_outline_and_no_credit_is_needed() {
        let found = bundled("whoosh", None);
        let sound = found.first().expect("the pack has one");
        assert!(sound.id.starts_with("sfx:"));
        assert_eq!(sound.licence, Some(LibraryLicence::Cc0));
        assert!(!sound.outline.as_ref().unwrap().is_empty());
        assert!(bundled("qqqqzz", None).is_empty());
    }
}
