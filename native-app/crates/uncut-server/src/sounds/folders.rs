//! The user's own folders of sounds. Their files stay where they are: one is copied when it goes
//! into a project. A client names a sound by its id, never by a path.

use std::collections::{HashMap, VecDeque};
use std::fs::{self, DirEntry};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};
use uncut_compat::json::stringify_pretty;
use uncut_compat::trouble;
use uncut_compat::{collation, text};
use uncut_protocol::{FolderSound, SoundFolder, SystemFolder};
use uncut_store::{iso, write_atomic};

use super::Clock;
use super::music_app::{self, MusicApp};
use super::saving::extension_of;
use crate::paths::name_of;

/// Stands for the library of the Music app in the list of folders.
const MUSIC_APP: &str = "@music";
const MUSIC_APP_NAME: &str = "Music library";
const FILE: &str = "sound-folders.json";
const MOST_SOUNDS: usize = 5000;
const MOST_FOLDERS: usize = 2000;
const DEEPEST: usize = 8;
/// How long a list of files is good for, in milliseconds.
const FRESH: i64 = 60_000;
const EXTENSIONS: [&str; 11] = [
    "wav", "mp3", "m4a", "aac", "aif", "aiff", "flac", "ogg", "oga", "opus", "caf",
];

#[derive(Clone, Serialize, Deserialize)]
struct Kept {
    id: String,
    path: String,
    added: String,
    #[serde(flatten)]
    rest: Map<String, Value>,
}

struct Listed {
    at: i64,
    folder: SoundFolder,
    paths: HashMap<String, PathBuf>,
    /// The folder without links. None for the Music app, whose songs can lie anywhere.
    real: Option<PathBuf>,
    /// The state of the Music app's list when it was read.
    stamp: Option<String>,
}

pub struct Folders {
    file: PathBuf,
    music: Option<MusicApp>,
    clock: Clock,
    listed: Mutex<HashMap<String, Arc<Listed>>>,
    /// Held while the disk is read or the list of folders changes.
    working: Mutex<()>,
}

/// A sound of a folder with its file.
pub struct SoundAt {
    pub path: PathBuf,
    pub sound: FolderSound,
    pub folder: String,
}

/// What the user can do something about.
pub struct Unusable(pub String);

impl From<io::Error> for Unusable {
    fn from(error: io::Error) -> Self {
        Self(trouble::sentence(&error))
    }
}

/// The sounds below a folder.
#[derive(Default)]
pub struct Walked {
    pub sounds: Vec<FolderSound>,
    pub paths: HashMap<String, PathBuf>,
    pub is_cut: bool,
}

impl Folders {
    pub fn new(data_folder: &Path, music: Option<PathBuf>, clock: Clock) -> Self {
        Self {
            file: data_folder.join(FILE),
            music: music.map(MusicApp::at),
            clock,
            listed: Mutex::default(),
            working: Mutex::default(),
        }
    }

    pub fn list(&self, is_rescan: bool) -> Vec<SoundFolder> {
        let _working = lock(&self.working);
        self.list_now(is_rescan)
    }

    pub fn add(&self, typed: &str) -> Result<Vec<SoundFolder>, Unusable> {
        let _working = lock(&self.working);
        let path = if text::trim(typed) == MUSIC_APP {
            MUSIC_APP.to_owned()
        } else {
            usable(typed)?
        };
        let id = id_of(&path);
        let mut folders = self.kept();
        if !folders.iter().any(|folder| folder.id == id) {
            folders.push(Kept {
                id: id.clone(),
                path,
                added: iso((self.clock)()),
                rest: Map::new(),
            });
            self.keep(&folders)?;
        }
        lock(&self.listed).remove(&id);
        Ok(self.list_now(false))
    }

    pub fn remove(&self, id: &str) -> Result<Vec<SoundFolder>, Unusable> {
        let _working = lock(&self.working);
        let mut folders = self.kept();
        let before = folders.len();
        folders.retain(|folder| folder.id != id);
        if folders.len() < before {
            self.keep(&folders)?;
        }
        Ok(self.list_now(false))
    }

