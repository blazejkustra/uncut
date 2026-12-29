//! Copies of the open project's footage: made in the background, told to every client, and handed
//! out until the footage changes.

use std::fs;
use std::io::{BufRead, BufReader};
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use crate::support::{Connection, Server, TOKEN, authorised, http};
use serde_json::{Value, json};
use uncut_core::source::ReversedRange;
use uncut_engine::MediaLibrary;
use uncut_media::MediaAddress;
use uncut_server::Options;

const PATIENCE: Duration = Duration::from_secs(60);

struct Stage {
    server: Server,
    client: Connection,
    film: PathBuf,
    states: u64,
}

impl Stage {
    /// An open project without media.
    fn new() -> Self {
        let server = Server::start_with(|_, options| Options {
            makes_small_copies: true,
            ..options
        });
        let mut client = server.connect();
        let film = server.film(&mut client);
        let states = client.request("media.proxies", json!({}));
        assert_eq!(client.event(states), json!([]));
        Self {
            server,
            client,
            film,
            states,
        }
    }

    /// Adds a media whose file is in the project, and clips on a track of their own.
    fn add(&mut self, id: &str, clips: &[Value]) {
        let media = json!({ "op": "add_media", "media": {
            "id": id, "kind": "video", "name": id, "path": format!("{id}.mp4"),
            "probe": { "frames": 120, "fps": 30, "width": 320, "height": 180, "hasAudio": true },
        } });
        let mut ops = vec![media];
        let clips = clips
            .iter()
            .map(|clip| json!({ "op": "insert_item", "track": self.main_track(), "item": clip }));
        ops.extend(clips);
        self.edit(ops);
    }

    fn main_track(&self) -> String {
        let project = crate::support::read_project(&self.film);
        let tracks = project["tracks"].as_array().unwrap();
        let main = tracks.iter().find(|track| track["role"] == "main");
        main.unwrap()["id"].as_str().unwrap().to_owned()
    }

    fn edit(&mut self, ops: Vec<Value>) {
        self.client.ok("project.edit", json!({ "ops": ops }));
    }

    /// The events until one is as wanted, with it.
    fn follow(&mut self, is_wanted: impl Fn(&Value) -> bool) -> Vec<Value> {
        let mut seen = Vec::new();
        let started = Instant::now();
        loop {
            assert!(started.elapsed() < PATIENCE, "{seen:?}");
            let event = self.client.event(self.states);
            let is_last = is_wanted(&event);
            seen.push(event);
            if is_last {
                return seen;
            }
        }
    }

    fn follow_to(&mut self, phase: &str) -> Vec<Value> {
        self.follow(|states| states[0]["phase"] == phase)
    }

    fn copies(&self, kind: &str) -> Vec<String> {
        let entries = fs::read_dir(self.film.join(".cache").join(kind));
        let names = entries.into_iter().flatten();
        let mut names: Vec<_> = names
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }

    fn get(&self, path: &str) -> crate::support::Answer {
        authorised(self.server.listening.address(), path)
    }
}

fn draw(to: &Path, seconds: f64, codec: &[&str]) {
    let picture = format!("testsrc2=s=320x180:r=30:d={seconds}");
    let sound = format!("sine=f=440:d={seconds}");
    let drawn = Command::new("ffmpeg")
        .args("-v error -nostdin -y -threads 2 -filter_threads 2".split(' '))
        .args(["-f", "lavfi", "-i", &picture, "-f", "lavfi", "-i", &sound])
        .args(codec)
        .args(["-pix_fmt", "yuv420p", "-threads", "2", "-c:a", "aac"])
        .arg(to)
        .status();
    assert!(drawn.unwrap().success());
}

const HEVC: [&str; 8] = [
    "-c:v",
    "libx265",
    "-preset",
    "ultrafast",
    "-x265-params",
    "log-level=none:pools=2",
    "-tag:v",
    "hvc1",
];
const H264: [&str; 4] = ["-c:v", "libx264", "-preset", "ultrafast"];

