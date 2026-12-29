//! Takes on their way into the project, and devices through a stand-in for Argent.

mod support;

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::thread::sleep;
use std::time::Duration;

use serde_json::{Value, json};
use support::talk::{Talk, call, helpers};
use support::{Connection, Server, read_project};
use uncut_server::Options;
use uncut_store::Recents;

const PHONE: &str = "SIM-IPHONE-16";
const ARGENT: &str = "argent.capture";

fn ffmpeg(arguments: &[&str], file: &Path) {
    let made = Command::new("ffmpeg")
        .args(["-v", "error", "-threads", "2", "-f", "lavfi"])
        .args(arguments)
        .args(["-threads", "2", "-filter_threads", "2"])
        .arg(file)
        .status()
        .unwrap();
    assert!(made.success());
}

fn picture(folder: &Path, name: &str, size: &str, seconds: f64) -> String {
    let file = folder.join(name);
    let source = format!("testsrc=size={size}:rate=30:duration={seconds}");
    ffmpeg(&["-i", &source, "-pix_fmt", "yuv420p"], &file);
    file.display().to_string()
}

fn sound(folder: &Path, name: &str, seconds: f64) -> String {
    let file = folder.join(name);
    let source = format!("sine=frequency=440:sample_rate=48000:duration={seconds}");
    ffmpeg(&["-i", &source, "-c:a", "aac"], &file);
    file.display().to_string()
}

struct Bench {
    server: Server,
    client: Connection,
    film: PathBuf,
}

impl Bench {
    fn new() -> Self {
        let server = Server::start_with(|folder, mut options| {
            let helpers = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../test/helpers");
            let program = helpers.join("fake-argent/argent");
            options.agent_variables.set("ARGENT_BIN", program);
            options
                .agent_variables
                .set("FAKE_ARGENT_LOG", folder.join("argent.log"));
            options
        });
        let mut client = server.connect();
        let film = server.film(&mut client);
        Self {
            server,
            client,
            film,
        }
    }

    fn folder(&self, name: &str) -> PathBuf {
        let folder = self.film.join("media/captures").join(name);
        fs::create_dir_all(&folder).unwrap();
        folder
    }

    fn items(&self) -> Vec<Value> {
        let project = read_project(&self.film);
        let tracks = project["tracks"].as_array().unwrap().iter();
        let items = tracks.flat_map(|track| track["items"].as_array().unwrap().clone());
        items.collect()
    }

    fn media(&self) -> Vec<Value> {
        read_project(&self.film)["media"]
            .as_array()
            .unwrap()
            .clone()
    }

    fn argent_did(&self) -> String {
        fs::read_to_string(self.server.folder.path().join("argent.log")).unwrap()
    }

    fn did_nothing_with_argent(&self) -> bool {
        !self.server.folder.path().join("argent.log").exists()
    }
}

/// One press in the settings.
fn add_argent(client: &mut Connection) {
    let added = client.ok("plugins.enable", json!({ "id": ARGENT }));
    assert_eq!(row_of(&added["plugins"]).unwrap()["status"], "ready");
}

fn row_of(plugins: &Value) -> Option<&Value> {
    let mut plugins = plugins.as_array().unwrap().iter();
    plugins.find(|plugin| plugin["id"] == ARGENT)
}

#[test]
fn a_take_with_four_files_goes_to_the_playhead_in_one_step() {
    let mut bench = Bench::new();
    let folder = bench.folder("Take 20261227-120000");
    let part = |kind: &str, path: String| json!({ "kind": kind, "path": path, "offsetMs": 0.0, "device": "Desk" });
    let parts = json!([
        part("screen", picture(&folder, "screen.mp4", "1280x720", 2.0)),
        part("camera", picture(&folder, "camera.mp4", "640x360", 2.0)),
        part("voiceover", sound(&folder, "mic.m4a", 2.0)),
        part("system", sound(&folder, "system.m4a", 2.0)),
    ]);
    let asked = json!({ "parts": parts, "placeAt": 30.0, "layout": "tl" });
    let saved = bench.client.ok("capture.saveMulti", asked.clone());
    assert_eq!(saved["items"].as_array().unwrap().len(), 4, "{saved}");
    let items = bench.items();
    assert_eq!(items.len(), 4);
    for item in &items {
        assert_eq!(item["start"], 30);
        assert_eq!(item["duration"], 60);
        assert_eq!(item["group"], saved["group"], "{item}");
    }
    let camera = saved["items"].as_array().unwrap().iter();
    let camera = camera.clone().find(|it| it["kind"] == "camera").unwrap()["itemId"].clone();
    let camera = items.iter().find(|item| item["id"] == camera).unwrap();
    let place = &camera["transform"];
    println!("camera {camera}");
    assert!(place.is_object());
    assert_eq!(bench.media().len(), 4);
    let again = bench.client.error("capture.saveMulti", asked);
    assert!(again["message"].as_str().unwrap().contains("already"));
    bench.client.ok("project.undo", json!({}));
    assert_eq!((bench.items().len(), bench.media().len()), (0, 0));
}

