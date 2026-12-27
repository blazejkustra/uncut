use std::fs;
use std::sync::Weak;

use serde_json::{Value, json};
use tempfile::TempDir;

use super::*;
use crate::cache::Cache;
use crate::footage::project::ProjectClip;
use crate::footage::store::Source;
use crate::queue::TargetKind;

const PATIENCE: Duration = Duration::from_secs(10);

/// A transcript that the indexer asked for, which a test ends.
#[derive(Clone)]
struct Pending {
    target: Target,
    job: AnalysisJob,
    outcome: Arc<Mutex<Option<Outcome>>>,
}

#[derive(Default)]
struct Heard {
    requests: Mutex<Vec<Pending>>,
    cancelled: Mutex<Vec<String>>,
    statuses: Mutex<Vec<Status>>,
}

struct Room {
    folder: TempDir,
    clips: Vec<ProjectClip>,
    indexer: Indexer,
    heard: Arc<Heard>,
}

fn transcript(text: &str) -> Value {
    let words = text.split(' ').enumerate();
    let words = words
        .map(|(at, word)| json!({ "text": word, "start": at, "end": at as f64 + 0.5, "p": 1 }));
    json!({ "hasAudio": true, "segments": [], "words": words.collect::<Vec<_>>() })
}

fn job_of(target: &Target, id: String, phase: JobPhase) -> AnalysisJob {
    AnalysisJob {
        id,
        project: target.project.clone(),
        media: target.media.clone(),
        media_ids: vec![target.media.clone()],
        analyzer: Analyzer::Transcript,
        phase,
        progress: 0.0,
        waits_for_export: false,
        stage: None,
        error: None,
        started_at: String::new(),
        finished_at: None,
    }
}

impl Heard {
    fn ask(&self, target: &Target) -> Asked {
        let mut requests = lock(&self.requests);
        let id = format!("job-{}", requests.len());
        let pending = Pending {
            target: target.clone(),
            job: job_of(target, id.clone(), JobPhase::Running),
            outcome: Arc::default(),
        };
        let outcome = Arc::clone(&pending.outcome);
        requests.push(pending);
        Asked {
            job: Some(id),
            outcome: Box::new(move || lock(&outcome).clone()),
        }
    }
}

impl Room {
    fn new() -> Self {
        Self::with_recent(|_| Vec::new())
    }

    fn with_recent(recent: fn(&Path) -> Vec<(PathBuf, String)>) -> Self {
        let folder = tempfile::tempdir().unwrap();
        let root = folder.path().to_path_buf();
        fs::create_dir(root.join("Demo.uncut")).unwrap();
        fs::create_dir(root.join("thumbs")).unwrap();
        let heard = Arc::<Heard>::default();
        let [asks, cancels, tells] = [&heard, &heard, &heard].map(Arc::clone);
        let surroundings = Surroundings {
            recent_projects: Box::new(move || recent(&root)),
            request: Box::new(move |target| asks.ask(target)),
            cancel_job: Box::new(move |id| lock(&cancels.cancelled).push(id.to_owned())),
            on_status: Box::new(move |status| lock(&tells.statuses).push(status)),
            pictures: folder.path().join("thumbs"),
            scan_delay: Duration::from_millis(1),
        };
        let indexer = Indexer::start(Store::in_memory(), surroundings).unwrap();
        let room = Self {
            folder,
            clips: Vec::new(),
            indexer,
            heard,
        };
        room.show();
        room
    }

    fn project(&self) -> PathBuf {
        self.folder.path().join("Demo.uncut")
    }

    fn show(&self) {
        self.indexer.project_changed(Some(ProjectFootage {
            folder: self.project(),
            name: "Demo".to_owned(),
            clips: self.clips.clone(),
        }));
    }

    fn add(&mut self, id: &str, kind: TargetKind) -> PathBuf {
        let path = self.folder.path().join(format!("{id}.mp4"));
        fs::write(&path, format!("the bytes of {id}")).unwrap();
        self.clips.push(ProjectClip {
            name: format!("{id}.mp4"),
            target: Target {
                project: self.project(),
                media: id.to_owned(),
                path: path.clone(),
                kind,
                has_sound: Some(true),
                seconds: Some(10.0),
            },
        });
        self.show();
        path
    }