fn backwards(id: &str, media: &str) -> Value {
    json!({ "id": id, "type": "clip", "media": media, "in": 0, "duration": 45,
        "reverse": true })
}

fn phases(seen: &[Value]) -> Vec<&str> {
    let mut phases: Vec<_> = seen
        .iter()
        .filter_map(|states| states[0]["phase"].as_str())
        .collect();
    phases.dedup();
    phases
}

#[test]
fn heavy_footage_gets_a_small_copy_that_goes_when_the_footage_changes() {
    let mut stage = Stage::new();
    let footage = stage.film.join("heavy.mp4");
    draw(&footage, 4.0, &HEVC);
    draw(&stage.film.join("light.mp4"), 1.0, &H264);
    stage.add("light", &[]);
    stage.add("heavy", &[]);
    let seen = stage.follow_to("done");
    assert_eq!(phases(&seen), ["queued", "running", "done"]);
    let key = uncut_media::file_key(&footage).unwrap();
    let done = json!([{ "mediaId": "heavy", "phase": "done", "key": key, "progress": 1.0 }]);
    assert_eq!(seen.last(), Some(&done));
    assert_eq!(stage.copies("proxies"), [format!("heavy--{key}.mp4")]);

    let served = stage.get("/media/proxy/heavy");
    let file = stage.film.join(format!(".cache/proxies/heavy--{key}.mp4"));
    assert_eq!(
        (served.status, &served.body),
        (200, &fs::read(&file).unwrap())
    );
    assert!(served.headers.contains("content-type: video/mp4"));
    let address = stage.server.listening.address();
    let part = ("Range", "bytes=0-9");
    let authorised = ("Authorization", &*format!("Bearer {TOKEN}"));
    let part = http(address, "/media/proxy/heavy", &[part, authorised]);
    assert_eq!((part.status, part.body.len()), (206, 10));
    assert_eq!(http(address, "/media/proxy/heavy", &[]).status, 401);
    for nothing in ["light", "none", "heavy/0-60", "heavy/vision/a.mp4"] {
        assert_eq!(stage.get(&format!("/media/proxy/{nothing}")).status, 404);
    }
    let footage_of_service = stage.server.service.footage();
    let heavy = "heavy".to_owned();
    assert_eq!(
        footage_of_service.proxy(&heavy),
        Some(MediaAddress::File(file))
    );

    draw(&footage, 2.0, &HEVC);
    assert_eq!(footage_of_service.proxy(&heavy), None);
    let seen = stage.follow_to("done");
    let new = uncut_media::file_key(&footage).unwrap();
    assert_ne!(new, key);
    assert_eq!(seen.last().unwrap()[0]["key"], new);
    assert_eq!(stage.copies("proxies"), [format!("heavy--{new}.mp4")]);
}

#[test]
fn a_reversed_clip_gets_a_copy_that_goes_with_the_clip() {
    let mut stage = Stage::new();
    draw(&stage.film.join("film.mp4"), 4.0, &H264);
    stage.add("film", &[backwards("one", "film")]);
    let seen = stage.follow_to("done");
    assert_eq!(phases(&seen), ["queued", "running", "done"]);
    let key = uncut_media::file_key(&stage.film.join("film.mp4")).unwrap();
    let part = json!({ "from": 60.0, "to": 120.0 });
    let done = json!([{ "mediaId": "film", "phase": "done", "key": key, "progress": 1.0,
        "reverse": part }]);
    assert_eq!(seen.last(), Some(&done));
    assert_eq!(
        stage.copies("reversed"),
        [format!("film--{key}--60-120.mp4")]
    );
    assert_eq!(stage.get("/media/proxy/film/60-120").status, 200);
    assert_eq!(stage.get("/media/proxy/film/0-60").status, 404);
    let part = ReversedRange {
        from: 60.0,
        to: 120.0,
    };
    let footage = stage.server.service.footage();
    assert!(footage.reversed(&"film".to_owned(), part).is_some());

    stage.edit(vec![json!({ "op": "delete_item", "item": "one" })]);
    assert_eq!(stage.follow(|states| states == &json!([])).len(), 1);
    assert_eq!(stage.copies("reversed"), [""; 0]);
}