    /// The file of a listed sound, as long as it still lies in its folder.
    pub fn find(&self, sound: &str) -> Option<SoundAt> {
        let listed = self.listed_with(sound).or_else(|| {
            self.list(false);
            self.listed_with(sound)
        })?;
        let path = listed.paths.get(sound)?.canonicalize().ok()?;
        let is_allowed = match &listed.real {
            Some(folder) => path != *folder && path.starts_with(folder),
            None => is_sound(&extension_of(&path)),
        };
        if !is_allowed || !path.is_file() {
            return None;
        }
        let mut sounds = listed.folder.sounds.iter();
        Some(SoundAt {
            path,
            sound: sounds.find(|it| it.id == sound)?.clone(),
            folder: listed.folder.name.clone(),
        })
    }

    fn listed_with(&self, sound: &str) -> Option<Arc<Listed>> {
        let listed = lock(&self.listed);
        let mut listed = listed.values();
        listed.find(|it| it.paths.contains_key(sound)).cloned()
    }

    fn list_now(&self, is_rescan: bool) -> Vec<SoundFolder> {
        let folders = self.kept();
        let is_kept = |id: &String| folders.iter().any(|folder| folder.id == *id);
        lock(&self.listed).retain(|id, _| is_kept(id));
        let folders = folders.iter();
        let folders = folders.map(|folder| self.listed(folder, is_rescan).folder.clone());
        folders.collect()
    }

    fn listed(&self, kept: &Kept, is_rescan: bool) -> Arc<Listed> {
        let known = lock(&self.listed).get(&kept.id).cloned();
        let known = known.filter(|_| !is_rescan);
        let now = (self.clock)();
        let is_music = kept.path == MUSIC_APP;
        let stamp = self.music.as_ref().filter(|_| is_music);
        let stamp = stamp.and_then(MusicApp::stamp);
        let is_fresh = |known: &Arc<Listed>| match &stamp {
            Some(_) => known.stamp == stamp,
            None => now - known.at < FRESH,
        };
        if let Some(known) = known.filter(is_fresh) {
            return known;
        }
        let read = if is_music {
            self.read_music(&kept.id, stamp)
        } else {
            read_folder(kept)
        };
        let read = Arc::new(Listed { at: now, ..read });
        lock(&self.listed).insert(kept.id.clone(), Arc::clone(&read));
        read
    }

    fn read_music(&self, id: &str, stamp: Option<String>) -> Listed {
        let library = self.music.as_ref().and_then(|music| music.read(id));
        let is_missing = library.is_none();
        let music_app::Library {
            place,
            walked,
            left_out,
        } = library.unwrap_or_default();
        let root = self.music.as_ref().map(MusicApp::root);
        let place = place.as_deref().or(root).unwrap_or(Path::new("~/Music"));
        let place = place.display().to_string();
        Listed {
            at: 0,
            folder: SoundFolder {
                sounds: walked.sounds,
                missing: is_missing.then_some(true),
                truncated: walked.is_cut.then_some(true),
                system: Some(SystemFolder::Music),
                skipped: (left_out > 0).then_some(left_out),
                ..empty(id, &place, MUSIC_APP_NAME)
            },
            paths: walked.paths,
            real: None,
            stamp,
        }
    }

    fn kept(&self) -> Vec<Kept> {
        let file = fs::read_to_string(&self.file).unwrap_or_default();
        let file: Value = serde_json::from_str(&file).unwrap_or_default();
        let folders = file["folders"].as_array().into_iter().flatten();
        let folders = folders.filter_map(|folder| Kept::deserialize(folder).ok());
        folders.collect()
    }

    fn keep(&self, folders: &[Kept]) -> io::Result<()> {
        if let Some(parent) = self.file.parent() {
            fs::create_dir_all(parent)?;
        }
        let text = stringify_pretty(&json!({ "folders": folders }), 2);
        write_atomic(&self.file, &format!("{text}\n"))
    }
}

fn lock<T>(of: &Mutex<T>) -> MutexGuard<'_, T> {
    of.lock().unwrap_or_else(PoisonError::into_inner)
}

pub fn id_of(text: &str) -> String {
    let hash = Sha256::digest(text.as_bytes());
    let hash = hash.iter().take(8).map(|byte| format!("{byte:02x}"));
    hash.collect()
}

pub fn is_sound(extension: &str) -> bool {
    EXTENSIONS.contains(&extension)
}

fn empty(id: &str, path: &str, name: &str) -> SoundFolder {
    SoundFolder {
        id: id.to_owned(),
        path: path.to_owned(),
        name: name.to_owned(),
        sounds: Vec::new(),
        missing: None,
        truncated: None,
        system: None,
        skipped: None,
    }
}

