//! The songs of the Music app that can be used: its own list, which it writes when "Share Library
//! XML with other applications" is on, or else the folder it keeps them in. Songs of Apple Music
//! are protected and left out.

use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::LazyLock;
use std::time::UNIX_EPOCH;

use regex::bytes::Regex;
use uncut_compat::text::{first_units, trim};
use uncut_protocol::FolderSound;
use url::Url;

use super::folders::{Walked, id_of, is_sound, walk};
use super::saving::extension_of;
use crate::paths::name_of;

const LISTS: [&str; 3] = [
    "Music/Library.xml",
    "iTunes/iTunes Music Library.xml",
    "iTunes/iTunes Library.xml",
];
const FOLDERS: [&str; 6] = [
    "Music/Media.localized/Music",
    "Music/Media/Music",
    "Music/Media.localized",
    "Music/Media",
    "iTunes/iTunes Media/Music",
    "iTunes/iTunes Music",
];
const MOST_SONGS: usize = 5000;
/// A list of about 100,000 songs.
const LARGEST_LIST: u64 = 256 * 1024 * 1024;
const PIECE: usize = 256 * 1024;
/// What isn't a song after so much text never will be.
const LONGEST_SONG: usize = 1024 * 1024;
const LONGEST_GAP: usize = 4096;
const LONGEST_NAME: usize = 120;

/// The folder that holds `Music` and `iTunes`.
pub struct MusicApp(PathBuf);

#[derive(Default)]
pub struct Library {
    /// The list or the folder that was read.
    pub place: Option<PathBuf>,
    pub walked: Walked,
    /// Songs that can't be used or aren't there.
    pub left_out: u32,
}

impl MusicApp {
    pub fn at(root: PathBuf) -> Self {
        Self(root)
    }

    pub fn root(&self) -> &Path {
        &self.0
    }

    /// Changes when a list does. None without one.
    pub fn stamp(&self) -> Option<String> {
        let stamps = LISTS.iter().map(|list| {
            let metadata = fs::metadata(self.0.join(list)).ok()?;
            let changed = metadata.modified().ok()?.duration_since(UNIX_EPOCH).ok()?;
            let stamp = format!("{}:{}", metadata.len(), changed.as_nanos());
            metadata.is_file().then_some(stamp)
        });
        let stamps: Vec<_> = stamps.map(Option::unwrap_or_default).collect();
        let is_there = stamps.iter().any(|stamp| !stamp.is_empty());
        is_there.then(|| stamps.join("|"))
    }

    /// None when there is no library.
    pub fn read(&self, id: &str) -> Option<Library> {
        let mut lists = LISTS.iter().map(|list| self.0.join(list));
        let listed = lists.find_map(|list| read_list(&list, id));
        listed.or_else(|| {
            let mut folders = FOLDERS.iter().map(|folder| self.0.join(folder));
            let folder = folders.find(|folder| folder.is_dir())?;
            Some(read_media(folder, id))
        })
    }
}

fn read_media(folder: PathBuf, id: &str) -> Library {
    let mut walked = walk(&folder, id);
    let before = walked.sounds.len();
    walked
        .sounds
        .retain(|sound| !sound.rel.starts_with("Apple Music/"));
    let left_out = (before - walked.sounds.len()) as u32;
    let kept: HashSet<_> = walked.sounds.iter().map(|sound| &sound.id).collect();
    walked.paths.retain(|id, _| kept.contains(id));
    Library {
        place: Some(folder),
        walked,
        left_out,
    }
}

/// None for a list without a song, so that the next one is tried.
fn read_list(list: &Path, id: &str) -> Option<Library> {
    let metadata = fs::metadata(list).ok()?;
    if !metadata.is_file() || metadata.len() > LARGEST_LIST {
        return None;
    }
    let mut library = Library {
        place: Some(list.to_path_buf()),
        ..Library::default()
    };
    let mut songs = 0;
    let read = read_songs(File::open(list).ok()?, PIECE, |song| {
        match song.path() {
            Ok(_) if songs == MOST_SONGS => {
                library.walked.is_cut = true;
                return false;
            }
            Ok(path) => {
                songs += 1;
                if !library.walked.add_song(id, song, path) {
                    library.left_out += 1;
                }
            }
            Err(NotUsable::Protected) => library.left_out += 1,
            Err(NotUsable::NoSong) => {}
        }
        true
    });
    read.ok().filter(|read| *read > 0).map(|_| library)
}

