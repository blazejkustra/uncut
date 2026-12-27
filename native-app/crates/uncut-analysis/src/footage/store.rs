//! The index on disk: one SQLite file for every project, by what is in the media, so that a clip
//! in two projects is stored once. All but the descriptions can be made again from the projects'
//! caches, so a file that can't be opened is started over.

use std::fs;
use std::path::{Path, PathBuf};

use rusqlite::{Connection, Error, ErrorCode, OptionalExtension, Row, TransactionBehavior, params};
use serde_json::Value;
use uncut_compat::json;
use uncut_compat::text::trim;
use uncut_store::iso_now;

use super::passages::{Passage, matched_words, terms_of, two_places};
use super::schema::connect;
use crate::queue::TargetKind;

const CONTEXT_WORDS: usize = 8;

pub type StoreResult<T> = rusqlite::Result<T>;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Source {
    Speech,
    Visual,
}

/// What is on screen in a part of a file.
#[derive(Clone, Debug, PartialEq)]
pub struct Note {
    pub start: f64,
    pub end: f64,
    pub text: String,
}

/// A media of a project, and the content it had when it was seen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Place {
    pub project_folder: PathBuf,
    pub project_name: String,
    pub media: String,
    pub fingerprint: String,
    pub path: PathBuf,
    /// The size and time of the file, which say whether it has to be read again.
    pub stamp: String,
    pub name: String,
    pub kind: TargetKind,
}

/// A moment that matches a search.
#[derive(Clone, Debug, PartialEq)]
pub struct Moment {
    pub id: String,
    pub fingerprint: String,
    pub source: Source,
    pub start: f64,
    pub end: f64,
    /// The words around the match.
    pub before: String,
    pub matched: String,
    pub after: String,
}

/// How many clips have a sound, and how many of them have their speech indexed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    pub clips: u32,
    pub indexed: u32,
    /// Indexed in all projects.
    pub everywhere: u32,
}

#[derive(Debug)]
pub struct Store {
    db: Connection,
}

struct Found {
    fingerprint: String,
    source: Source,
    start: f64,
    end: f64,
    text: String,
    times: Option<String>,
}

impl Store {
    /// A file that can't be used is made anew. One that another Uncut keeps busy stays as it is.
    pub fn open(file: &Path) -> Self {
        let is_busy = |error: &Error| {
            let code = error.sqlite_error_code();
            matches!(
                code,
                Some(ErrorCode::DatabaseBusy | ErrorCode::DatabaseLocked)
            )
        };
        match connect(file) {
            Ok(Some(db)) => return Self { db },
            Err(error) if is_busy(&error) => {
                tracing::warn!("the footage index is busy, this one stays in memory");
                return Self::in_memory();
            }
            Ok(None) => tracing::warn!("the footage index has another format: starting over"),
            Err(error) => tracing::warn!("starting the footage index over: {error}"),
        }
        for suffix in ["", "-wal", "-shm"] {
            let mut path = file.as_os_str().to_owned();
            path.push(suffix);
            let _ = fs::remove_file(path);
        }
        match connect(file) {
            Ok(Some(db)) => Self { db },
            _ => {
                tracing::error!("the footage index stays in memory: its file can't be made");
                Self::in_memory()
            }
        }
    }

    pub fn in_memory() -> Self {
        let db = connect(Path::new(":memory:"));
        Self {
            db: db.ok().flatten().expect("a database in memory opens"),
        }
    }

    fn change(&mut self, work: impl FnOnce(&Connection) -> StoreResult<()>) -> StoreResult<()> {
        let change = self
            .db
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        work(&change)?;
        change.commit()
    }

    /// What is in a file that didn't change since it was seen.
    pub fn known_fingerprint(
        &self,
        project_folder: &Path,
        media: &str,
        path: &Path,
        stamp: &str,
    ) -> StoreResult<Option<String>> {
        let mut query = self.db.prepare_cached(
            "SELECT fingerprint FROM places
             WHERE dir = ? AND media_id = ? AND path = ? AND stamp = ?",
        )?;
        let known = params![text_of(project_folder), media, text_of(path), stamp];
        query.query_row(known, |row| row.get(0)).optional()
    }