#[test]
fn what_a_run_left_behind_goes_and_what_is_whole_is_used() {
    let mut stage = Stage::new();
    let footage = stage.film.join("heavy.mp4");
    draw(&footage, 1.0, &HEVC);
    let key = uncut_media::file_key(&footage).unwrap();
    let folder = stage.film.join(".cache/proxies");
    fs::create_dir_all(&folder).unwrap();
    let write = |name: &str| fs::write(folder.join(name), "half").unwrap();
    write("heavy--000000000000.mp4");
    write("gone--000000000000.mp4");
    write(&format!("heavy--{key}.mp4.part"));
    write(&format!(".heavy--{key}.mp4.tmp-99999999-0.mp4"));
    write(&format!("heavy--{key}.mp4"));
    stage.add("heavy", &[]);
    let seen = stage.follow_to("done");
    let done = json!([{ "mediaId": "heavy", "phase": "done", "key": key }]);
    assert_eq!(seen, [done]);
    let kept = [
        "gone--000000000000.mp4".to_owned(),
        format!("heavy--{key}.mp4"),
    ];
    assert_eq!(stage.copies("proxies"), kept);
}

#[test]
fn a_copy_that_cant_be_made_says_why() {
    let mut stage = Stage::new();
    let footage = stage.film.join("film.mp4");
    draw(&footage, 4.0, &H264);
    let whole = fs::read(&footage).unwrap();
    fs::write(&footage, &whole[..whole.len() / 20]).unwrap();
    stage.add("film", &[backwards("one", "film")]);
    let failed = stage.follow_to("failed").pop().unwrap();
    let why = failed[0]["error"].as_str().unwrap();
    let expected = "The clip couldn't be reversed: ffmpeg stopped before it was done.";
    assert_eq!(why, expected);
    assert_eq!(stage.copies("reversed"), [""; 0]);
}

#[test]
fn copies_wait_for_exports_and_playback_and_exports_make_what_they_need() {
    let mut stage = Stage::new();
    draw(&stage.film.join("film.mp4"), 4.0, &H264);
    stage.server.service.hold_analyses(true);
    stage.add("film", &[backwards("one", "film")]);
    let queued = stage.follow_to("queued").pop().unwrap();
    assert_eq!(queued[0].get("waiting"), None);
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(stage.client.event_count(stage.states), 0);

    let jobs = stage.client.request("export.jobs", json!({}));
    let output = stage.server.work().join("film.mp4");
    let asked = json!({ "output": output, "quality": "draft", "loudness": "off" });
    stage.client.ok("export.start", asked);
    let waiting = stage.follow(|states| states[0].get("waiting").is_some());
    assert_eq!(waiting.last().unwrap()[0]["phase"], "queued");
    let done = stage
        .client
        .event_where(jobs, |jobs| jobs[0].get("finishedAt").is_some());
    let end = (&done[0]["phase"], done[0].get("warnings"));
    assert_eq!(end, (&json!("done"), None), "{done}");
    assert_eq!(stage.copies("reversed").len(), 1);

    stage.server.service.hold_analyses(false);
    let seen = stage.follow_to("done");
    assert!(seen.len() <= 4, "{seen:?}");
}