impl Walked {
    /// Whether the song's file is there.
    fn add_song(&mut self, folder: &str, song: &Song, path: PathBuf) -> bool {
        let metadata = fs::metadata(&path).ok().filter(fs::Metadata::is_file);
        let bytes = metadata.map_or(0, |metadata| metadata.len());
        if bytes == 0 {
            return false;
        }
        let file = name_of(&path);
        let stem = path.file_stem().unwrap_or_default().to_string_lossy();
        let name = line(song.text("Name"));
        let artist = song.text("Artist").or_else(|| song.text("Album Artist"));
        let place = [line(artist), line(song.text("Album")), file].into_iter();
        let place: Vec<_> = place.filter(|part| !part.is_empty()).collect();
        let id = id_of(&format!("{folder}/{}", path.display()));
        self.sounds.push(FolderSound {
            id: id.clone(),
            folder: folder.to_owned(),
            name: if name.is_empty() {
                stem.into_owned()
            } else {
                name
            },
            rel: place.join("/"),
            ext: extension_of(&path),
            bytes,
        });
        self.paths.insert(id, path);
        true
    }
}

/// Without slashes and breaks, and not too long.
fn line(text: Option<&str>) -> String {
    let is_break = |letter: char| letter == '/' || letter < ' ';
    let parts = text.unwrap_or_default().split(is_break);
    let parts: Vec<_> = parts.filter(|part| !part.is_empty()).collect();
    first_units(trim(&parts.join(" ")), LONGEST_NAME)
}

/// A song as the list has it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Song(HashMap<String, Entry>);

#[derive(Clone, Debug, PartialEq)]
enum Entry {
    Text(String),
    Flag(bool),
}

#[derive(Debug, PartialEq, Eq)]
enum NotUsable {
    /// A film or an episode, which nobody misses here.
    NoSong,
    Protected,
}

impl Song {
    fn is(&self, key: &str) -> bool {
        self.0.get(key) == Some(&Entry::Flag(true))
    }

    fn text(&self, key: &str) -> Option<&str> {
        match self.0.get(key)? {
            Entry::Text(text) => Some(text),
            Entry::Flag(_) => None,
        }
    }

    fn path(&self) -> Result<PathBuf, NotUsable> {
        if ["Has Video", "Movie", "TV Show", "Podcast"]
            .iter()
            .any(|key| self.is(key))
        {
            return Err(NotUsable::NoSong);
        }
        let kind = self.text("Kind").unwrap_or_default().to_lowercase();
        let is_elsewhere = self.text("Track Type").is_some_and(|kind| kind != "File");
        let is_protected = self.is("Protected") || self.is("Apple Music");
        if is_protected || is_elsewhere || kind.contains("protected") {
            return Err(NotUsable::Protected);
        }
        let place = self.text("Location").and_then(file_at);
        let place = place.filter(|path| is_sound(&extension_of(path)));
        place.ok_or(NotUsable::Protected)
    }
}

fn file_at(address: &str) -> Option<PathBuf> {
    let url = Url::parse(address).ok()?;
    let has_hidden_slash = url.path().to_ascii_lowercase().contains("%2f");
    if url.scheme() != "file" || has_hidden_slash {
        return None;
    }
    let path = url.to_file_path().ok()?;
    path.to_str().is_some().then_some(path)
}

/// Reads a list piece by piece and shows each song until `visit` has enough. Answers how many
/// there were.
fn read_songs(
    mut list: impl Read,
    piece: usize,
    mut visit: impl FnMut(&Song) -> bool,
) -> io::Result<usize> {
    let mut songs = Songs::default();
    let mut bytes = vec![0; piece];
    let mut count = 0;
    while !songs.has_ended {
        let read = list.read(&mut bytes)?;
        if read == 0 {
            break;
        }
        songs.feed(&bytes[..read]);
        while let Some(song) = songs.next() {
            count += 1;
            if !visit(&song) {
                return Ok(count);
            }
        }
    }
    Ok(count)
}

/// Finds the songs in the text of a property list, of which it keeps only what it hasn't read.
#[derive(Default)]
struct Songs {
    text: Vec<u8>,
    at: usize,
    has_started: bool,
    has_ended: bool,
}

const START: &str = r"<key>Tracks</key>\s*<dict>";
const SONG: &str = r"^\s*(?:(</dict>)|<key>[^<]*</key>\s*<dict>)";
const PAIR: &str = concat!(
    r"<key>([^<]*)</key>\s*(?:",
    r"<string>([^<]*)</string>|<integer>([^<]*)</integer>|<real>([^<]*)</real>|",
    r"<date>([^<]*)</date>|<(true|false)\s*/>)",
);
const END: &[u8] = b"</dict>";

fn pattern(text: &str) -> Regex {
    Regex::new(text).expect("the pattern is right")
}

impl Songs {
    fn feed(&mut self, more: &[u8]) {
        self.text.drain(..self.at);
        self.at = 0;
        self.text.extend_from_slice(more);
    }