    fn add_video(&mut self, id: &str) -> PathBuf {
        self.add(id, TargetKind::Video)
    }

    fn cache(&self, file: &Path, words: &str) {
        let cache = Cache::of(&self.project(), Fingerprint::of(file).unwrap());
        let written = cache.write(Analyzer::Transcript, &transcript(words));
        written.unwrap();
    }

    fn scan(&self) {
        self.indexer.shared.scan_soon();
        self.indexer.settle();
    }

    fn request(&self, at: usize) -> Pending {
        self.until(|| lock(&self.heard.requests).len() > at);
        lock(&self.heard.requests)[at].clone()
    }

    fn request_count(&self) -> usize {
        self.indexer.settle();
        lock(&self.heard.requests).len()
    }

    fn end(&self, at: usize, outcome: Outcome) {
        let pending = self.request(at);
        let is_asked = || {
            let state = self.indexer.shared.state();
            state.run.as_ref().is_some_and(|run| run.is_waiting())
        };
        self.until(is_asked);
        *lock(&pending.outcome) = Some(outcome);
        let mut job = pending.job;
        job.phase = JobPhase::Done;
        self.indexer.jobs_changed(&[job]);
    }

    fn end_with(&self, at: usize, words: &str) {
        let result = Arc::new(transcript(words));
        self.end(
            at,
            Outcome::Done {
                result,
                is_cached: false,
            },
        );
    }

    fn until(&self, is_so: impl Fn() -> bool) {
        let began = Instant::now();
        while !is_so() {
            assert!(began.elapsed() < PATIENCE, "it took too long");
            thread::sleep(Duration::from_millis(2));
        }
    }

    fn until_idle(&self) {
        self.until(|| !self.indexer.status().is_running);
    }

    fn found(&self, text: &str) -> Vec<Hit> {
        self.indexer.search(text, false, 10).unwrap()
    }

    fn describe(&self, path: &Path, text: &str) {
        let note = Note {
            start: 1.0,
            end: 3.0,
            text: text.to_owned(),
        };
        self.indexer.describe(path, &[note]).unwrap();
    }

    fn stored(&self, text: &str) -> usize {
        let store = self.indexer.shared.store();
        store.search(text, None, 10).unwrap().len()
    }
}

#[test]
fn a_scan_takes_in_what_is_cached_and_transcribes_nothing() {
    let mut room = Room::new();
    let path = room.add_video("talk");
    room.add_video("silent");
    room.cache(&path, "hello from the cache");
    room.scan();
    assert_eq!(room.request_count(), 0);
    let counts = room.indexer.status().counts;
    assert_eq!((counts.clips, counts.indexed), (2, 1));
    let hit = room.found("cache").remove(0);
    assert!(hit.is_here);
    assert_eq!((hit.place.media.as_str(), &hit.place.path), ("talk", &path));
    assert_eq!(hit.place.project_name, "Demo");
}

#[test]
fn a_run_goes_clip_by_clip_and_new_media_joins() {
    let mut room = Room::new();
    room.add_video("one");
    room.add_video("two");
    room.add("still", TargetKind::Image);
    room.indexer.begin().unwrap();
    let mut job = room.request(0).job;
    let status = room.indexer.status();
    assert_eq!(
        (status.is_running, status.current.as_deref()),
        (true, Some("one.mp4"))
    );
    job.progress = 0.5;
    room.until(|| {
        room.indexer.jobs_changed(std::slice::from_ref(&job));
        room.indexer.status().progress == 0.25
    });
    job.stage = Some(Stage::Model);
    room.indexer.jobs_changed(std::slice::from_ref(&job));
    let status = room.indexer.status();
    assert_eq!(
        (status.progress, status.waits_for),
        (0.0, Some(WaitsFor::Model))
    );
    room.end_with(0, "alpha words");
    room.request(1);
    assert_eq!(room.indexer.status().counts.indexed, 1);
    let result = Arc::new(json!({ "hasAudio": false }));
    room.end(
        1,
        Outcome::Done {
            result,
            is_cached: false,
        },
    );
    room.until_idle();
    assert_eq!(room.indexer.status().counts.indexed, 2);
    assert_eq!(room.found("alpha").len(), 1);

    room.add_video("three");
    assert_eq!(room.request(2).target.media, "three");
    room.end_with(2, "gamma");
    room.until_idle();
    assert_eq!(room.indexer.status().counts.indexed, 3);
}

