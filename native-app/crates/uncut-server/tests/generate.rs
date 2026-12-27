//! The Generate tab over the connection: keys, jobs, and what they leave in the project. The
//! services are a server on this computer.

mod support;

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use serde_json::{Value, json};
use support::web::{Asked, Said, Web};
use support::{Connection, Server};

const KEY: &str = "sk-test-not-real-0123456789";
/// What the fake Claude draws.
const ANSWER: &str = "answer.txt";
const SUN: &str = "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 320 180\"><circle cx=\"160\" cy=\"90\" r=\"40\" fill=\"#f5a524\"/></svg>";
const PICTURE: &[u8] = include_bytes!("support/pixel.png");
const SLOW: &str = "models/veo/operations/slow";
const FAST: &str = "models/veo/operations/fast";

struct Bench {
    web: Web,
    server: Server,
    client: Connection,
    jobs: u64,
    projects: u64,
}

impl Bench {
    fn new(answer: impl Fn(&Asked, &str) -> Said + Send + Sync + 'static) -> Self {
        let web = Web::new(answer);
        let server = Server::start_with(|folder, mut options| {
            let claude = Path::new(env!("CARGO_MANIFEST_DIR"));
            let claude = claude.join("../../../test/helpers/fake-claude.ts");
            options.agent_variables.set("UNCUT_CLAUDE", claude);
            options
                .agent_variables
                .set("FAKE_PLAN", folder.join("plan.json"));
            options
                .agent_variables
                .set("FAKE_PROMPT_LOG", folder.join("prompts.jsonl"));
            options.agent_variables.set("OPENAI_API_KEY", KEY);
            options.agent_variables.set("FAKE_SVG", folder.join(ANSWER));
            options.service_addresses = web.addresses();
            options
        });
        fs::write(server.folder.path().join("plan.json"), "[]").unwrap();
        fs::write(server.folder.path().join(ANSWER), SUN).unwrap();
        let mut client = server.connect();
        let projects = client.request("project.subscribe", json!({}));
        let jobs = client.request("generate.jobs", json!({}));
        Self {
            web,
            server,
            client,
            jobs,
            projects,
        }
    }

    fn with_film(answer: impl Fn(&Asked, &str) -> Said + Send + Sync + 'static) -> Self {
        let mut bench = Self::new(answer);
        bench.server.film(&mut bench.client);
        bench
    }

    fn film(&self) -> PathBuf {
        self.server.work().join("Film.uncut")
    }

    fn set_key(&mut self, provider: &str) -> Value {
        let key = json!({ "provider": provider, "key": format!(" {KEY} ") });
        self.client.ok("keys.set", key)
    }

    fn start(&mut self, asked: Value) -> String {
        let started = self.client.ok("generate.start", asked);
        started["jobId"].as_str().unwrap().to_string()
    }

    fn job_where(&mut self, id: &str, is_wanted: impl Fn(&Value) -> bool) -> Value {
        let find = |jobs: &Value| {
            let mut jobs = jobs.as_array()?.iter();
            jobs.find(|job| job["id"] == id && is_wanted(job)).cloned()
        };
        let jobs = self
            .client
            .event_where(self.jobs, |jobs| find(jobs).is_some());
        find(&jobs).unwrap()
    }

    fn finished(&mut self, id: &str) -> Value {
        self.job_where(id, |job| job["phase"] != "running")
    }

    fn done(&mut self, asked: Value) -> Value {
        let id = self.start(asked);
        let job = self.finished(&id);
        assert_eq!(job["phase"], "done", "{job}");
        job
    }

    fn project_with(&mut self, media: &Value) -> Value {
        let has = |snapshot: &Value| media_in(snapshot).any(|one| one["id"] == *media);
        self.client.event_where(self.projects, has)
    }

    fn generated(&self) -> Vec<String> {
        let files = fs::read_dir(self.film().join("media/generated"));
        let files = files.into_iter().flatten();
        files
            .map(|file| file.unwrap().file_name().into_string().unwrap())
            .collect()
    }
}

fn media_in(snapshot: &Value) -> impl Iterator<Item = &Value> {
    snapshot["project"]["media"]
        .as_array()
        .into_iter()
        .flatten()
}

fn video() -> Vec<u8> {
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("veo.mp4");
    let made = Command::new("ffmpeg")
        .args(["-v", "error", "-threads", "2", "-f", "lavfi", "-i"])
        .args([
            "testsrc=size=320x180:rate=30:duration=1",
            "-pix_fmt",
            "yuv420p",
        ])
        .arg(&file)
        .status();
    assert!(made.unwrap().success());
    fs::read(file).unwrap()
}