    /// None when more text is needed, or when the songs have ended.
    fn next(&mut self) -> Option<Song> {
        static SONGS: LazyLock<(Regex, Regex)> = LazyLock::new(|| (pattern(START), pattern(SONG)));
        let (start, song) = &*SONGS;
        if self.has_ended {
            return None;
        }
        if !self.has_started {
            let Some(found) = start.find_at(&self.text, self.at) else {
                let kept = self.text.len().saturating_sub(64);
                self.at = self.at.max(kept);
                return None;
            };
            self.at = found.end();
            self.has_started = true;
        }
        let rest = &self.text[self.at..];
        let Some(head) = song.captures(rest) else {
            self.has_ended = rest.len() > LONGEST_GAP;
            return None;
        };
        if head.get(1).is_some() {
            self.has_ended = true;
            return None;
        }
        let body = &rest[head[0].len()..];
        let Some(end) = body.windows(END.len()).position(|it| it == END) else {
            self.has_ended = body.len() > LONGEST_SONG;
            return None;
        };
        let song = read_song(&body[..end]);
        self.at += head[0].len() + end + END.len();
        Some(song)
    }
}

fn read_song(body: &[u8]) -> Song {
    static PAIRS: LazyLock<Regex> = LazyLock::new(|| pattern(PAIR));
    let entries = PAIRS.captures_iter(body).map(|pair| {
        let value = match pair.get(6) {
            Some(flag) => Entry::Flag(flag.as_bytes() == b"true"),
            None => {
                let text = (2..=5).find_map(|at| pair.get(at));
                Entry::Text(decoded(text.map_or(b"", |text| text.as_bytes())))
            }
        };
        (decoded(&pair[1]), value)
    });
    Song(entries.collect())
}

/// Text without XML's escapes.
fn decoded(text: &[u8]) -> String {
    static ESCAPE: LazyLock<regex::Regex> = LazyLock::new(|| {
        let escape = r"(?i)&(lt|gt|amp|quot|apos|#[0-9]+|#x[0-9a-f]+);";
        regex::Regex::new(escape).expect("the pattern is right")
    });
    let text = String::from_utf8_lossy(text);
    let text = ESCAPE.replace_all(&text, |escape: &regex::Captures| {
        match &escape[1] {
            "lt" => '<',
            "gt" => '>',
            "amp" => '&',
            "quot" => '"',
            "apos" => '\'',
            number => numbered(number).unwrap_or('\u{fffd}'),
        }
        .to_string()
    });
    text.into_owned()
}