/// The folder that was typed, without links.
fn usable(typed: &str) -> Result<String, Unusable> {
    let path = with_home(text::trim(typed));
    if !path.is_absolute() {
        return Err(Unusable("Choose a folder (a full path).".into()));
    }
    let shown = path.display();
    let real = path.canonicalize();
    let real = real.map_err(|_| Unusable(format!("Can't open {shown}.")))?;
    if !real.is_dir() {
        return Err(Unusable(format!("{shown} isn't a folder.")));
    }
    if real.parent().is_none() {
        let problem = "Choose a folder of sounds, not the whole disk.";
        return Err(Unusable(problem.into()));
    }
    let name = real.to_str().map(str::to_owned);
    name.ok_or_else(|| Unusable(format!("Can't open {shown}.")))
}

fn with_home(path: &str) -> PathBuf {
    let home = std::env::home_dir().unwrap_or_default();
    for start in ["~", "$HOME"] {
        match path.strip_prefix(start) {
            Some("") => return home,
            Some(rest) if rest.starts_with('/') => return home.join(rest.trim_start_matches('/')),
            _ => {}
        }
    }
    path.into()
}

fn read_folder(kept: &Kept) -> Listed {
    let path = Path::new(&kept.path);
    let name = path
        .file_name()
        .map_or(kept.path.as_str().into(), |name| name.to_string_lossy());
    let folder = empty(&kept.id, &kept.path, &name);
    let real = path.canonicalize().ok().filter(|real| real.is_dir());
    let Some(real) = real else {
        return Listed {
            at: 0,
            folder: SoundFolder {
                missing: Some(true),
                ..folder
            },
            paths: HashMap::new(),
            real: None,
            stamp: None,
        };
    };
    let walked = walk(&real, &kept.id);
    Listed {
        at: 0,
        folder: SoundFolder {
            sounds: walked.sounds,
            truncated: walked.is_cut.then_some(true),
            ..folder
        },
        paths: walked.paths,
        real: Some(real),
        stamp: None,
    }
}

/// Finds the sounds below a folder, those near its top first. Hidden files and links are left out.
pub fn walk(root: &Path, id: &str) -> Walked {
    let mut walked = Walked::default();
    let mut waiting = VecDeque::from([(root.to_path_buf(), String::new(), 0)]);
    let mut seen = 0;
    while let Some((folder, place, depth)) = waiting.pop_front() {
        seen += 1;
        if seen > MOST_FOLDERS {
            walked.is_cut = true;
            break;
        }
        for (name, entry) in entries(&folder) {
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            let place = if place.is_empty() {
                name.clone()
            } else {
                format!("{place}/{name}")
            };
            if kind.is_dir() && depth < DEEPEST && name != "node_modules" {
                waiting.push_back((entry.path(), place, depth + 1));
            } else if kind.is_file() && is_sound(&extension_of(Path::new(&name))) {
                if walked.sounds.len() >= MOST_SOUNDS {
                    walked.is_cut = true;
                    return walked;
                }
                walked.add(id, &entry, name, place);
            }
        }
    }
    walked
}

/// What is in a folder by name. Nothing for one that can't be read.
fn entries(folder: &Path) -> Vec<(String, DirEntry)> {
    let entries = fs::read_dir(folder).into_iter().flatten().flatten();
    let entries = entries.filter_map(|entry| Some((entry.file_name().into_string().ok()?, entry)));
    let mut entries: Vec<_> = entries.filter(|(name, _)| !name.starts_with('.')).collect();
    entries.sort_by(|(one, _), (other, _)| collation::compare(one, other));
    entries
}

impl Walked {
    fn add(&mut self, folder: &str, entry: &DirEntry, name: String, place: String) {
        let bytes = entry.metadata().map_or(0, |metadata| metadata.len());
        if bytes == 0 {
            return;
        }
        let id = id_of(&format!("{folder}/{place}"));
        self.paths.insert(id.clone(), entry.path());
        self.sounds.push(FolderSound {
            id,
            folder: folder.to_owned(),
            name: shown_name(&name),
            rel: place,
            ext: extension_of(Path::new(&name)),
            bytes,
        });
    }
}