fn openai(asked: &Asked, _: &str) -> Said {
    if asked.body.contains("broken") {
        return Said::json(
            500,
            &json!({ "error": { "message": format!("melted {KEY}") } }),
        );
    }
    Said::json(
        200,
        &json!({
            "data": [{ "b64_json": STANDARD.encode(PICTURE) }],
            "usage": { "input_tokens": 10, "output_tokens": 1584 },
        }),
    )
}

fn picture(prompt: &str) -> Value {
    json!({ "generator": "generate.gpt-image", "prompt": prompt, "size": "1024x1024" })
}

#[test]
fn a_generator_without_its_key_says_which_one() {
    let mut bench = Bench::new(openai);
    let client = &mut bench.client;
    let listed = client.ok("generate.list", json!({}));
    let listed: Vec<_> = listed.as_array().unwrap()[..4]
        .iter()
        .map(|one| {
            (
                one["id"].as_str().unwrap(),
                &one["ready"],
                one["needs"].as_str(),
            )
        })
        .collect();
    assert_eq!(
        listed,
        [
            ("generate.svg", &json!(true), None),
            (
                "generate.gpt-image",
                &json!(false),
                Some("Needs your OpenAI key")
            ),
            ("generate.veo", &json!(false), Some("Needs your Google key")),
            (
                "generate.sound",
                &json!(false),
                Some("Needs your ElevenLabs key")
            ),
        ]
    );
    let keys = client.ok("keys.list", json!({}));
    let keys: Vec<_> = keys
        .as_array()
        .unwrap()
        .iter()
        .map(|key| {
            (
                key["provider"].as_str().unwrap(),
                &key["set"],
                key["storage"].as_str().unwrap(),
            )
        })
        .collect();
    let off = json!(false);
    assert_eq!(
        keys,
        ["openai", "google", "elevenlabs", "freesound"].map(|one| (one, &off, "memory"))
    );
    let refusal = client.error(
        "generate.start",
        json!({ "generator": "generate.svg", "prompt": "x" }),
    );
    assert_eq!(refusal["reason"], "no-project");
    bench.server.film(&mut bench.client);
    let client = &mut bench.client;
    let refusal = client.error("generate.start", picture("a phone"));
    assert_eq!(
        refusal,
        json!({
            "_tag": "GenerateError",
            "reason": "needs-key",
            "message": "Needs your OpenAI key. Add it in Settings › Keys.",
        })
    );
    for (asked, reason) in [
        (
            json!({ "generator": "generate.nope", "prompt": "x" }),
            "unknown-generator",
        ),
        (
            json!({ "generator": "generate.svg", "prompt": "   " }),
            "bad-request",
        ),
    ] {
        assert_eq!(client.error("generate.start", asked)["reason"], reason);
    }
    let spaced = client.error(
        "keys.set",
        json!({ "provider": "openai", "key": "has spaces" }),
    );
    assert_eq!(spaced["reason"], "bad-request");
    assert!(bench.web.asked().is_empty());
}