#[test]
fn closing_the_project_stops_its_copies() {
    let mut stage = Stage::new();
    draw(&stage.film.join("heavy.mp4"), 60.0, &HEVC);
    stage.add("heavy", &[]);
    stage.follow_to("running");
    let folder = stage.film.join(".cache/proxies");
    let parent = stage.server.work().display().to_string();
    let new = json!({ "parentDir": parent, "name": "Other" });
    stage.client.ok("project.create", new);
    stage.follow(|states| states == &json!([]));
    let started = Instant::now();
    while fs::read_dir(&folder).unwrap().count() > 0 {
        assert!(started.elapsed() < Duration::from_secs(5));
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// It ends with the test, also when that fails.
struct Program(Child);

impl Program {
    fn kill(&mut self) {
        self.0.kill().unwrap();
        self.0.wait().unwrap();
    }
}

impl Drop for Program {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// A server in a process of its own, with its token.
fn start_program(folder: &Path) -> (Program, Connection) {
    let process = Command::new(env!("CARGO_BIN_EXE_uncut-server"))
        .env("UNCUT_SHELL_ENV", "off")
        .env("UNCUT_TOKEN", TOKEN)
        .arg("--data-dir")
        .arg(folder.join("data"))
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut program = Program(process);
    let mut line = String::new();
    let output = program.0.stdout.as_mut().unwrap();
    BufReader::new(output).read_line(&mut line).unwrap();
    let ready: Value = serde_json::from_str(&line).unwrap();
    let port = ready["port"].as_u64().unwrap().try_into().unwrap();
    let client = Connection::to(SocketAddr::from(([127, 0, 0, 1], port)), TOKEN);
    (program, client)
}

fn frames_in(video: &Path) -> String {
    let counted = Command::new("ffprobe")
        .args("-v error -threads 2 -select_streams v:0 -count_packets".split(' '))
        .args(["-show_entries", "stream=nb_read_packets", "-of", "csv=p=0"])
        .arg(video)
        .output()
        .unwrap();
    String::from_utf8(counted.stdout).unwrap().trim().to_owned()
}

fn names_in(folder: &Path) -> Vec<String> {
    let entries = fs::read_dir(folder).into_iter().flatten();
    let name = |entry: std::io::Result<fs::DirEntry>| entry.unwrap().file_name().into_string();
    entries.map(|entry| name(entry).unwrap()).collect()
}

fn wait_until(what: &str, is_so: impl Fn() -> bool) {
    let started = Instant::now();
    while !is_so() {
        assert!(started.elapsed() < Duration::from_secs(5), "never {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Whether a program was started with a path in this folder.
fn is_running_with(folder: &Path) -> bool {
    let found = Command::new("pgrep").arg("-f").arg(folder).output();
    found.unwrap().status.success()
}

#[test]
fn a_server_that_is_killed_while_it_makes_a_copy_leaves_nothing_that_is_used() {
    let folder = tempfile::tempdir().unwrap();
    let work = folder.path().canonicalize().unwrap();
    let film = work.join("Film.uncut");
    let heavy = work.join("heavy.mp4");
    draw(&heavy, 60.0, &HEVC);
    let (mut first, mut client) = start_program(&work);
    client.ok(
        "project.create",
        json!({ "parentDir": work, "name": "Film" }),
    );
    let media = json!({ "id": "heavy", "kind": "video", "name": "heavy", "path": heavy });
    let add = json!({ "ops": [{ "op": "add_media", "media": media }] });
    client.ok("project.edit", add);
    let states = client.request("media.proxies", json!({}));
    client.event_where(states, |states| {
        states[0]["progress"].as_f64() > Some(0.0) && states[0]["phase"] == "running"
    });
    let copies = film.join(".cache/proxies");
    wait_until("begun", || !names_in(&copies).is_empty());
    first.kill();
    let left = names_in(&copies);
    assert!(!left.is_empty());
    let is_unfinished = |name: &String| name.starts_with(".heavy--") && name.contains(".tmp-");
    assert!(left.iter().all(is_unfinished), "{left:?}");
    if cfg!(target_os = "macos") {
        wait_until("without a worker", || !is_running_with(&copies));
    }

    let (_second, mut client) = start_program(&work);
    client.ok("project.open", json!({ "dir": film }));
    let states = client.request("media.proxies", json!({}));
    let done = client.event_where(states, |states| states[0]["phase"] == "done");
    let name = format!("heavy--{}.mp4", done[0]["key"].as_str().unwrap());
    assert_eq!(names_in(&copies), std::slice::from_ref(&name));
    assert_eq!(frames_in(&copies.join(name)), frames_in(&heavy));
}
