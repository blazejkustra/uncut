//! The queue, with programs of our own in the place of ffmpeg and whisper-cli.

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use tempfile::TempDir;
use tokio::time::timeout;
use uncut_analysis::agent_tools::{AgentTools, Asked};
use uncut_analysis::models::{Models, Source};
use uncut_analysis::{
    AnalysisJob, Analyzer, JobPhase, Outcome, Queue, Requested, Surroundings, Target, TargetKind,
    Wish, cached_result,
};
use uncut_media::tools::Tools;
use uncut_model::{JsonField, Project};

const PATIENCE: Duration = Duration::from_secs(20);

/// Waits for `go`, then sends three seconds of silence, or says that there is no sound.
const FFMPEG: &str = r#"
echo "$$" >> "$here/began"
while [ ! -e "$here/go" ]; do sleep 0.02; done
case "$*" in
  *silent.mp4*) echo "Stream map '0:a:0' matches no streams." >&2; exit 1;;
  *broken.mp4*) echo "broken.mp4: Invalid data found when processing input" >&2; exit 8;;
  *pcm_s16le*) head -c 96000 /dev/zero; echo "out_time_us=3000000" >&2;;
esac
"#;

/// Writes the recorded answer beside every sound it's given.
const WHISPER: &str = r#"
echo "$*" >> "$here/heard"
while [ $# -gt 0 ]; do
  if [ "$1" = "-of" ]; then cp "$here/answer.json" "$2.json"; fi
  shift
done
"#;

struct Room {
    folder: TempDir,
    queue: Queue,
    told: Arc<Mutex<Vec<Vec<AnalysisJob>>>>,
    is_exporting: Arc<AtomicBool>,
    is_open: Arc<AtomicBool>,
}

impl Room {
    fn new() -> Self {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().canonicalize().unwrap();
        let ffmpeg = program(&path, "ffmpeg", FFMPEG);
        program(&path, "whisper-cli", WHISPER);
        fs::write(path.join("answer.json"), recorded_answer().to_string()).unwrap();
        fs::create_dir_all(path.join("models")).unwrap();
        fs::write(path.join("models/ggml-tiny.en.bin"), "a model").unwrap();
        fs::create_dir(path.join("Film.uncut")).unwrap();
        let told = Arc::<Mutex<Vec<Vec<AnalysisJob>>>>::default();
        let is_exporting = Arc::<AtomicBool>::default();
        let is_open = Arc::new(AtomicBool::new(true));
        let nowhere = Source::Mirror("http://127.0.0.1:9".to_owned());
        let models = Models::new(path.join("models"), Some("tiny.en"), nowhere, |_| {});
        let hears = Arc::clone(&told);
        let (exporting, open) = (Arc::clone(&is_exporting), Arc::clone(&is_open));
        let queue = Queue::new(Surroundings {
            tools: Tools::new(Some(ffmpeg), None),
            models,
            find_whisper: Box::new(move || {
                let whisper = path.join("whisper-cli");
                whisper.exists().then_some(whisper)
            }),
            on_change: Box::new(move |jobs| hears.lock().unwrap().push(jobs.to_vec())),
            is_export_busy: Box::new(move || exporting.load(Ordering::SeqCst)),
            is_open: Box::new(move |_| open.load(Ordering::SeqCst)),
        });
        Self {
            folder,
            queue,
            told,
            is_exporting,
            is_open,
        }
    }

    fn path(&self) -> PathBuf {
        self.folder.path().canonicalize().unwrap()
    }

    fn project(&self) -> PathBuf {
        self.path().join("Film.uncut")
    }

    /// A media whose file holds its name, unless it's there already.
    fn media(&self, name: &str) -> Target {
        let path = self.path().join(name);
        if !path.exists() {
            fs::write(&path, name).unwrap();
        }
        Target {
            project: self.project(),
            media: format!("m-{name}"),
            path,
            kind: TargetKind::Video,
            has_sound: Some(true),
            seconds: Some(3.0),
        }
    }

    fn ask(&self, name: &str, analyzer: Analyzer) -> Requested {
        self.queue
            .request(&self.media(name), analyzer, Wish::default())
    }

    fn go(&self) {
        fs::write(self.path().join("go"), "").unwrap();
    }

    fn began(&self) -> Vec<i32> {
        let lines = fs::read_to_string(self.path().join("began")).unwrap_or_default();
        lines.lines().map(|line| line.parse().unwrap()).collect()
    }

    fn wait_for_programs(&self, count: usize) -> Vec<i32> {
        wait_until(|| self.began().len() >= count);
        self.began()
    }

    fn phases(&self) -> Vec<JobPhase> {
        self.queue.jobs().iter().map(|job| job.phase).collect()
    }

    fn cached(&self, name: &str, analyzer: Analyzer) -> Option<Value> {
        cached_result(&self.project(), &self.path().join(name), analyzer)
    }
}

impl Drop for Room {
    fn drop(&mut self) {
        self.queue.close();
    }
}

fn program(folder: &Path, name: &str, script: &str) -> PathBuf {
    let path = folder.join(name);
    let text = format!("#!/bin/sh\nhere='{}'\n{script}", folder.display());
    fs::write(&path, text).unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
    path
}

fn recorded_answer() -> Value {
    let token = |text: &str, from: u32, to: u32| json!({ "text": text, "offsets": { "from": from, "to": to }, "p": 0.9 });
    json!({
        "result": { "language": "en" },
        "transcription": [{
            "offsets": { "from": 0, "to": 1400 },
            "text": " Hello there.",
            "tokens": [
                token("[_BEG_]", 0, 0), token(" Hello", 200, 600), token(" there", 700, 1100),
                token(".", 1100, 1400),
            ],
        }],
    })
}

fn wait_until(mut is_so: impl FnMut() -> bool) {
    let begun = Instant::now();
    while !is_so() {
        assert!(begun.elapsed() < PATIENCE, "it takes too long");
        thread::sleep(Duration::from_millis(5));
    }
}

fn outcome(requested: Requested) -> Outcome {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build();
    let ended = async { tokio::time::timeout(PATIENCE, requested.outcome()).await };
    runtime.unwrap().block_on(ended).expect("the job ends")
}

fn is_alive(process: i32) -> bool {
    let process = rustix::process::Pid::from_raw(process).unwrap();
    rustix::process::test_kill_process(process).is_ok()
}

#[test]
fn a_result_is_kept_and_nothing_runs_for_it_again() {
    let room = Room::new();
    room.go();
    let first = outcome(room.ask("talk.mp4", Analyzer::Loudness));
    let Outcome::Done { result, is_cached } = first else {
        panic!("{first:?}");
    };
    assert!(!is_cached);
    assert_eq!(result["hasAudio"], true);
    assert_eq!(
        room.cached("talk.mp4", Analyzer::Loudness).as_ref(),
        Some(&*result)
    );

    let again = room.ask("talk.mp4", Analyzer::Loudness);
    assert!(again.job.is_none());
    assert!(matches!(
        outcome(again),
        Outcome::Done {
            is_cached: true,
            ..
        }
    ));
    fs::copy(room.path().join("talk.mp4"), room.path().join("copy.mp4")).unwrap();
    assert!(room.ask("copy.mp4", Analyzer::Loudness).job.is_none());
    assert_eq!(room.began().len(), 1);

    fs::write(room.path().join("talk.mp4"), "something else").unwrap();
    outcome(room.ask("talk.mp4", Analyzer::Loudness));
    assert_eq!(room.began().len(), 2);
}

#[test]
fn the_same_question_joins_the_job_that_answers_it() {
    let room = Room::new();
    let first = room.ask("talk.mp4", Analyzer::Loudness);
    fs::copy(room.path().join("talk.mp4"), room.path().join("copy.mp4")).unwrap();
    let copy = room.ask("copy.mp4", Analyzer::Loudness);
    let again = room.ask("talk.mp4", Analyzer::Loudness);
    let id = |requested: &Requested| requested.job.as_ref().unwrap().id.clone();
    assert_eq!(id(&first), id(&copy));
    assert_eq!(id(&first), id(&again));
    assert_eq!(room.queue.jobs()[0].media_ids, ["m-talk.mp4", "m-copy.mp4"]);
    room.go();
    for requested in [first, copy, again] {
        assert!(matches!(outcome(requested), Outcome::Done { .. }));
    }
    assert_eq!(room.began().len(), 1);
}

#[test]
fn two_jobs_run_at_a_time_and_one_transcript() {
    let room = Room::new();
    let mut asked = vec![
        room.ask("a.mp4", Analyzer::Transcript),
        room.ask("b.mp4", Analyzer::Transcript),
        room.ask("c.mp4", Analyzer::Loudness),
        room.ask("d.mp4", Analyzer::Loudness),
    ];
    room.wait_for_programs(2);
    let (running, queued) = (JobPhase::Running, JobPhase::Queued);
    assert_eq!(room.phases(), [running, queued, running, queued]);
    thread::sleep(Duration::from_millis(100));
    assert_eq!(room.began().len(), 2);
    room.go();
    for requested in asked.drain(..) {
        assert!(matches!(outcome(requested), Outcome::Done { .. }));
    }
    let told = room.told.lock().unwrap();
    let is_running = |job: &&AnalysisJob| job.phase == JobPhase::Running;
    let running = told
        .iter()
        .map(|jobs| jobs.iter().filter(is_running).count());
    assert_eq!(running.max(), Some(2));
}

#[test]
fn a_transcript_has_the_words_whisper_wrote() {
    let room = Room::new();
    room.go();
    let made = outcome(room.ask("talk.mp4", Analyzer::Transcript));
    let Outcome::Done { result, .. } = made else {
        panic!("{made:?}");
    };
    let words = result["words"].as_array().unwrap();
    let texts: Vec<_> = words
        .iter()
        .map(|word| word["text"].as_str().unwrap())
        .collect();
    assert_eq!(texts, ["Hello", "there."]);
    assert_eq!(
        (&words[1]["start"], &words[1]["end"]),
        (&json!(0.7), &json!(1.1))
    );
    assert_eq!(result["language"], "en");
    assert_eq!(
        room.cached("talk.mp4", Analyzer::Transcript).as_ref(),
        Some(&*result)
    );
    let heard = fs::read_to_string(room.path().join("heard")).unwrap();
    assert!(
        heard.contains("ggml-tiny.en.bin") && heard.contains("-l auto"),
        "{heard}"
    );
    let sound = heard
        .split_whitespace()
        .skip_while(|word| *word != "-f")
        .nth(1)
        .unwrap();
    assert!(!Path::new(sound).parent().unwrap().exists());

    let polish = room.queue.request(
        &room.media("talk.mp4"),
        Analyzer::Transcript,
        Wish {
            language: Some("pl"),
            ..Wish::default()
        },
    );
    assert!(polish.job.is_some());
    outcome(polish);
}

#[test]
fn an_export_goes_first() {
    let room = Room::new();
    let running = room.ask("a.mp4", Analyzer::Loudness);
    room.wait_for_programs(1);
    room.is_exporting.store(true, Ordering::SeqCst);
    room.queue.exports_changed();
    let waiting = room.ask("b.mp4", Analyzer::Loudness);
    assert!(waiting.job.as_ref().unwrap().waits_for_export);
    room.go();
    assert!(matches!(outcome(running), Outcome::Done { .. }));
    assert_eq!(room.phases(), [JobPhase::Done, JobPhase::Queued]);
    room.is_exporting.store(false, Ordering::SeqCst);
    room.queue.exports_changed();
    assert!(matches!(outcome(waiting), Outcome::Done { .. }));
    assert!(!room.queue.jobs()[1].waits_for_export);
}

#[test]
fn a_held_job_stands_still_until_it_may_go_on() {
    let room = Room::new();
    let requested = room.ask("a.mp4", Analyzer::Loudness);
    room.wait_for_programs(1);
    room.queue.hold(true);
    thread::sleep(Duration::from_millis(200));
    room.go();
    thread::sleep(Duration::from_millis(300));
    assert_eq!(room.phases(), [JobPhase::Running]);
    room.queue.hold(false);
    assert!(matches!(outcome(requested), Outcome::Done { .. }));
}

#[test]
fn a_cancelled_job_leaves_no_program_and_no_result() {
    let room = Room::new();
    let running = room.ask("a.mp4", Analyzer::Loudness);
    let waiting = [
        room.ask("b.mp4", Analyzer::Loudness),
        room.ask("c.mp4", Analyzer::Loudness),
    ];
    let programs = room.wait_for_programs(2);
    let id = |requested: &Requested| requested.job.as_ref().unwrap().id.clone();
    let [second, third] = waiting;
    room.queue.cancel(&id(&third));
    assert_eq!(outcome(third), Outcome::Cancelled);
    room.queue.hold(true);
    room.queue.cancel(&id(&running));
    assert_eq!(outcome(running), Outcome::Cancelled);
    room.queue.close();
    assert_eq!(outcome(second), Outcome::Cancelled);
    assert!(programs.iter().all(|program| !is_alive(*program)));
    assert_eq!(room.cached("a.mp4", Analyzer::Loudness), None);
    assert!(
        room.phases()
            .iter()
            .all(|phase| *phase == JobPhase::Cancelled)
    );
    assert_eq!(
        outcome(room.ask("d.mp4", Analyzer::Loudness)),
        Outcome::Cancelled
    );
}

#[test]
fn another_project_ends_the_jobs_of_this_one() {
    let room = Room::new();
    let requested = room.ask("a.mp4", Analyzer::Loudness);
    room.queue.keep_only(Some(&room.project()));
    assert_ne!(room.phases(), [JobPhase::Cancelled]);
    room.queue.keep_only(Some(Path::new("/other")));
    assert_eq!(outcome(requested), Outcome::Cancelled);
    room.is_open.store(false, Ordering::SeqCst);
    assert_eq!(
        outcome(room.ask("b.mp4", Analyzer::Loudness)),
        Outcome::Cancelled
    );
}

#[test]
fn what_has_no_sound_or_picture_needs_no_job() {
    let room = Room::new();
    let mut silent = room.media("mute.mp4");
    silent.has_sound = Some(false);
    let mut song = room.media("song.wav");
    song.kind = TargetKind::Audio;
    for (target, analyzer, answer) in [
        (&silent, Analyzer::Loudness, json!({ "hasAudio": false })),
        (&silent, Analyzer::Transcript, json!({ "hasAudio": false })),
        (&song, Analyzer::Video, json!({ "hasVideo": false })),
    ] {
        let requested = room.queue.request(target, analyzer, Wish::default());
        assert!(requested.job.is_none());
        let expected = Outcome::Done {
            result: Arc::new(answer),
            is_cached: false,
        };
        assert_eq!(requested.outcome_now(), Some(expected));
    }
    assert!(room.began().is_empty());
}

#[test]
fn failures_are_sentences() {
    let room = Room::new();
    room.go();
    let why = |requested: Requested| match outcome(requested) {
        Outcome::Failed(why) => why,
        other => panic!("{other:?}"),
    };
    let broken = why(room.ask("broken.mp4", Analyzer::Loudness));
    assert_eq!(
        broken,
        "The sound of this file couldn't be read. It may be damaged or not finished."
    );
    let job = room.queue.jobs().pop().unwrap();
    assert_eq!((job.phase, job.error), (JobPhase::Failed, Some(broken)));
    let mut gone = room.media("gone.mp4");
    fs::remove_file(&gone.path).unwrap();
    gone.media = "m-gone".to_owned();
    let why_gone = why(room
        .queue
        .request(&gone, Analyzer::Loudness, Wish::default()));
    assert!(why_gone.starts_with("The file isn't there any more:"));
    fs::remove_file(room.path().join("whisper-cli")).unwrap();
    let no_whisper = why(room.ask("talk.mp4", Analyzer::Transcript));
    assert!(no_whisper.contains("whisper"), "{no_whisper}");

    let silent = outcome(room.ask("silent.mp4", Analyzer::Loudness));
    let nothing = Arc::new(json!({ "hasAudio": false }));
    assert!(matches!(silent, Outcome::Done { result, .. } if result == nothing));
}

fn asked_by_agent(room: &Room, arguments: Value) -> Asked {
    let media = ["a.mp4", "b.mp4"].map(|name| {
        let target = room.media(name);
        json!({ "id": target.media, "kind": "video", "name": name, "path": target.path })
    });
    let project = json!({
        "format": "uncut/0", "name": "Film", "media": media, "tracks": [],
        "canvas": { "width": 1080, "height": 1080, "fps": 30 },
    });
    let Value::Object(arguments) = arguments else {
        panic!("{arguments}");
    };
    Asked {
        folder: room.project(),
        project: Arc::new(Project::from_value(project).unwrap()),
        arguments,
    }
}

fn now<T>(work: impl Future<Output = T>) -> T {
    let mut runtime = tokio::runtime::Builder::new_current_thread();
    runtime.enable_time().build().unwrap().block_on(work)
}

/// What an agent is told of a media whose job isn't over.
fn told(room: &Room, tool: &str, arguments: Value) -> Value {
    let asked = asked_by_agent(room, arguments);
    let tools = AgentTools::new(room.queue.clone(), Duration::from_millis(20));
    let told = now(async {
        match tool {
            "media_analyze" => tools.media_analyze(asked).await,
            _ => tools.transcript_read(asked).await,
        }
    });
    told.unwrap()
}

#[test]
fn an_agent_is_told_what_its_analysis_waits_for() {
    let room = Room::new();
    let sound = |media: &str| json!({ "media": media, "analyzers": ["loudness"] });
    room.is_exporting.store(true, Ordering::SeqCst);
    let behind_export = told(&room, "media_analyze", sound("m-a.mp4"));
    let expected = json!({ "state": "queued", "waitingFor": "an export to finish" });
    assert_eq!(behind_export["loudness"], expected);
    let note = behind_export["note"].as_str().unwrap();
    assert!(
        note.starts_with("Still analysing after 0 s. Call media_analyze again"),
        "{note}"
    );
    room.is_exporting.store(false, Ordering::SeqCst);
    room.queue.exports_changed();
    room.wait_for_programs(1);
    let running = json!({ "state": "running", "progress": 0.0 });
    assert_eq!(
        told(&room, "media_analyze", sound("m-a.mp4"))["loudness"],
        running
    );
    assert_eq!(room.queue.jobs().len(), 1);

    let words = |media: &str| told(&room, "transcript_read", json!({ "media": media }));
    let first = words("m-a.mp4");
    assert_eq!(first["transcript"]["state"], "running");
    let second = words("m-b.mp4");
    let expected = json!({ "state": "queued", "waitingFor": "another transcript to finish" });
    assert_eq!(second["transcript"], expected);
    let expected = "The transcript is waiting its turn after 0 s. Call transcript_read again with the same arguments; it joins the running job.";
    assert_eq!(second["note"], expected);
}

#[test]
fn a_call_that_was_ended_takes_only_the_jobs_along_that_nobody_else_wants() {
    let room = Room::new();
    let wanted = room.ask("a.mp4", Analyzer::Loudness);
    let tools = AgentTools::new(room.queue.clone(), PATIENCE);
    for media in ["m-a.mp4", "m-b.mp4"] {
        let sound = json!({ "media": media, "analyzers": ["loudness"] });
        let call = tools.media_analyze(asked_by_agent(&room, sound));
        let ended = now(async { timeout(Duration::from_millis(300), call).await });
        assert!(ended.is_err());
    }
    let since = Instant::now();
    while room.phases() != [JobPhase::Running, JobPhase::Cancelled] {
        assert!(since.elapsed() < PATIENCE, "{:?}", room.phases());
        thread::sleep(Duration::from_millis(10));
    }
    room.go();
    assert!(matches!(outcome(wanted), Outcome::Done { .. }));
}