    /// Replaces what was known of a project. What is known of `absent` media stays: their files
    /// may be on a disk that comes back.
    pub fn set_places(
        &mut self,
        project_folder: &Path,
        places: &[Place],
        absent: &[&str],
    ) -> StoreResult<()> {
        let folder = text_of(project_folder);
        self.change(|db| {
            let absent = Value::from(absent).to_string();
            db.prepare_cached(
                "DELETE FROM places
                 WHERE dir = ? AND media_id NOT IN (SELECT value FROM json_each(?))",
            )?
            .execute(params![folder, absent])?;
            let mut insert = db.prepare_cached(
                "INSERT OR REPLACE INTO places
                 (dir, media_id, fingerprint, project, path, stamp, name, kind)
                 VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
            )?;
            for place in places {
                insert.execute(params![
                    folder,
                    place.media,
                    place.fingerprint,
                    place.project_name,
                    text_of(&place.path),
                    place.stamp,
                    place.name,
                    name_of(place.kind),
                ])?;
            }
            Ok(())
        })
    }

    /// Forgets these projects, and then every clip that is in no project.
    pub fn prune(&mut self, gone: &[PathBuf]) -> StoreResult<()> {
        self.change(|db| {
            for folder in gone {
                db.execute("DELETE FROM places WHERE dir = ?", [text_of(folder)])?;
            }
            db.execute_batch(
                "DELETE FROM passages WHERE fingerprint NOT IN (SELECT fingerprint FROM places);
                 DELETE FROM clips WHERE fingerprint NOT IN (SELECT fingerprint FROM places);",
            )
        })
    }

    pub fn project_folders(&self) -> StoreResult<Vec<PathBuf>> {
        let mut query = self.db.prepare("SELECT DISTINCT dir FROM places")?;
        let folders = query.query_map([], |row| Ok(PathBuf::from(row.get::<_, String>(0)?)))?;
        folders.collect()
    }

    pub fn places(&self, fingerprint: &str) -> StoreResult<Vec<Place>> {
        let mut query = self.db.prepare_cached(
            "SELECT dir, media_id, fingerprint, project, path, stamp, name, kind
             FROM places WHERE fingerprint = ?",
        )?;
        query.query_map([fingerprint], place_of)?.collect()
    }

    pub fn is_indexed(&self, fingerprint: &str) -> StoreResult<bool> {
        let mut query = self
            .db
            .prepare_cached("SELECT 1 FROM clips WHERE fingerprint = ?")?;
        query.exists([fingerprint])
    }

    /// Replaces the speech of a clip. No passages say that there is none.
    pub fn put_speech(&mut self, fingerprint: &str, passages: &[Passage]) -> StoreResult<()> {
        self.change(|db| {
            db.prepare_cached("DELETE FROM passages WHERE fingerprint = ? AND source = 'speech'")?
                .execute([fingerprint])?;
            let mut insert = db.prepare_cached(
                "INSERT INTO passages (fingerprint, source, start, end, text, times)
                 VALUES (?, 'speech', ?, ?, ?, ?)",
            )?;
            for passage in passages {
                insert.execute(params![
                    fingerprint,
                    passage.start,
                    passage.end,
                    passage.text,
                    times_text(passage),
                ])?;
            }
            db.prepare_cached(
                "INSERT OR REPLACE INTO clips (fingerprint, indexed_at) VALUES (?, ?)",
            )?
            .execute([fingerprint, &iso_now()])?;
            Ok(())
        })
    }