fn numbered(escape: &str) -> Option<char> {
    let number = escape.strip_prefix('#')?;
    let number = match number.strip_prefix(['x', 'X']) {
        Some(hexadecimal) => u32::from_str_radix(hexadecimal, 16),
        None => number.parse(),
    };
    char::from_u32(number.ok()?)
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEAD: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<plist version=\"1.0\">\n<dict>\n\t\
        <key>Major Version</key><integer>1</integer>\n\t<key>Tracks</key>\n\t<dict>\n";
    const TAIL: &str = "\t</dict>\n\t<key>Playlists</key>\n\t<array><dict><key>Name</key>\
        <string>Library</string><key>Playlist Items</key><array><dict><key>Track ID</key>\
        <integer>1</integer></dict></array></dict></array>\n</dict>\n</plist>\n";

    fn song(number: usize, rest: &str) -> String {
        format!(
            "\t<key>{number}</key>\n\t<dict>\n\t\t<key>Track ID</key><integer>{number}</integer>\n\t\t{rest}\n\t</dict>\n"
        )
    }

    fn text(key: &str, value: &str) -> String {
        format!("<key>{key}</key><string>{value}</string>")
    }

    fn located(path: &Path) -> String {
        let url = Url::from_file_path(path).unwrap().to_string();
        let url = url.replace("file:///", "file://localhost/");
        format!("{}{}", text("Track Type", "File"), text("Location", &url))
    }

    fn list(songs: &[String]) -> String {
        format!("{HEAD}{}{TAIL}", songs.concat())
    }

    fn read_all(list: &str, piece: usize) -> Vec<Song> {
        let mut songs = Vec::new();
        let read = read_songs(list.as_bytes(), piece, |song| {
            songs.push(song.clone());
            true
        });
        assert_eq!(read.unwrap(), songs.len());
        songs
    }

    #[test]
    fn songs_are_read_the_same_in_pieces_of_any_size() {
        let songs = [
            song(1, &text("Name", "Fix You &#38; Mé &amp; &lt;b&gt;")),
            song(
                2,
                &format!("{}<key>Protected</key><true/>", text("Name", "Locked")),
            ),
            song(3, "<key>Has Video</key><true />"),
        ];
        let whole = read_all(&list(&songs), 1 << 20);
        assert_eq!(whole.len(), 3, "the playlists are no songs");
        assert_eq!(whole[0].text("Name"), Some("Fix You & Mé & <b>"));
        assert!(whole[1].is("Protected"));
        for piece in [1, 2, 7, 64, 100] {
            assert_eq!(read_all(&list(&songs), piece), whole, "{piece}");
        }
    }

    #[test]
    fn an_escape_that_names_no_letter_is_replaced() {
        let bad = song(1, &text("Name", "Bad &#99999999; &#xD800; &#x1F600; ok"));
        let songs = read_all(&list(&[bad]), 4096);
        assert_eq!(
            songs[0].text("Name"),
            Some("Bad \u{fffd} \u{fffd} \u{1f600} ok")
        );
    }

    #[test]
    fn a_broken_list_ends() {
        let endless = format!("{HEAD}<key>1</key><dict>{}", "x".repeat(3 * LONGEST_SONG));
        assert_eq!(read_all(&endless, PIECE), []);
        let junk = format!("{HEAD}{}", "junk ".repeat(100_000));
        assert_eq!(read_all(&junk, PIECE), []);
        assert_eq!(read_all("", PIECE), []);
    }

    #[test]
    fn protected_and_streamed_songs_are_left_out() {
        let song = |rest: &str| read_all(&list(&[song(1, rest)]), 4096).remove(0);
        let place = text("Location", "file://localhost/a/Yellow%20one.m4a");
        assert_eq!(song(&place).path(), Ok("/a/Yellow one.m4a".into()));
        for rest in [
            text("Kind", "Protected AAC audio file"),
            text("Track Type", "Remote"),
            "<key>Apple Music</key><true/>".to_owned(),
            "<key>Protected</key><true/>".to_owned(),
        ] {
            let found = song(&format!("{place}{rest}")).path();
            assert_eq!(found, Err(NotUsable::Protected), "{rest}");
        }
        for place in [
            "file:///a/Locked.m4p",
            "https://example.com/a.mp3",
            "file://server/a.mp3",
            "file:///a%2Fb.mp3",
            "file:///a/notes.txt",
            "",
        ] {
            let found = song(&text("Location", place)).path();
            assert_eq!(found, Err(NotUsable::Protected), "{place}");
        }
        for key in ["Has Video", "Movie", "TV Show", "Podcast"] {
            let found = song(&format!("{place}<key>{key}</key><true/>")).path();
            assert_eq!(found, Err(NotUsable::NoSong), "{key}");
        }
    }

    #[test]
    fn songs_whose_files_are_gone_are_counted_and_reading_stops_at_the_most() {
        let home = tempfile::tempdir().unwrap();
        let root = home.path().canonicalize().unwrap();
        for number in 1..=3 {
            fs::write(root.join(format!("s{number}.mp3")), [1; 1000]).unwrap();
        }
        let songs = (1..=3 * MOST_SONGS).map(|number| {
            let place = located(&root.join(format!("s{number}.mp3")));
            let words = [text("Artist", "A/B"), text("Album", "C")].concat();
            song(number, &format!("{words}{place}"))
        });
        fs::create_dir(root.join("Music")).unwrap();
        let file = root.join("Music/Library.xml");
        fs::write(&file, list(&songs.collect::<Vec<_>>())).unwrap();
        let library = MusicApp::at(root).read("music").unwrap();
        assert_eq!(library.place, Some(file));
        assert!(library.walked.is_cut);
        let places = library.walked.sounds.iter().map(|sound| sound.rel.as_str());
        let expected = ["A B/C/s1.mp3", "A B/C/s2.mp3", "A B/C/s3.mp3"];
        assert_eq!(places.collect::<Vec<_>>(), expected);
        assert_eq!(library.walked.sounds[0].name, "s1");
        assert_eq!(library.walked.sounds[0].bytes, 1000);
        assert_eq!(library.left_out as usize, MOST_SONGS - 3);
    }

    #[test]
    fn without_a_list_the_folder_is_read() {
        let home = tempfile::tempdir().unwrap();
        let media = home.path().join("Music/Media.localized/Music");
        for file in [
            "Artist/Album/01 Song.m4a",
            "Artist/02 Locked.m4p",
            "Apple Music/X/Sub.m4a",
        ] {
            let file = media.join(file);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, "sound").unwrap();
        }
        let music = MusicApp::at(home.path().to_path_buf());
        assert_eq!(music.stamp(), None);
        let library = music.read("music").unwrap();
        assert_eq!(library.place, Some(media));
        assert_eq!(library.walked.sounds.len(), 1);
        assert_eq!(library.walked.paths.len(), 1);
        assert_eq!(library.walked.sounds[0].rel, "Artist/Album/01 Song.m4a");
        assert_eq!(library.left_out, 1);
        assert!(
            MusicApp::at(home.path().join("nothing"))
                .read("music")
                .is_none()
        );
    }
}