#[test]
fn cancel_stops_the_job_keeps_what_is_indexed_and_stays_off() {
    let mut room = Room::new();
    for id in ["one", "two", "three"] {
        room.add_video(id);
    }
    room.indexer.begin().unwrap();
    room.end_with(0, "kept");
    room.request(1);
    room.until(|| {
        let state = room.indexer.shared.state();
        state.run.as_ref().is_some_and(Run::is_waiting)
    });
    room.indexer.cancel().unwrap();
    assert_eq!(*lock(&room.heard.cancelled), ["job-1"]);
    room.end(1, Outcome::Cancelled);
    room.until_idle();
    assert_eq!(room.indexer.status().counts.indexed, 1);

    room.add_video("four");
    assert_eq!(room.request_count(), 2);
    assert_eq!(room.found("kept").len(), 1);
    room.indexer.begin().unwrap();
    assert_eq!(room.request(2).target.media, "two");
}

#[test]
fn a_clip_that_fails_is_reported_and_isnt_tried_again() {
    let mut room = Room::new();
    room.add_video("bad");
    room.add_video("good");
    room.indexer.begin().unwrap();
    room.end(0, Outcome::Failed("whisper-cli isn't installed".to_owned()));
    room.end_with(1, "fine");
    room.until_idle();
    let status = room.indexer.status();
    assert_eq!(status.failed, 1);
    assert_eq!(status.error.as_deref(), Some("whisper-cli isn't installed"));
    room.scan();
    assert_eq!(room.request_count(), 2);
}

#[test]
fn a_transcript_made_for_somebody_else_replaces_what_is_indexed() {
    let mut room = Room::new();
    let path = room.add_video("talk");
    room.cache(&path, "first words");
    room.scan();
    room.cache(&path, "redone words");
    let target = room.clips[0].target.clone();
    let job = job_of(&target, "agent".to_owned(), JobPhase::Done);
    room.indexer.jobs_changed(std::slice::from_ref(&job));
    room.indexer.settle();
    assert_eq!(room.found("first"), []);
    assert_eq!(room.found("redone").len(), 1);
    let revision = room.indexer.status().revision;
    room.indexer.jobs_changed(&[job]);
    room.indexer.settle();
    assert_eq!(room.indexer.status().revision, revision);
}

#[test]
fn a_description_is_found_at_once_and_only_while_its_file_is_there() {
    let mut room = Room::new();
    let path = room.add_video("drone");
    room.scan();
    let revision = room.indexer.status().revision;
    room.describe(&path, "lighthouse at dusk");
    assert!(room.indexer.status().revision > revision);
    let hit = room.found("lighthouse").remove(0);
    assert_eq!(hit.moment.source, Source::Visual);
    assert_eq!(hit.place.media, "drone");

    let away = path.with_extension("away");
    fs::rename(&path, &away).unwrap();
    room.scan();
    let fingerprint = &hit.moment.fingerprint;
    assert_eq!(room.indexer.places(fingerprint).unwrap().len(), 1);
    assert_eq!(room.stored("lighthouse"), 1);
    assert_eq!(room.found("lighthouse"), []);
    fs::rename(&away, &path).unwrap();
    room.scan();
    assert_eq!(room.found("lighthouse").len(), 1);
}

#[test]
fn missing_files_dont_use_up_the_limit() {
    let mut room = Room::new();
    let gone = [room.add_video("gone-1"), room.add_video("gone-2")];
    let kept = room.add_video("kept");
    for path in &gone {
        room.describe(path, "lighthouse");
    }
    room.describe(
        &kept,
        "a lighthouse far away over the water at the end of a long evening",
    );
    for path in &gone {
        fs::remove_file(path).unwrap();
    }
    let hits = room.indexer.search("lighthouse", false, 1).unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].place.path, kept);
}

