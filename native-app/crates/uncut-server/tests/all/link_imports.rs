//! Imports from a link over the connection. yt-dlp is a fake program, and nothing goes out.

use std::fs::{self, Permissions};
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::thread::sleep;
use std::time::{Duration, Instant};

use crate::support::projects::{clip, media_of};
use crate::support::sounds::tone;
use crate::support::{Connection, Server, read_project};
use serde_json::{Value, json};
use tempfile::TempDir;

const PLUGIN: &str = "uncut.link-import";
const LINK: &str = "https://example.com/v";
const SLOW_LINK: &str = "https://example.com/slow";
const TITLE: &str = "Sunset: over/the sea";

struct Bench {
    server: Server,
    client: Connection,
    jobs: u64,
    fake: TempDir,
}

impl Bench {
    /// Without a project, and with the plugin as it comes: off.
    fn bare(variables: &[(&str, &str)]) -> Self {
        let fake = tempfile::tempdir().unwrap();
        clip(&fake.path().join("video.mp4"), "red");
        tone(fake.path(), "audio.m4a");
        let server = Server::start_with(|_, mut options| {
            let in_fake = |name: &str| fake.path().join(name).display().to_string();
            let mut given = vec![
                ("FAKE_YTDLP_VIDEO", in_fake("video.mp4")),
                ("FAKE_YTDLP_AUDIO", in_fake("audio.m4a")),
                ("FAKE_YTDLP_LOG", in_fake("log")),
                ("FAKE_YTDLP_PID_FILE", in_fake("pid")),
                ("FAKE_YTDLP_TITLE", TITLE.to_owned()),
            ];
            let more = variables.iter();
            given.extend(more.map(|(name, value)| (*name, value.to_string())));
            let programs = fake_yt_dlp(fake.path(), &given);
            let path = std::env::var("PATH").unwrap();
            let path = format!("{}:{path}", programs.display());
            options.agent_variables.set("PATH", path);
            options
        });
        let mut client = server.connect();
        let jobs = client.request("link.jobs", json!({}));
        Self {
            server,
            client,
            jobs,
            fake,
        }
    }

    fn new(variables: &[(&str, &str)]) -> Self {
        let mut bench = Self::bare(variables);
        bench.enable();
        bench.allow();
        bench.server.film(&mut bench.client);
        bench
    }

    fn enable(&mut self) {
        self.client.ok("plugins.enable", json!({ "id": PLUGIN }));
    }

    fn allow(&mut self) {
        let listed = self.client.ok("plugins.list", json!({}));
        let mut plugins = listed.as_array().unwrap().iter();
        let row = plugins.find(|plugin| plugin["id"] == PLUGIN).unwrap();
        let shown = json!({
            "id": PLUGIN,
            "dir": row["dir"],
            "capabilities": row["capabilities"],
            "fingerprint": row["fingerprint"],
        });
        self.client.ok("plugins.approve", shown);
    }

    fn start(&mut self, asked: Value) -> String {
        let started = self.client.ok("link.start", asked);
        started["jobId"].as_str().unwrap().to_owned()
    }

    fn refusal(&mut self, link: &str) -> String {
        let error = self.client.error("link.start", video(link));
        let words = ["reason", "message"].map(|part| error[part].as_str().unwrap());
        words.join(": ")
    }

    fn job_where(&mut self, id: &str, is_wanted: impl Fn(&Value) -> bool) -> Value {
        let find = |jobs: &Value| {
            let mut jobs = jobs.as_array().unwrap().iter();
            jobs.find(|job| job["id"] == id && is_wanted(job)).cloned()
        };
        let is_there = |jobs: &Value| find(jobs).is_some();
        find(&self.client.event_where(self.jobs, is_there)).unwrap()
    }

    fn end_of(&mut self, id: &str) -> Value {
        let ends = ["done", "failed", "cancelled"];
        self.job_where(id, |job| ends.contains(&job["phase"].as_str().unwrap()))
    }

    fn film(&self) -> PathBuf {
        self.server.work().join("Film.uncut")
    }

    fn files(&self) -> Vec<String> {
        files_of(&self.film().join("media/links"))
    }

    /// The process that yt-dlp started, as the real one starts ffmpeg.
    fn child(&self) -> String {
        let file = self.fake.path().join("pid");
        let read = || fs::read_to_string(&file).unwrap_or_default();
        until(|| !read().is_empty());
        read()
    }
}