    /// Adds what is on screen. A note replaces those that it overlaps. One that only begins where
    /// another ends is the next shot.
    pub fn put_notes(&mut self, fingerprint: &str, notes: &[Note]) -> StoreResult<()> {
        self.change(|db| {
            for note in notes {
                let (start, end) = (two_places(note.start), two_places(note.end));
                db.execute(
                    "DELETE FROM passages WHERE fingerprint = ?1 AND source = 'visual'
                     AND ((start < ?3 AND end > ?2) OR (start = ?2 AND end = ?3))",
                    params![fingerprint, start, end],
                )?;
                let words: Vec<_> = note.text.split_whitespace().collect();
                db.execute(
                    "INSERT INTO passages (fingerprint, source, start, end, text)
                     VALUES (?, 'visual', ?, ?, ?)",
                    params![fingerprint, start, end, words.join(" ")],
                )?;
            }
            Ok(())
        })
    }

    /// Pictures have no speech, so they don't count.
    pub fn counts(&self, project_folder: Option<&Path>) -> StoreResult<Counts> {
        let count = |rest: &str, folder: Option<&Path>| -> StoreResult<u32> {
            let mut query = self.db.prepare_cached(&format!(
                "SELECT COUNT(DISTINCT p.fingerprint) FROM places p {rest}
                 p.kind != 'image' AND (?1 IS NULL OR p.dir = ?1)"
            ))?;
            query.query_row([folder.map(text_of)], |row| row.get(0))
        };
        let indexed = "JOIN clips c ON c.fingerprint = p.fingerprint WHERE";
        let everywhere = count(indexed, None)?;
        let Some(folder) = project_folder else {
            return Ok(Counts {
                everywhere,
                ..Counts::default()
            });
        };
        Ok(Counts {
            clips: count("WHERE", Some(folder))?,
            indexed: count(indexed, Some(folder))?,
            everywhere,
        })
    }

    /// Whether what is new in a project is transcribed without being asked for.
    pub fn is_auto(&self, project_folder: &Path) -> StoreResult<bool> {
        let mut query = self
            .db
            .prepare_cached("SELECT 1 FROM projects WHERE dir = ? AND auto = 1")?;
        query.exists([text_of(project_folder)])
    }

    pub fn set_auto(&self, project_folder: &Path, is_auto: bool) -> StoreResult<()> {
        self.db.execute(
            "INSERT OR REPLACE INTO projects (dir, auto) VALUES (?, ?)",
            params![text_of(project_folder), is_auto],
        )?;
        Ok(())
    }

    /// The best moments: every word in one passage, and when there is none, any of them. The start
    /// of a word is enough. A text in quotes is looked for as it stands.
    pub fn search(
        &self,
        text: &str,
        project_folder: Option<&Path>,
        limit: usize,
    ) -> StoreResult<Vec<Moment>> {
        let terms = terms_of(text);
        if terms.is_empty() {
            return Ok(Vec::new());
        }
        let parts: Vec<_> = if is_quoted(text) {
            vec![format!("\"{}\"*", terms.join(" "))]
        } else {
            terms.iter().map(|term| format!("\"{term}\"*")).collect()
        };
        // Passages overlap, so two of them can be the same moment.
        let fetched = limit * 3 + 10;
        let mut found = self.passages(&parts.join(" "), project_folder, fetched)?;
        if found.is_empty() && parts.len() > 1 {
            found = self.passages(&parts.join(" OR "), project_folder, fetched)?;
        }
        let mut moments: Vec<Moment> = Vec::new();
        for passage in found {
            let moment = moment_of(passage, &terms);
            if moments.iter().all(|other| other.id != moment.id) {
                moments.push(moment);
            }
        }
        moments.truncate(limit);
        Ok(moments)
    }

    fn passages(
        &self,
        expression: &str,
        project_folder: Option<&Path>,
        limit: usize,
    ) -> StoreResult<Vec<Found>> {
        let only_here = match project_folder {
            Some(_) => "AND p.fingerprint IN (SELECT fingerprint FROM places WHERE dir = ?3)",
            None => "AND ?3 IS NULL",
        };
        let mut query = self.db.prepare_cached(&format!(
            "SELECT p.fingerprint, p.source, p.start, p.end, p.text, p.times
             FROM passages_fts JOIN passages p ON p.id = passages_fts.rowid
             WHERE passages_fts MATCH ?1 {only_here}
             ORDER BY bm25(passages_fts), p.start LIMIT ?2"
        ))?;
        let asked = params![expression, limit as i64, project_folder.map(text_of)];
        query.query_map(asked, found_of)?.collect()
    }
}