#[test]
fn a_deleted_project_goes_with_its_words_and_pictures() {
    let mut room = Room::new();
    let path = room.add_video("drone");
    room.cache(&path, "spoken words");
    room.describe(&path, "lighthouse at dusk");
    let fingerprint = Fingerprint::of(&path).unwrap();
    let picture = format!("thumbs/{}-1.jpg", fingerprint.as_str());
    let picture = room.folder.path().join(picture);
    fs::write(&picture, "a picture").unwrap();
    room.scan();
    assert!(picture.exists());
    assert_eq!((room.stored("spoken"), room.stored("lighthouse")), (1, 1));

    room.indexer.project_changed(None);
    fs::remove_dir_all(room.project()).unwrap();
    room.scan();
    assert_eq!(room.indexer.places(fingerprint.as_str()).unwrap(), []);
    assert_eq!((room.stored("spoken"), room.stored("lighthouse")), (0, 0));
    assert!(!picture.exists());
}

#[test]
fn a_project_on_a_disk_that_is_away_keeps_its_clips_and_removed_media_goes() {
    let mut room = Room::new();
    let path = room.add_video("drone");
    room.describe(&path, "lighthouse at dusk");
    room.indexer.project_changed(None);
    let away = tempfile::tempdir().unwrap();
    fs::rename(room.folder.path(), away.path().join("disk")).unwrap();
    room.indexer.settle();
    assert_eq!(room.stored("lighthouse"), 1);

    let mut room = Room::new();
    let path = room.add_video("drone");
    room.describe(&path, "lighthouse at dusk");
    room.clips.clear();
    room.show();
    room.indexer.settle();
    assert_eq!(room.stored("lighthouse"), 0);
}

#[test]
fn a_run_that_cant_begin_stops_and_can_begin_again() {
    let mut room = Room::new();
    room.add_video("drone");
    room.indexer.begin().unwrap();
    room.end(0, Outcome::Cancelled);
    room.until_idle();
    room.indexer.begin().unwrap();
    room.request(1);
}

#[test]
fn the_run_of_a_project_that_closes_ends_and_the_next_one_goes_on_with_its_own() {
    let mut room = Room::new();
    room.add_video("one");
    room.add_video("two");
    room.indexer.begin().unwrap();
    room.request(0);
    room.indexer.project_changed(None);
    room.end(0, Outcome::Cancelled);
    room.until_idle();
    assert_eq!(room.request_count(), 1);
    room.show();
    assert_eq!(room.request(1).target.media, "one");
}

#[test]
fn recent_projects_are_searched_without_being_open() {
    let room = Room::with_recent(|root| vec![(root.join("Other.uncut"), "Other".to_owned())]);
    let other = room.folder.path().join("Other.uncut");
    fs::create_dir(&other).unwrap();
    fs::write(other.join("a.mp4"), "some bytes").unwrap();
    let document =
        json!({ "media": [{ "id": "a", "kind": "video", "path": "a.mp4", "name": "A" }] });
    fs::write(other.join("project.json"), document.to_string()).unwrap();
    let cache = Cache::of(&other, Fingerprint::of(&other.join("a.mp4")).unwrap());
    cache
        .write(Analyzer::Transcript, &transcript("over there"))
        .unwrap();
    room.scan();
    let hit = room.found("there").remove(0);
    assert_eq!(
        (hit.is_here, hit.place.project_name.as_str()),
        (false, "Other")
    );
    assert_eq!(room.indexer.search("there", true, 5).unwrap(), []);
    assert_eq!(room.indexer.status().counts.everywhere, 1);
    assert_eq!(room.indexer.status().counts.clips, 0);
}

#[test]
fn closing_ends_the_thread() {
    let room = Room::new();
    let shared: Weak<Shared> = Arc::downgrade(&room.indexer.shared);
    drop(room);
    assert!(shared.upgrade().is_none());
}