/// The folder of a "yt-dlp" that is the stand-in of the TypeScript app's tests. What it is told is in
/// its script, since plugins get no variables of others.
fn fake_yt_dlp(folder: &Path, variables: &[(&str, String)]) -> PathBuf {
    let programs = folder.join("bin");
    fs::create_dir(&programs).unwrap();
    let native = Path::new(env!("CARGO_MANIFEST_DIR"));
    let stand_in = native.join("../../../test/helpers/fake-yt-dlp.ts");
    let variables = variables.iter();
    let variables: String = variables
        .map(|(name, value)| format!("export {name}='{value}'\n"))
        .collect();
    let script = format!(
        "#!/bin/sh\n{variables}exec node \"{}\" \"$@\"\n",
        stand_in.display()
    );
    let program = programs.join("yt-dlp");
    fs::write(&program, script).unwrap();
    fs::set_permissions(&program, Permissions::from_mode(0o755)).unwrap();
    programs
}

fn files_of(folder: &Path) -> Vec<String> {
    let files = fs::read_dir(folder).into_iter().flatten().flatten();
    let names = files.map(|file| file.file_name().to_string_lossy().into_owned());
    let mut names: Vec<_> = names.collect();
    names.sort();
    names
}

fn until(is_so: impl Fn() -> bool) {
    let start = Instant::now();
    while !is_so() {
        assert!(start.elapsed() < Duration::from_secs(15), "it never came");
        sleep(Duration::from_millis(25));
    }
}

fn is_running(process: &str) -> bool {
    let asked = Command::new("kill").args(["-0", process]).output();
    asked.unwrap().status.success()
}

fn kill(process: &str) {
    let killed = Command::new("kill").args(["-KILL", process]).status();
    assert!(killed.unwrap().success());
}

fn parent_of(process: &str) -> String {
    let asked = Command::new("ps")
        .args(["-o", "ppid=", "-p", process])
        .output();
    let said = asked.unwrap().stdout;
    String::from_utf8(said).unwrap().trim().to_owned()
}

fn video(link: &str) -> Value {
    json!({ "url": link, "kind": "video" })
}

#[test]
fn a_link_needs_a_project_the_plugin_and_yt_dlp() {
    let mut bench = Bench::bare(&[]);
    let missing = bench.client.ok("link.check", json!({}));
    assert_eq!(missing["found"], false);
    assert!(missing["problem"].is_string(), "{missing}");
    assert!(bench.refusal(LINK).starts_with("no-project: "));
    bench.server.film(&mut bench.client);
    assert!(bench.refusal(LINK).starts_with("no-plugin: "));
    bench.enable();
    assert!(bench.refusal(LINK).contains("llow it in Settings"));
    bench.allow();
    let program = bench.fake.path().join("bin/yt-dlp");
    let found = json!({ "found": true, "path": program, "version": "2026.07.04" });
    assert_eq!(bench.client.ok("link.check", json!({})), found);
    for link in [
        "",
        "example.com/v",
        "file:///etc/passwd",
        "--exec=rm",
        "https://me:pw@example.com/v",
    ] {
        let refusal = bench.refusal(link);
        assert!(refusal.starts_with("bad-url: "), "{link}: {refusal}");
    }
    assert!(
        !bench.fake.path().join("log").exists(),
        "nothing was downloaded"
    );
}

#[test]
fn a_link_becomes_a_media_named_after_its_title() {
    let mut bench = Bench::new(&[("FAKE_YTDLP_SLEEP_MS", "300")]);
    let id = bench.start(video(LINK));
    let running = bench.job_where(&id, |job| job["progress"].as_f64() > Some(0.0));
    assert_eq!(running["phase"], "running");
    let done = bench.end_of(&id);
    assert_eq!(done["phase"], "done", "{done}");
    assert_eq!(done["title"], TITLE);
    assert_eq!(done["quality"], "1080");
    let media = media_of(&bench.film()).remove(0);
    assert_eq!(
        (&media["id"], &media["name"]),
        (&done["mediaId"], &json!(TITLE))
    );
    assert_eq!(media["path"], "media/links/Sunset over the sea.mp4");
    let source = json!({
        "module": "import.link",
        "url": LINK,
        "title": TITLE,
        "kind": "video",
        "quality": "1080",
        "tool": "yt-dlp",
    });
    assert_eq!(media["source"], source);

    let log = fs::read_to_string(bench.fake.path().join("log")).unwrap();
    let run: Value = serde_json::from_str(log.lines().next().unwrap()).unwrap();
    let arguments = run["argv"].as_array().unwrap();
    assert!(arguments.contains(&json!("--ignore-config")));
    assert_eq!(arguments[arguments.len() - 2..], [json!("--"), json!(LINK)]);
    assert_eq!(run["uncutEnv"], 0);
}