#[test]
fn a_voiceover_is_named_and_files_from_elsewhere_are_refused() {
    let mut bench = Bench::new();
    let folder = bench.folder("");
    let voice = sound(&folder, "Voiceover 20261227-120000.m4a", 1.5);
    let asked = json!({ "path": voice, "kind": "voiceover", "device": "Desk", "placeAt": 12.0 });
    let saved = bench.client.ok("capture.save", asked);
    assert_eq!(saved["name"], "Voiceover 20261227-120000", "{saved}");
    let items = bench.items();
    assert_eq!(items[0]["id"], saved["itemId"]);
    assert_eq!(
        (&items[0]["start"], &items[0]["duration"]),
        (&json!(12), &json!(45))
    );
    assert_eq!(bench.media()[0]["source"]["device"], "Desk");
    let elsewhere = sound(bench.server.folder.path(), "other.m4a", 1.0);
    let asked = json!({ "path": elsewhere, "kind": "voiceover" });
    let refused = bench.client.error("capture.save", asked);
    assert!(
        refused["message"]
            .as_str()
            .unwrap()
            .contains("media/captures"),
        "{refused}"
    );
    fs::write(folder.join("broken.mp4"), "no film").unwrap();
    let asked = json!({ "path": folder.join("broken.mp4"), "kind": "screen" });
    bench.client.error("capture.save", asked);
    assert_eq!(bench.media().len(), 1);
}

#[test]
fn nothing_of_argent_is_here_until_it_is_added() {
    let mut bench = Bench::new();
    let plugins = bench.client.ok("plugins.list", json!({}));
    assert_eq!(row_of(&plugins), None);
    let catalog = bench.client.ok("plugins.catalog", json!({}));
    assert_eq!(row_of(&catalog["plugins"]).unwrap()["enabled"], false);
    let refused = [
        ("capture.devices", json!({})),
        ("capture.boot", json!({ "device": "SIM-IPAD-OFF" })),
        ("capture.start", json!({ "device": PHONE })),
        (
            "capture.record",
            json!({ "device": PHONE, "flow": "login" }),
        ),
        ("capture.again", json!({ "mediaId": "take" })),
    ];
    for (method, asked) in refused {
        let refusal = bench.client.error(method, asked);
        assert_eq!(refusal["reason"], "no-argent", "{method}: {refusal}");
    }
    let programs = bench.client.ok("setup.check", json!({}));
    assert!(!programs.to_string().contains("argent"), "{programs}");
    assert!(bench.did_nothing_with_argent());

    add_argent(&mut bench.client);
    let devices = bench.client.ok("capture.devices", json!({}));
    assert_eq!(devices["installed"], true, "{devices}");
    let programs = bench.client.ok("setup.check", json!({}));
    assert!(programs.to_string().contains("argent"), "{programs}");
}

#[test]
fn an_agent_has_the_tools_of_argent_once_it_is_added() {
    let folder = tempfile::tempdir().unwrap();
    let log = folder.path().join("tools.jsonl").display().to_string();
    let mut talk = Talk::new(&json!([]), &[("FAKE_TOOLS_LOG", &log)]);
    let names = |talk: &mut Talk| {
        let turn = talk.send("Hello");
        talk.over(&turn);
        let text = fs::read_to_string(&log).unwrap();
        let last: Vec<String> = serde_json::from_str(text.lines().last().unwrap()).unwrap();
        let of_argent = last.into_iter().filter(|name| name.contains("argent"));
        of_argent.collect::<Vec<_>>()
    };
    assert_eq!(names(&mut talk), [""; 0]);
    add_argent(&mut talk.client);
    talk.client.ok("agent.newThread", json!({}));
    assert_eq!(names(&mut talk).len(), 4);
}

#[test]
fn argent_stays_with_somebody_who_recorded_with_it() {
    let folder = tempfile::tempdir().unwrap();
    let film = folder.path().join("Old.uncut");
    fs::create_dir_all(&film).unwrap();
    let media = json!({ "id": "take", "source": { "module": ARGENT } });
    let project = json!({ "format": "uncut/0", "name": "Old", "media": [media] });
    fs::write(film.join("project.json"), project.to_string()).unwrap();
    let data = folder.path().join("data");
    Recents::in_folder(&data).touch(&film, "Old");
    let start = || {
        Server::start_with(|_, options| Options {
            data_folder: data.clone(),
            ..options
        })
    };
    let is_here = |client: &mut Connection| {
        let plugins = client.ok("plugins.list", json!({}));
        row_of(&plugins).is_some_and(|row| row["status"] == "ready")
    };

    let server = start();
    let mut client = server.connect();
    assert!(is_here(&mut client));
    client.ok("plugins.disable", json!({ "id": ARGENT }));
    drop(server);
    assert!(!is_here(&mut start().connect()));
}