fn is_quoted(text: &str) -> bool {
    let text = trim(text);
    text.len() > 2 && text.starts_with('"') && text.ends_with('"')
}

fn moment_of(found: Found, terms: &[String]) -> Moment {
    let words: Vec<_> = found.text.split(' ').collect();
    let times: Option<Vec<f64>> = found
        .times
        .as_deref()
        .and_then(|times| serde_json::from_str(times).ok());
    let times = times.filter(|times| times.len() == words.len() * 2);
    let run = times.and_then(|times| {
        let (first, last) = matched_words(&words, terms)?;
        Some((first, last, times[first * 2], times[last * 2 + 1]))
    });
    let (start, end) = run.map_or((found.start, found.end), |(_, _, start, end)| (start, end));
    let (before, matched, after) = match run {
        Some((first, last, ..)) => {
            let after = last + 1..words.len().min(last + 1 + CONTEXT_WORDS);
            (
                words[first.saturating_sub(CONTEXT_WORDS)..first].join(" "),
                words[first..=last].join(" "),
                words[after].join(" "),
            )
        }
        None => (String::new(), found.text.clone(), String::new()),
    };
    let source = source_name(found.source);
    let id = format!(
        "{}:{source}:{}",
        found.fingerprint,
        uncut_compat::number::to_text(start)
    );
    Moment {
        id,
        fingerprint: found.fingerprint,
        source: found.source,
        start,
        end,
        before,
        matched,
        after,
    }
}

fn times_text(passage: &Passage) -> String {
    let times = passage.times.iter().flat_map(|(start, end)| [*start, *end]);
    json::stringify(&times.map(json::number).collect())
}

fn found_of(row: &Row) -> StoreResult<Found> {
    let source: String = row.get(1)?;
    Ok(Found {
        fingerprint: row.get(0)?,
        source: if source == "visual" {
            Source::Visual
        } else {
            Source::Speech
        },
        start: row.get(2)?,
        end: row.get(3)?,
        text: row.get(4)?,
        times: row.get(5)?,
    })
}

fn place_of(row: &Row) -> StoreResult<Place> {
    let path = |at: usize| Ok::<_, rusqlite::Error>(PathBuf::from(row.get::<_, String>(at)?));
    let kind: String = row.get(7)?;
    Ok(Place {
        project_folder: path(0)?,
        media: row.get(1)?,
        fingerprint: row.get(2)?,
        project_name: row.get(3)?,
        path: path(4)?,
        stamp: row.get(5)?,
        name: row.get(6)?,
        kind: match kind.as_str() {
            "image" => TargetKind::Image,
            "audio" => TargetKind::Audio,
            _ => TargetKind::Video,
        },
    })
}

fn source_name(source: Source) -> &'static str {
    match source {
        Source::Speech => "speech",
        Source::Visual => "visual",
    }
}

fn name_of(kind: TargetKind) -> &'static str {
    match kind {
        TargetKind::Video => "video",
        TargetKind::Image => "image",
        TargetKind::Audio => "audio",
    }
}