#[test]
fn a_sound_dropped_on_the_timeline_is_there() {
    let mut bench = Bench::new(&[]);
    let asked = json!({ "url": LINK, "kind": "audio", "drop": { "frame": 12.4 } });
    let id = bench.start(asked);
    let done = bench.end_of(&id);
    assert_eq!(done["phase"], "done", "{done}");
    let project = read_project(&bench.film());
    let media = &project["media"][0];
    assert_eq!(
        (&media["kind"], &media["path"]),
        (
            &json!("audio"),
            &json!("media/links/Sunset over the sea.m4a")
        )
    );
    assert_eq!(media["source"].get("quality"), None);
    let tracks = project["tracks"].as_array().unwrap().iter();
    let mut items = tracks.flat_map(|track| track["items"].as_array().unwrap());
    let item = items.next().expect("the sound is on the timeline");
    assert_eq!((&item["media"], &item["start"]), (&media["id"], &json!(12)));
}

#[test]
fn cancel_ends_the_whole_download_and_leaves_no_file() {
    let mut bench = Bench::new(&[("FAKE_YTDLP_TEMP_ON_TERM", "1")]);
    let id = bench.start(video(SLOW_LINK));
    let child = bench.child();
    until(|| bench.files().iter().any(|file| file.ends_with(".part")));
    bench.client.ok("link.cancel", json!({ "jobId": id }));
    let ended = bench.end_of(&id);
    assert_eq!(
        (&ended["phase"], ended.get("error")),
        (&json!("cancelled"), None)
    );
    until(|| !is_running(&child));
    until(|| bench.files().is_empty());
    sleep(Duration::from_millis(500));
    assert_eq!(bench.files(), Vec::<String>::new());
    assert!(media_of(&bench.film()).is_empty());
}

#[test]
fn a_plugin_that_dies_leaves_no_file() {
    let mut bench = Bench::new(&[]);
    let id = bench.start(video(SLOW_LINK));
    let child = bench.child();
    until(|| bench.files().iter().any(|file| file.ends_with(".part")));
    let yt_dlp = parent_of(&child);
    kill(&parent_of(&yt_dlp));
    let ended = bench.end_of(&id);
    let files = bench.files();
    kill(&yt_dlp);
    kill(&child);
    assert_eq!(ended["phase"], "failed");
    assert_eq!(files, Vec::<String>::new());
}

#[test]
fn quitting_ends_a_download_and_leaves_no_file() {
    let mut bench = Bench::new(&[]);
    bench.start(video(SLOW_LINK));
    let child = bench.child();
    until(|| !bench.files().is_empty());
    let links = bench.film().join("media/links");
    let Server {
        folder,
        listening,
        service,
    } = bench.server;
    drop((listening, service));
    until(|| !is_running(&child));
    assert_eq!(files_of(&links), Vec::<String>::new());
    drop(folder);
}

#[test]
fn what_yt_dlp_cant_do_is_said_in_words() {
    let mut bench = Bench::new(&[]);
    let id = bench.start(video("https://example.com/unsupported"));
    let failed = bench.end_of(&id);
    assert_eq!(failed["phase"], "failed");
    assert!(
        failed["error"]
            .as_str()
            .is_some_and(|problem| !problem.contains("ERROR:"))
    );
    assert_eq!(bench.files(), Vec::<String>::new());
}

#[test]
fn a_download_that_is_no_media_is_removed() {
    let mut bench = Bench::new(&[]);
    fs::write(bench.fake.path().join("video.mp4"), "no video").unwrap();
    let id = bench.start(video(LINK));
    let failed = bench.end_of(&id);
    assert_eq!(failed["phase"], "failed", "{failed}");
    assert_eq!(bench.files(), Vec::<String>::new());
    assert!(media_of(&bench.film()).is_empty());
}

#[test]
fn a_download_never_lands_outside_the_project() {
    let mut bench = Bench::new(&[]);
    let away = tempfile::tempdir().unwrap();
    fs::create_dir_all(bench.film().join("media")).unwrap();
    symlink(away.path(), bench.film().join("media/links")).unwrap();
    let id = bench.start(video(LINK));
    let failed = bench.end_of(&id);
    assert_eq!(failed["phase"], "failed", "{failed}");
    assert_eq!(files_of(away.path()), Vec::<String>::new());
}
