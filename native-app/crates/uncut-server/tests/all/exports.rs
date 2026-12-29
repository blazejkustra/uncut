//! Exports by the three methods, each made by a process of its own.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use crate::support::{Connection, Server};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use serde_json::{Value, json};
use uncut_core::review::{import_notes, read_notes};
use uncut_model::{JsonField as _, Project};

const PATIENCE: Duration = Duration::from_secs(15);

struct Stage {
    server: Server,
    client: Connection,
    jobs: u64,
    out: PathBuf,
}

impl Stage {
    /// A project with one title of so many frames, and an empty folder for its videos.
    fn with_title(frames: u32) -> Self {
        let server = Server::start();
        let mut client = server.connect();
        server.film(&mut client);
        if frames > 0 {
            let title = json!({ "op": "insert_item", "track": "text", "item": {
                "id": "title", "type": "text", "start": 0, "duration": frames, "text": "Title",
                "style": { "preset": "text.title" },
            } });
            client.ok("project.edit", json!({ "ops": [title] }));
        }
        let out = server.work().join("out");
        fs::create_dir(&out).unwrap();
        let jobs = client.request("export.jobs", json!({}));
        assert_eq!(client.event(jobs), json!([]));
        Self {
            server,
            client,
            jobs,
            out,
        }
    }

    fn asked(&self, name: &str) -> Value {
        json!({ "output": self.out.join(name), "quality": "draft", "loudness": "off" })
    }

    fn start(&mut self, asked: Value) -> String {
        let started = self.client.ok("export.start", asked);
        started["jobId"].as_str().unwrap().to_owned()
    }

    fn cancel(&mut self, id: &str) {
        let answer = self.client.ok("export.cancel", json!({ "jobId": id }));
        assert_eq!(answer, Value::Null);
    }

    /// The states of a job, until it is over.
    fn follow(&mut self, id: &str) -> Vec<Value> {
        self.follow_until(id, |job| job.get("finishedAt").is_some())
    }

    fn follow_until(&mut self, id: &str, is_reached: impl Fn(&Value) -> bool) -> Vec<Value> {
        let mut seen: Vec<Value> = Vec::new();
        loop {
            let mut jobs = self.client.event(self.jobs);
            let mut own = jobs.as_array_mut().unwrap().iter_mut();
            let Some(job) = own.find(|job| job["id"] == id).map(Value::take) else {
                continue;
            };
            if seen.last() != Some(&job) {
                seen.push(job);
            }
            if seen.last().is_some_and(&is_reached) {
                return seen;
            }
        }
    }

    fn files(&self) -> Vec<String> {
        files_in(&self.out)
    }
}

fn files_in(folder: &Path) -> Vec<String> {
    let entries = fs::read_dir(folder).unwrap();
    let names = entries.map(|entry| entry.unwrap().file_name().into_string().unwrap());
    let mut names: Vec<_> = names.collect();
    names.sort();
    names
}

fn phases(seen: &[Value]) -> Vec<&str> {
    let mut phases: Vec<_> = seen
        .iter()
        .filter_map(|job| job["phase"].as_str())
        .collect();
    phases.dedup();
    phases
}