fn text_of(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::footage::passages::{TimedWord, speech_passages};

    fn spoken(text: &str) -> Vec<Passage> {
        let words = text.split(' ').enumerate().map(|(at, word)| TimedWord {
            text: word.to_owned(),
            start: at as f64,
            end: at as f64 + 0.5,
        });
        speech_passages(&words.collect::<Vec<_>>())
    }

    fn place(folder: &str, fingerprint: &str) -> Place {
        Place {
            project_folder: folder.into(),
            project_name: "One".to_owned(),
            media: fingerprint.to_owned(),
            fingerprint: fingerprint.to_owned(),
            path: format!("/footage/{fingerprint}.mp4").into(),
            stamp: "1:1".to_owned(),
            name: format!("{fingerprint}.mp4"),
            kind: TargetKind::Video,
        }
    }

    fn store_with(clips: &[(&str, &str)]) -> Store {
        let mut store = Store::in_memory();
        for (fingerprint, text) in clips {
            let folder = format!("/p/{fingerprint}");
            let places = [place(&folder, fingerprint)];
            store.set_places(Path::new(&folder), &places, &[]).unwrap();
            store.put_speech(fingerprint, &spoken(text)).unwrap();
        }
        store
    }

    fn found(store: &Store, text: &str) -> Vec<Moment> {
        store.search(text, None, 5).unwrap()
    }

    fn clips(moments: &[Moment]) -> Vec<&str> {
        moments.iter().map(|it| it.fingerprint.as_str()).collect()
    }

    fn note(start: f64, end: f64, text: &str) -> Note {
        Note {
            start,
            end,
            text: text.to_owned(),
        }
    }

    #[test]
    fn a_moment_has_the_times_of_its_words_and_the_words_around_them() {
        let store = store_with(&[(
            "a",
            "we shipped the new render pipeline on friday afternoon",
        )]);
        let moment = found(&store, "render pipeline").remove(0);
        assert_eq!(moment.matched, "render pipeline");
        assert_eq!((moment.start, moment.end), (4.0, 5.5));
        assert_eq!(moment.before, "we shipped the new");
        assert_eq!(moment.after, "on friday afternoon");
        assert_eq!(moment.id, "a:speech:4");
        let places = store.places("a").unwrap();
        assert_eq!(places, [place("/p/a", "a")]);
    }

    #[test]
    fn words_match_by_their_start_without_case_and_accents_and_else_any_of_them() {
        let store = store_with(&[
            ("a", "Zażółć kamera nagrywa"),
            ("b", "the deployment finished"),
        ]);
        assert_eq!(clips(&found(&store, "deploy")), ["b"]);
        assert_eq!(found(&store, "KAMERA")[0].matched, "kamera");
        assert_eq!(clips(&found(&store, "zazołc")), ["a"]);
        assert_eq!(clips(&found(&store, "deployment nonsense")), ["b"]);
        assert_eq!(found(&store, "nothing"), []);
        assert_eq!(found(&store, "*:\"()"), []);
    }

    #[test]
    fn quotes_make_a_phrase() {
        let store = store_with(&[("a", "green tree by the river"), ("b", "tree green")]);
        assert_eq!(found(&store, "green tree").len(), 2);
        assert_eq!(clips(&found(&store, " \"green tree\" ")), ["a"]);
    }

    #[test]
    fn overlapping_passages_give_a_moment_once() {
        let filler: Vec<_> = (0..35).map(|at| format!("x{at}")).collect();
        let filler = filler.join(" ");
        let store = store_with(&[("a", &format!("{filler} needle {filler}"))]);
        assert_eq!(found(&store, "needle").len(), 1);
    }

    #[test]
    fn a_description_has_its_range_and_replaces_what_it_overlaps() {
        let mut store = store_with(&[("a", "words")]);
        let first = note(2.0, 6.0, "a red bicycle  on a bridge");
        store.put_notes("a", &[first]).unwrap();
        let moment = found(&store, "bicycle").remove(0);
        assert_eq!(moment.source, Source::Visual);
        assert_eq!((moment.start, moment.end), (2.0, 6.0));
        assert_eq!(moment.matched, "a red bicycle on a bridge");
        let second = note(5.0, 8.0, "a blue car");
        store.put_notes("a", &[second]).unwrap();
        assert_eq!(found(&store, "bicycle"), []);
        assert_eq!(found(&store, "car").len(), 1);
    }

    #[test]
    fn descriptions_of_shots_that_only_touch_are_all_kept() {
        let mut store = store_with(&[("a", "words")]);
        let shots = [
            note(0.0, 2.0, "a bridge"),
            note(2.0, 4.0, "a harbour"),
            note(4.0, 6.0, "a market"),
        ];
        store.put_notes("a", &shots).unwrap();
        for shot in ["bridge", "harbour", "market"] {
            assert_eq!(found(&store, shot).len(), 1, "{shot}");
        }
        store.put_notes("a", &[note(2.0, 4.0, "a ferry")]).unwrap();
        assert_eq!(found(&store, "harbour"), []);
        assert_eq!(found(&store, "bridge").len(), 1);
    }

    #[test]
    fn new_speech_replaces_the_old_and_keeps_the_descriptions() {
        let mut store = store_with(&[("a", "first version")]);
        let sunset = note(0.0, 1.0, "sunset");
        store.put_notes("a", &[sunset]).unwrap();
        store.put_speech("a", &spoken("second take")).unwrap();
        assert_eq!(found(&store, "first"), []);
        assert_eq!(found(&store, "second").len(), 1);
        assert_eq!(found(&store, "sunset").len(), 1);
    }

    #[test]
    fn a_search_can_stay_in_a_project_and_a_copied_clip_is_one_clip_in_two_places() {
        let (one, two) = (Path::new("/p/one"), Path::new("/p/two"));
        let mut store = Store::in_memory();
        let places = [place("/p/one", "shared"), place("/p/one", "own")];
        store.set_places(one, &places, &[]).unwrap();
        let places = [place("/p/two", "shared")];
        store.set_places(two, &places, &[]).unwrap();
        store.put_speech("shared", &spoken("common words")).unwrap();
        store.put_speech("own", &spoken("common own")).unwrap();
        assert_eq!(found(&store, "common").len(), 2);
        let here = store.search("common", Some(two), 5).unwrap();
        assert_eq!(clips(&here), ["shared"]);
        assert_eq!(store.places("shared").unwrap().len(), 2);
        let counts = |clips, indexed| Counts {
            clips,
            indexed,
            everywhere: 2,
        };
        assert_eq!(store.counts(Some(two)).unwrap(), counts(1, 1));
        assert_eq!(store.counts(None).unwrap(), counts(0, 0));
    }

    #[test]
    fn pruning_forgets_gone_projects_and_every_trace_of_their_clips() {
        let mut store = store_with(&[("a", "keep this"), ("b", "drop this")]);
        let picture = note(0.0, 1.0, "gone picture");
        store.put_notes("b", &[picture]).unwrap();
        store.prune(&["/p/b".into()]).unwrap();
        assert!(!store.is_indexed("b").unwrap());
        assert_eq!(found(&store, "drop"), []);
        assert_eq!(found(&store, "picture"), []);
        assert_eq!(found(&store, "keep").len(), 1);
    }

    #[test]
    fn a_damaged_file_and_one_of_another_version_are_started_over() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("footage-index.db");
        let try_it = || {
            let mut store = Store::open(&file);
            let places = [place("/p/a", "a")];
            store.set_places(Path::new("/p/a"), &places, &[]).unwrap();
            store.put_speech("a", &spoken("back again")).unwrap();
            drop(store);
            assert_eq!(found(&Store::open(&file), "back").len(), 1);
        };
        fs::write(&file, "not a database, not at all, ".repeat(100)).unwrap();
        try_it();
        let db = Connection::open(&file).unwrap();
        db.execute_batch("PRAGMA user_version = 9").unwrap();
        drop(db);
        assert_eq!(found(&Store::open(&file), "back"), []);
        try_it();
    }

    #[test]
    fn a_folder_that_cant_be_written_leaves_the_index_in_memory() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("missing/footage-index.db");
        let mut store = Store::open(&file);
        store.put_speech("a", &spoken("still there")).unwrap();
        assert_eq!(found(&store, "there").len(), 1);
    }
}