#[test]
fn a_picture_lands_in_media_and_undo_leaves_its_file() {
    let mut bench = Bench::with_film(openai);
    let keys = bench.set_key("openai").to_string();
    assert!(
        keys.contains(r#""set":true"#) && !keys.contains(KEY),
        "{keys}"
    );
    let job = bench.done(picture("A phone on a desk, soft light"));
    assert_eq!(job["estimate"], 0.048);
    let snapshot = bench.project_with(&job["mediaId"]);
    let media = media_in(&snapshot).next().unwrap();
    let path = media["path"].as_str().unwrap();
    assert!(
        path.starts_with("media/generated/a-phone-on-a-desk "),
        "{path}"
    );
    assert!(path.ends_with(".png"));
    assert_eq!(media["kind"], "image");
    assert_eq!(media["name"], job["name"]);
    assert_eq!(
        media["source"],
        json!({
            "module": "generate.gpt-image",
            "prompt": "A phone on a desk, soft light",
            "model": "gpt-image-2",
            "kind": "image",
            "size": "1024x1024",
        })
    );
    let asked = bench.web.asked();
    assert_eq!(asked[0].headers["authorization"], format!("Bearer {KEY}"));
    let undone = bench.client.ok("project.undo", json!({}));
    assert_eq!(media_in(&undone).count(), 0);
    assert!(bench.film().join(path).exists());
    let removed = bench
        .client
        .ok("keys.remove", json!({ "provider": "openai" }));
    assert_eq!(removed[0]["set"], false);
}

#[test]
fn jobs_with_one_name_at_once_get_two_files() {
    let mut bench = Bench::with_film(openai);
    bench.set_key("openai");
    let twin = json!({ "generator": "generate.gpt-image", "prompt": "a twin", "name": "twin" });
    let (one, two) = (bench.start(twin.clone()), bench.start(twin));
    let both_done = |jobs: &Value| {
        let jobs = jobs.as_array().unwrap();
        [&one, &two].iter().all(|id| {
            jobs.iter()
                .any(|job| job["id"] == ***id && job["phase"] == "done")
        })
    };
    bench.client.event_where(bench.jobs, both_done);
    let mut files = bench.generated();
    files.sort();
    assert_eq!(files, ["twin 2.png", "twin.png"]);
}

#[test]
fn a_failure_is_told_without_the_key_and_leaves_no_file() {
    let mut bench = Bench::with_film(openai);
    bench.set_key("openai");
    let id = bench.start(picture("a broken picture"));
    let job = bench.finished(&id);
    assert_eq!(job["phase"], "failed");
    assert_eq!(
        job["error"],
        "OpenAI refused the request (500): melted [key]."
    );
    assert_eq!(bench.generated(), Vec::<String>::new());
}

fn veo(clip: Vec<u8>) -> impl Fn(&Asked, &str) -> Said {
    move |asked, here| {
        if asked.path.ends_with(":predictLongRunning") {
            let name = if asked.body.contains("slow") {
                SLOW
            } else {
                FAST
            };
            return Said::json(200, &json!({ "name": name }));
        }
        if asked.path.ends_with(SLOW) {
            return Said::json(200, &json!({ "done": false }));
        }
        if asked.path.ends_with(FAST) {
            let video = json!({ "video": { "uri": format!("{here}/files/veo.mp4") } });
            let response = json!({ "generateVideoResponse": { "generatedSamples": [video] } });
            return Said::json(200, &json!({ "done": true, "response": response }));
        }
        Said {
            status: 200,
            kind: "video/mp4",
            body: clip.clone(),
        }
    }
}

#[test]
fn a_video_is_made_and_a_cancelled_one_leaves_nothing() {
    let mut bench = Bench::with_film(veo(video()));
    bench.set_key("google");
    let job = bench
        .done(json!({ "generator": "generate.veo", "prompt": "a lake at dawn", "seconds": 4 }));
    assert_eq!(job["estimate"], 1.6);
    let snapshot = bench.project_with(&job["mediaId"]);
    let media = media_in(&snapshot).next().unwrap();
    assert_eq!(
        (&media["kind"], &media["source"]["seconds"]),
        (&json!("video"), &json!(4))
    );
    let files = bench.generated();
    let slow =
        bench.start(json!({ "generator": "generate.veo", "prompt": "a slow lake", "seconds": 4 }));
    let is_waiting = |job: &Value| {
        let status = job["status"].as_str().unwrap_or_default();
        status.starts_with("Veo is making the video…")
    };
    bench.job_where(&slow, is_waiting);
    bench.client.ok("generate.cancel", json!({ "jobId": slow }));
    assert_eq!(bench.finished(&slow)["phase"], "cancelled");
    assert_eq!(bench.generated(), files);
}

#[test]
fn a_video_can_go_on_the_timeline_at_a_frame() {
    let mut bench = Bench::with_film(veo(video()));
    bench.set_key("google");
    let asked =
        json!({ "generator": "generate.veo", "prompt": "a lake", "seconds": 4, "placeAt": 45.7 });
    let job = bench.done(asked);
    assert_eq!(job["placed"], true);
    assert_eq!(job["placeAt"].as_f64(), Some(45.0));
    let snapshot = bench.project_with(&job["mediaId"]);
    let tracks = snapshot["project"]["tracks"].as_array().unwrap().iter();
    let mut items = tracks.flat_map(|track| track["items"].as_array().unwrap());
    let item = items.find(|item| item["media"] == job["mediaId"]).unwrap();
    assert_eq!(item["start"].as_f64(), Some(45.0), "{item}");
    let undone = bench.client.ok("project.undo", json!({}));
    assert_eq!(media_in(&undone).count(), 0, "one step");
}

#[test]
fn a_drawing_comes_from_claude_code_without_tools_or_keys() {
    let mut bench = Bench::with_film(openai);
    let asked = json!({ "generator": "generate.svg", "prompt": "A yellow sun on navy", "kind": "image", "size": "canvas" });
    let job = bench.done(asked);
    let snapshot = bench.project_with(&job["mediaId"]);
    let media = media_in(&snapshot).next().unwrap();
    assert_eq!(
        media["source"],
        json!({
            "module": "generate.svg", "prompt": "A yellow sun on navy", "model": "claude", "kind": "image", "size": "canvas",
        })
    );
    let log = fs::read_to_string(bench.server.folder.path().join("prompts.jsonl")).unwrap();
    assert!(!log.contains(KEY));
    let mut asked = log
        .lines()
        .map(|line| serde_json::from_str::<Value>(line).unwrap());
    let asked = asked.find(|asked| asked["oneshot"] == true).unwrap();
    assert_eq!(asked["tools"], "");
    let arguments = asked["args"].as_array().unwrap();
    assert!(arguments.contains(&json!("--strict-mcp-config")));
    assert!(!arguments.contains(&json!("--mcp-config")));
    let prompt = asked["prompt"].as_str().unwrap();
    assert!(
        prompt.ends_with("What to draw: A yellow sun on navy"),
        "{prompt}"
    );
    let names = asked["env"].as_array().unwrap();
    assert!(!names.contains(&json!("OPENAI_API_KEY")), "{names:?}");
    let film = bench.film().display().to_string();
    assert!(!asked["cwd"].as_str().unwrap().starts_with(&film));
}

const CIRCLE: &str = "import { rect, ellipse } from \"uncut\";
export default (t, { width, height, duration }) => [
  rect({ w: width, h: height, fill: \"#0b1d3a\" }),
  ellipse({ x: (width * t) / duration, y: height / 2, w: 40, h: 40, fill: \"#f5a524\" }),
];";

#[test]
fn an_animation_is_a_script_of_claudes_drawn_into_a_video() {
    let mut bench = Bench::with_film(openai);
    let answer = bench.server.folder.path().join(ANSWER);
    fs::write(&answer, "export default () => [nothing()];").unwrap();
    let asked = json!({
        "generator": "generate.svg", "prompt": "A sun that crosses the sky", "kind": "video",
        "size": "320x180", "seconds": 3,
    });
    let id = bench.start(asked.clone());
    let failed = bench.finished(&id);
    assert_eq!(failed["phase"], "failed");
    let why = failed["error"].as_str().unwrap();
    assert!(why.contains("nothing is not defined"), "{why}");
    let log = fs::read_to_string(bench.server.folder.path().join("prompts.jsonl")).unwrap();
    assert!(log.contains("This script can't be drawn"), "it asks again");
    assert_eq!(bench.generated(), Vec::<String>::new());
    fs::write(&answer, CIRCLE).unwrap();
    let job = bench.done(asked);
    let snapshot = bench.project_with(&job["mediaId"]);
    let media = media_in(&snapshot).next().unwrap();
    assert_eq!(media["kind"], "video");
    let probe = &media["probe"];
    let told = ["width", "height", "frames"].map(|field| probe[field].as_f64().unwrap());
    assert_eq!(told, [320.0, 180.0, 90.0], "{probe}");
    assert_eq!(probe["hasAudio"], false, "a silent track");
}

#[test]
fn no_key_is_written_anywhere() {
    let mut bench = Bench::with_film(openai);
    for provider in ["openai", "google", "elevenlabs", "freesound"] {
        bench.set_key(provider);
    }
    bench.done(picture("a phone"));
    let folder = bench.server.work();
    assert_eq!(files_with(&folder, KEY.as_bytes()), Vec::<PathBuf>::new());
}

fn files_with(folder: &Path, text: &[u8]) -> Vec<PathBuf> {
    let mut found = Vec::new();
    for entry in fs::read_dir(folder).unwrap().flatten() {
        let (path, kind) = (entry.path(), entry.file_type().unwrap());
        if kind.is_dir() {
            found.extend(files_with(&path, text));
        } else if kind.is_file() {
            let bytes = fs::read(&path).unwrap();
            let has = bytes.windows(text.len()).any(|part| part == text);
            found.extend(has.then_some(path));
        }
    }
    found
}