fn wait_until(what: &str, is_so: impl Fn() -> bool) {
    let started = Instant::now();
    while !is_so() {
        assert!(started.elapsed() < PATIENCE, "never {what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn a_job_goes_from_the_queue_to_a_finished_file() {
    let mut stage = Stage::with_title(45);
    let id = stage.start(stage.asked("film.mp4"));
    let seen = stage.follow(&id);
    assert_eq!(phases(&seen), ["queued", "preparing", "rendering", "done"]);
    let progress: Vec<_> = seen
        .iter()
        .filter_map(|job| job["progress"].as_f64())
        .collect();
    assert!(progress.is_sorted() && progress.last() == Some(&1.0));
    let done = seen.last().unwrap();
    assert_eq!(
        (&done["seconds"], &done["fps"]),
        (&json!(1.5), &json!(30.0))
    );
    assert_eq!(
        (&done["width"], &done["height"]),
        (&json!(1280.0), &json!(720.0))
    );
    assert_eq!(done["motionBlur"], false);
    assert!(
        done.get("error").is_none() && done.get("warnings").is_none(),
        "{done}"
    );
    assert!(["hardware", "software"].contains(&done["encoder"].as_str().unwrap()));
    assert_eq!(stage.files(), ["film.mp4"]);
}

#[test]
fn a_review_page_carries_its_video_and_its_notes_come_back() {
    let mut stage = Stage::with_title(45);
    let mut asked = stage.asked("Film review.html");
    asked["review"] = json!(true);
    asked["range"] = json!({ "from": 15, "to": 45 });
    let id = stage.start(asked);
    let ended = stage.follow(&id).pop().unwrap();
    assert_eq!(ended["phase"], "done", "{ended}");
    assert_eq!(stage.files(), ["Film review.html"]);
    let page = fs::read_to_string(stage.out.join("Film review.html")).unwrap();
    let pieces = page.split("class=\"piece\">").skip(1);
    let pieces = pieces.map(|piece| piece.split_once("</script>").unwrap().0);
    let video: Vec<u8> = pieces.flat_map(|it| STANDARD.decode(it).unwrap()).collect();
    assert_eq!(&video[4..8], b"ftyp");
    let review = page.split_once("id=\"review\">").unwrap().1;
    let review = review.split_once("</script>").unwrap().0;
    let mut handed: Value = serde_json::from_str(review).unwrap();
    handed["comments"] = json!([{ "id": "a", "seconds": 0.5, "text": "Slower" }]);
    let project = stage.client.ok("project.get", json!({}))["project"].take();
    let project = Project::from_value(project).unwrap();
    let import = import_notes(&project, &read_notes(&handed.to_string()).unwrap()).unwrap();
    assert!(import.warnings.is_empty(), "{:?}", import.warnings);
    let ops = import.plan.unwrap().ops;
    assert_eq!(ops[0].to_value()["set"]["reviewNotes"][0]["frame"], 30);
}

#[test]
fn exports_are_made_one_after_another() {
    let mut stage = Stage::with_title(300);
    let first = stage.start(stage.asked("one.mp4"));
    let second = stage.start(stage.asked("two.mp4"));
    let third = stage.start(stage.asked("three.mp4"));
    let same = stage.client.error("export.start", stage.asked("two.mp4"));
    assert_eq!(same["reason"], "busy");
    stage.cancel(&third);
    stage.cancel("unknown");
    let jobs_of = |jobs: &Value, id: &str| -> Value {
        let mut jobs = jobs.as_array().unwrap().iter();
        jobs.find(|job| job["id"] == id)
            .cloned()
            .unwrap_or_default()
    };
    loop {
        let jobs = stage.client.event(stage.jobs);
        let [first, second, third] = [&first, &second, &third].map(|id| jobs_of(&jobs, id));
        if ["preparing", "rendering", "done"].contains(&second["phase"].as_str().unwrap_or("")) {
            assert_eq!(first["phase"], "done");
        }
        if second["phase"] == "done" {
            assert_eq!(third["phase"], "cancelled");
            assert!(third.get("elapsedSeconds").is_none());
            break;
        }
    }
    assert_eq!(stage.files(), ["one.mp4", "two.mp4"]);
}

#[test]
fn a_cancelled_job_leaves_no_file_and_no_process() {
    let mut stage = Stage::with_title(3000);
    for progress in [0.0, 0.01, 0.3] {
        let id = stage.start(stage.asked("film.mp4"));
        stage.follow_until(&id, |job| {
            job["phase"] == "rendering" && job["progress"].as_f64() >= Some(progress)
        });
        stage.cancel(&id);
        let ended = stage.follow(&id).pop().unwrap();
        assert_eq!(ended["phase"], "cancelled", "{ended}");
        assert!(stage.files().is_empty(), "{:?}", stage.files());
        assert!(!has_worker(&stage.out));
    }
}

/// Whether a process still has a file in the folder open.
fn has_worker(folder: &Path) -> bool {
    let listed = Command::new("lsof").arg("+D").arg(folder).output();
    listed.is_ok_and(|listed| !listed.stdout.is_empty())
}

#[test]
fn an_export_ends_with_the_service() {
    let mut stage = Stage::with_title(3000);
    let id = stage.start(stage.asked("film.mp4"));
    stage.follow_until(&id, |job| job["progress"].as_f64() > Some(0.0));
    let Stage { server, out, .. } = stage;
    drop(server.service);
    assert!(files_in(&out).is_empty());
}

#[test]
fn everything_wrong_is_told_before_the_job_begins() {
    let mut stage = Stage::with_title(30);
    fs::write(stage.out.join("there.mp4"), "mine").unwrap();
    let with = |more: Value| {
        let mut asked = stage.asked("film.mp4");
        let fields = asked.as_object_mut().unwrap();
        fields.extend(more.as_object().cloned().unwrap());
        asked
    };
    let video = |video: Value| with(json!({ "video": video }));
    let cases = [
        (with(json!({ "output": "film.mp4" })), "invalid-path"),
        (
            with(json!({ "output": stage.out.join("film.mov") })),
            "invalid-path",
        ),
        (
            with(json!({ "output": stage.out.join("no/film.mp4") })),
            "invalid-path",
        ),
        (
            with(json!({ "output": "/System/film.mp4" })),
            "invalid-path",
        ),
        (
            with(json!({ "output": stage.out.join("there.mp4") })),
            "exists",
        ),
        (
            with(json!({ "range": { "from": 900, "to": 960 } })),
            "empty",
        ),
        (video(json!({ "bitrateMbps": 0.01 })), "invalid-settings"),
        (video(json!({ "fps": 240 })), "invalid-settings"),
        (video(json!({ "shortSide": 9000 })), "invalid-settings"),
        (video(json!({ "alpha": true })), "invalid-settings"),
        (with(json!({ "review": true })), "invalid-path"),
    ];
    for (asked, reason) in cases {
        let refused = stage.client.error("export.start", asked.clone());
        assert_eq!(refused["reason"], reason, "{asked}: {refused}");
    }
    assert_eq!(stage.client.event_count(stage.jobs), 0);
    assert_eq!(stage.files(), ["there.mp4"]);
    let mut empty = Stage::with_title(0);
    let refused = empty.client.error("export.start", empty.asked("film.mp4"));
    assert_eq!(refused["reason"], "empty");
    empty.client.ok("project.close", json!({}));
    let refused = empty.client.error("export.start", empty.asked("film.mp4"));
    assert_eq!(
        refused,
        json!({ "_tag": "ExportError", "reason": "no-project", "message": "Open a project first." })
    );
}

#[test]
fn a_killed_worker_is_a_failed_job_that_leaves_nothing() {
    let mut stage = Stage::with_title(3000);
    let id = stage.start(stage.asked("film.mp4"));
    stage.follow_until(&id, |job| job["progress"].as_f64() > Some(0.0));
    let folder = stage.files().pop().unwrap();
    let worker = folder.split('-').nth(3).unwrap().to_owned();
    assert!(
        Command::new("kill")
            .args(["-9", &worker])
            .status()
            .unwrap()
            .success()
    );
    let ended = stage.follow(&id).pop().unwrap();
    assert_eq!(ended["phase"], "failed");
    assert_eq!(ended["error"], "The export stopped unexpectedly.");
    wait_until("empty", || stage.files().is_empty());
}