/// "big whoosh-02" for big_whoosh-02.wav.
fn shown_name(file: &str) -> String {
    let stem = Path::new(file).file_stem().unwrap_or_default();
    let stem = stem.to_string_lossy();
    let words: Vec<_> = stem.split('_').filter(|word| !word.is_empty()).collect();
    let name = words.join(" ");
    let name = text::trim(&name);
    if name.is_empty() {
        name_of(Path::new(file))
    } else {
        name.to_owned()
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::symlink;
    use std::sync::atomic::{AtomicI64, Ordering};

    use tempfile::TempDir;

    use super::*;

    struct Bench {
        home: TempDir,
        now: Arc<AtomicI64>,
    }

    impl Bench {
        fn new() -> Self {
            let bench = Self {
                home: tempfile::tempdir().unwrap(),
                now: Arc::default(),
            };
            bench.write("Sounds/memes/FAHHH meme.wav", "yell");
            bench.write("Sounds/big_whoosh.mp3", "whoosh");
            bench
        }

        fn root(&self) -> PathBuf {
            self.home.path().canonicalize().unwrap()
        }

        fn write(&self, path: &str, text: &str) -> PathBuf {
            let path = self.root().join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(&path, text).unwrap();
            path
        }

        fn folders(&self, music: Option<PathBuf>) -> Folders {
            let now = Arc::clone(&self.now);
            let clock: Clock = Arc::new(move || now.load(Ordering::Relaxed));
            Folders::new(&self.root().join("data"), music, clock)
        }

        fn sounds(&self) -> String {
            self.root().join("Sounds").display().to_string()
        }
    }

    fn places(folder: &SoundFolder) -> Vec<&str> {
        folder
            .sounds
            .iter()
            .map(|sound| sound.rel.as_str())
            .collect()
    }

    fn add(folders: &Folders, path: &str) -> Vec<SoundFolder> {
        folders
            .add(path)
            .unwrap_or_else(|problem| panic!("{}", problem.0))
    }

    fn refusal(folders: &Folders, path: &str) -> String {
        folders.add(path).err().map(|problem| problem.0).unwrap()
    }

    #[test]
    fn only_sounds_that_lie_in_the_folder_are_listed() {
        let bench = Bench::new();
        bench.write("Sounds/notes.txt", "text");
        bench.write("Sounds/.hidden/secret.wav", "x");
        bench.write("Sounds/.hidden.wav", "x");
        bench.write("Sounds/empty.wav", "");
        bench.write("Sounds/node_modules/a.wav", "x");
        let outside = bench.write("outside.wav", "outside");
        symlink(outside, bench.root().join("Sounds/link.wav")).unwrap();
        let folders = bench.folders(None);
        assert_eq!(folders.list(false), []);
        let listed = add(&folders, &bench.sounds());
        assert_eq!(listed[0].name, "Sounds");
        assert_eq!(
            places(&listed[0]),
            ["big_whoosh.mp3", "memes/FAHHH meme.wav"]
        );
        assert_eq!(listed[0].sounds[0].name, "big whoosh");
        assert_eq!(add(&folders, &bench.sounds()).len(), 1);
        let after_restart = bench.folders(None).list(false);
        assert_eq!(after_restart, listed);
    }

    #[test]
    fn what_is_no_folder_of_sounds_is_refused() {
        let bench = Bench::new();
        let folders = bench.folders(None);
        assert!(refusal(&folders, "relative/path").contains("full path"));
        assert!(refusal(&folders, "").contains("full path"));
        let nowhere = bench.root().join("nope").display().to_string();
        assert_eq!(
            refusal(&folders, &nowhere),
            format!("Can't open {nowhere}.")
        );
        assert!(refusal(&folders, "/").contains("not the whole disk"));
        let file = bench.write("a.wav", "x").display().to_string();
        assert_eq!(refusal(&folders, &file), format!("{file} isn't a folder."));
        assert!(!bench.root().join("data").exists());
    }

    #[test]
    fn a_sound_is_found_by_its_id_only_while_it_lies_in_its_folder() {
        let bench = Bench::new();
        let listed = add(&bench.folders(None), &bench.sounds());
        let folders = bench.folders(None);
        let [whoosh, meme] = &listed[0].sounds[..] else {
            panic!("two sounds");
        };
        let found = folders.find(&meme.id).unwrap();
        assert_eq!(found.path, bench.root().join("Sounds/memes/FAHHH meme.wav"));
        assert_eq!((found.sound, found.folder), (meme.clone(), "Sounds".into()));
        for id in ["../../etc/passwd", "ffffffffffffffff", ""] {
            assert!(folders.find(id).is_none(), "{id}");
        }
        let outside = bench.write("outside.mp3", "outside");
        let file = bench.root().join("Sounds/big_whoosh.mp3");
        fs::remove_file(&file).unwrap();
        symlink(outside, &file).unwrap();
        assert!(folders.find(&whoosh.id).is_none());
    }

    #[test]
    fn a_folder_that_moved_is_missing_and_can_be_removed() {
        let bench = Bench::new();
        let folders = bench.folders(None);
        let id = add(&folders, &bench.sounds())[0].id.clone();
        let moved = bench.root().join("Moved");
        fs::rename(bench.root().join("Sounds"), &moved).unwrap();
        assert_eq!(folders.list(false)[0].sounds.len(), 2, "still fresh");
        let listed = folders.list(true);
        assert_eq!((listed[0].missing, listed[0].sounds.len()), (Some(true), 0));
        assert!(folders.remove(&id).is_ok_and(|left| left.is_empty()));
        assert!(moved.join("big_whoosh.mp3").exists());
        let kept = fs::read_to_string(bench.root().join("data").join(FILE)).unwrap();
        assert_eq!(kept, "{\n  \"folders\": []\n}\n");
    }

    #[test]
    fn the_disk_is_read_again_after_a_minute() {
        let bench = Bench::new();
        let folders = bench.folders(None);
        add(&folders, &bench.sounds());
        bench.write("Sounds/new.wav", "x");
        assert_eq!(folders.list(false)[0].sounds.len(), 2);
        bench.now.store(FRESH, Ordering::Relaxed);
        assert_eq!(folders.list(false)[0].sounds.len(), 3);
    }

    #[test]
    fn the_music_app_is_read_only_when_asked_for_and_again_when_its_list_changes() {
        let bench = Bench::new();
        let song = bench.write("Elsewhere/Yellow.m4a", "x");
        let list = |name: &str| {
            let place = url::Url::from_file_path(&song).unwrap();
            let song = format!(
                "<key>Name</key><string>{name}</string><key>Location</key><string>{place}</string>"
            );
            let list = format!("<key>Tracks</key><dict><key>1</key><dict>{song}</dict></dict>");
            bench.write("Library/Music/Library.xml", &list)
        };
        let file = list("Yellow");
        let folders = bench.folders(Some(bench.root().join("Library")));
        assert_eq!(folders.list(true), []);
        add(&folders, &bench.sounds());
        let listed = add(&folders, " @music ");
        assert_eq!(listed.len(), 2);
        let music = &listed[1];
        assert_eq!(music.name, "Music library");
        assert_eq!(music.path, file.display().to_string());
        assert_eq!(music.system, Some(SystemFolder::Music));
        assert_eq!(music.sounds[0].name, "Yellow");
        assert_eq!(folders.find(&music.sounds[0].id).unwrap().path, song);
        bench.now.store(FRESH * 100, Ordering::Relaxed);
        let before = lock(&folders.listed)[&music.id].at;
        folders.list(false);
        assert_eq!(
            lock(&folders.listed)[&music.id].at,
            before,
            "not read again"
        );
        list("Yellow, a longer name");
        assert_eq!(
            folders.list(false)[1].sounds[0].name,
            "Yellow, a longer name"
        );
    }

    #[test]
    fn a_missing_music_app_hides_no_other_folder() {
        let bench = Bench::new();
        let folders = bench.folders(None);
        add(&folders, &bench.sounds());
        let listed = add(&folders, MUSIC_APP);
        assert_eq!(listed[0].sounds.len(), 2);
        assert_eq!(
            (listed[1].missing, listed[1].path.as_str()),
            (Some(true), "~/Music")
        );
    }

    #[test]
    fn a_folder_lists_at_most_so_many_sounds() {
        let bench = Bench::new();
        for number in 0..=MOST_SOUNDS {
            bench.write(&format!("Many/{number:05}.wav"), "x");
        }
        let many = bench.root().join("Many").display().to_string();
        let listed = add(&bench.folders(None), &many);
        assert_eq!(listed[0].sounds.len(), MOST_SOUNDS);
        assert_eq!(listed[0].truncated, Some(true));
    }
}