#[test]
fn argent_lists_starts_and_records_devices() {
    let mut bench = Bench::new();
    add_argent(&mut bench.client);
    fs::create_dir_all(bench.film.join("captures")).unwrap();
    let state = bench.client.ok("capture.devices", json!({}));
    assert_eq!(state["installed"], true, "{state}");
    let devices = state["devices"].as_array().unwrap().clone();
    let of = |id: &str| devices.iter().find(|it| it["id"] == id).unwrap().clone();
    assert_eq!(of(PHONE)["recordable"], true);
    assert_eq!(of("SIM-IPAD-OFF")["bootable"], true);
    let booted = bench
        .client
        .ok("capture.boot", json!({ "device": "SIM-IPAD-OFF" }));
    assert_eq!(booted["device"], "SIM-IPAD-OFF");
    let tablet = json!({ "device": "avd:Pixel_Tablet_API_35" });
    let booted = bench.client.ok("capture.boot", tablet);
    assert!(
        booted["device"].as_str().unwrap().starts_with("emulator-"),
        "{booted}"
    );

    let options = json!({
        "showTouches": true, "trimStatic": true, "maxSeconds": 20.0,
        "orientation": "LandscapeLeft", "bundleId": "com.example.cook",
    });
    let asked = json!({ "device": PHONE, "options": options });
    bench.client.ok("capture.start", asked.clone());
    assert_eq!(
        bench.client.error("capture.start", asked)["reason"],
        "failed"
    );
    let state = bench.client.ok("capture.devices", json!({}));
    assert_eq!(state["recording"][0]["device"], PHONE);
    sleep(Duration::from_secs(2));
    let take = bench.client.ok("capture.stop", json!({ "device": PHONE }));
    assert!(take["seconds"].as_f64().unwrap() > 1.0, "{take}");
    let media = bench.media();
    assert_eq!(media.len(), 1);
    assert_eq!(
        media[0]["source"]["module"], "argent.capture",
        "{}",
        media[0]
    );
    let path = media[0]["path"].as_str().unwrap();
    assert!(path.starts_with("media/captures/"), "{path}");
    assert!(bench.film.join(path).is_file());
    let did = bench.argent_did();
    let did = did.replace('\\', "");
    for asked in [
        r#""orientation":"LandscapeLeft""#,
        r#""bundleId":"com.example.cook""#,
        r#""showTouches":true"#,
        r#""trimStatic":true"#,
        r#""timeLimitSeconds":20"#,
    ] {
        assert!(did.contains(asked), "{asked}: {did}");
    }
    assert!(!did.contains("forbidden"), "{did}");
}

#[test]
fn an_agent_gets_the_screen_that_the_user_let_it_record() {
    let asked = json!({ "source": "Recipes", "seconds": 2, "withMic": true });
    let mut talk = Talk::new(&json!([[call("screen_record", asked)]]), &[]);
    let sent = json!({ "prompt": "Record it", "access": "auto" });
    let turn = talk.client.ok("agent.send", sent)["turnId"].clone();
    let state = talk.state(|state| state["agents"][0]["approval"]["screen"].is_object());
    let card = state["agents"][0]["approval"].clone();
    assert_eq!(
        card["text"],
        "Record \"Recipes\" for 2 s with the microphone"
    );
    let answer = json!({ "id": card["id"], "allow": true });
    talk.client.ok("agent.approve", answer);
    talk.state(|state| state["agents"][0]["screenTake"] == card["id"]);
    let folder = talk.film.join("media/captures/Take 20261227-120000");
    fs::create_dir_all(&folder).unwrap();
    let screen = picture(&folder, "screen.mp4", "640x360", 2.0);
    sound(&folder, "mic.m4a", 2.0);
    let take = json!({ "id": card["id"], "path": screen, "source": "Recipes" });
    talk.client.ok("agent.screenTake", take);
    let turn = turn.as_str().unwrap();
    assert_eq!(talk.over(turn)["status"], "done");
    let answer = talk.answers().remove(0);
    assert!(!answer.is_refused, "{answer:?}");
    let answer = answer.json();
    assert_eq!(answer["frames"], 60, "{answer}");
    assert!(answer["microphone"]["id"].is_string(), "{answer}");
    let count = |talk: &Talk| read_project(&talk.film)["media"].as_array().unwrap().len();
    assert_eq!(count(&talk), 2);
    talk.client.ok("agent.undoTurn", json!({ "turnId": turn }));
    assert_eq!(count(&talk), 0);
}

#[test]
fn an_agent_shoots_a_flow_again_and_its_clip_follows() {
    let folder = tempfile::tempdir().unwrap();
    let log = folder.path().join("argent.log").display().to_string();
    let program = helpers().join("fake-argent/argent").display().to_string();
    let variables = [("ARGENT_BIN", &*program), ("FAKE_ARGENT_LOG", &*log)];
    let mut talk = Talk::new(&json!([]), &variables);
    add_argent(&mut talk.client);
    fs::create_dir_all(talk.film.join("flows")).unwrap();
    let flow = |talk: &Talk, seconds: u32| {
        let text = format!("# fake-seconds: {seconds}\nsteps: []\n");
        fs::write(talk.film.join("flows/login.yaml"), text).unwrap();
    };
    flow(&talk, 3);
    let asked = json!({ "device": PHONE, "flow": "login" });
    let take = talk.client.ok("capture.record", asked);
    let media = take["mediaId"].as_str().unwrap().to_owned();
    let now = |talk: &Talk| {
        let project = read_project(&talk.film);
        let tracks = project["tracks"].as_array().unwrap().iter();
        let mut items = tracks.flat_map(|track| track["items"].as_array().unwrap().clone());
        let length = items.next().unwrap()["duration"].as_f64().unwrap();
        (project["media"][0].clone(), length)
    };
    let item = json!({
        "id": "take", "type": "clip", "media": media, "duration": 75, "in": 0,
    });
    let place = json!({ "op": "insert_item", "track": "main", "item": item });
    talk.client.ok("project.edit", json!({ "ops": [place] }));
    let (first, length) = now(&talk);
    assert_eq!(length, 75.0);

    flow(&talk, 1);
    let plan = json!([[call("argent_reshoot", json!({ "mediaId": media }))]]);
    fs::write(
        talk.server.folder.path().join("plan.json"),
        plan.to_string(),
    )
    .unwrap();
    let turn = talk.turn(
        &json!({ "prompt": "Shoot it again", "access": "auto" }),
        true,
    );
    let answer = talk.answers().remove(0);
    assert!(!answer.is_refused, "{answer:?}");
    let (second, length) = now(&talk);
    assert_eq!(second["id"], first["id"]);
    assert_ne!(second["path"], first["path"]);
    assert!(length < 75.0, "{length}");
    assert_eq!(second["probe"]["frames"], length);
    let undo = json!({ "turnId": turn["id"] });
    talk.client.ok("agent.undoTurn", undo);
    assert_eq!(now(&talk), (first, 75.0));
}

#[test]
fn an_agent_lists_the_devices_and_records_one_for_a_time_and_by_a_flow() {
    let folder = tempfile::tempdir().unwrap();
    let log = folder.path().join("argent.log").display().to_string();
    let program = helpers().join("fake-argent/argent").display().to_string();
    let variables = [("ARGENT_BIN", &*program), ("FAKE_ARGENT_LOG", &*log)];
    let record = |more: Value| {
        let mut asked = json!({ "device": PHONE, "bundleId": "com.example.cook" });
        asked
            .as_object_mut()
            .unwrap()
            .extend(more.as_object().unwrap().clone());
        call("argent_record", asked)
    };
    let plan = json!([[
        call("argent_list_devices", json!({})),
        record(json!({ "seconds": 1, "name": "Home" })),
        record(json!({ "flow": "login" })),
    ]]);
    let mut talk = Talk::new(&plan, &variables);
    add_argent(&mut talk.client);
    fs::create_dir_all(talk.film.join("flows")).unwrap();
    let flow = talk.film.join("flows/login.yaml");
    fs::write(flow, "# fake-seconds: 2\nsteps: []\n").unwrap();
    let turn = talk.turn(
        &json!({ "prompt": "Record the app", "access": "auto" }),
        true,
    );

    let answers = talk.answers();
    assert!(answers.iter().all(|it| !it.is_refused), "{answers:?}");
    let listed: Value = serde_json::from_str(&answers[0].text).unwrap();
    let devices = listed["devices"].as_array().unwrap().iter();
    let can_record = |id: &str| {
        let mut devices = devices.clone();
        devices.find(|it| it["id"] == id).unwrap()["recordable"].clone()
    };
    assert_eq!(can_record(PHONE), true);
    assert_eq!(can_record("SIM-IPAD-OFF"), false);
    let project = read_project(&talk.film);
    let media = project["media"].as_array().unwrap();
    assert_eq!(media.len(), 2);
    assert_eq!(media[0]["name"], "Home");
    assert_eq!(media[1]["source"]["flow"], "flows/login.yaml");
    talk.client
        .ok("agent.undoTurn", json!({ "turnId": turn["id"] }));
    assert_eq!(read_project(&talk.film)["media"], json!([]));
}
