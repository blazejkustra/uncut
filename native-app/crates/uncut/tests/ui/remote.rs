//! A project on another computer: the app with a server of its own beside it, as over the network.

use std::fs;
use std::io::{BufRead as _, BufReader};
use std::path::Path;
use std::process::{Child, Command, Stdio};

use serde_json::{Value, json};

use crate::app::{App, middle};
use crate::real::{Place, clips, has_picture, import};
use crate::settings::at_page;

/// The app as a server, with the data and the projects of `there`.
struct Server {
    process: Child,
    port: u64,
}

impl Server {
    fn start(there: &Place, port: u64) -> Self {
        let mut process = Command::new(env!("CARGO_BIN_EXE_uncut"))
            .args(["server", "--port", &port.to_string(), "--data-dir"])
            .arg(there.data())
            .env("HOME", there.path())
            .env("UNCUT_KEYS", "memory")
            .env("UNCUT_SHELL_ENV", "off")
            .env_remove("UNCUT_TOKEN")
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let mut line = String::new();
        let mut said = BufReader::new(process.stdout.as_mut().unwrap());
        said.read_line(&mut line).unwrap();
        let ready: Value = serde_json::from_str(&line).unwrap();
        let port = ready["port"].as_u64().unwrap();
        Self { process, port }
    }

    fn line(&self, there: &Place) -> String {
        let token = fs::read_to_string(there.data().join("server-token")).unwrap();
        let (port, token) = (self.port, token.trim());
        format!("uncut://pair?url=http%3A%2F%2F127.0.0.1%3A{port}&token={token}")
    }

    fn stop(mut self) {
        let id = self.process.id().to_string();
        assert!(Command::new("kill").arg(id).status().unwrap().success());
        assert!(self.process.wait().unwrap().success());
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.process.kill().ok();
        self.process.wait().ok();
    }
}

fn add(app: &mut App, name: &str, line: &str) {
    at_page(app, "Labs");
    let switch = app.find_role("AXCheckBox", "Environments");
    app.click(middle(&switch));
    app.until("its page", |app| {
        let named = |node: &&Value| node["name"] == "Environments";
        app.tree().iter().filter(named).count() > 1
    });
    app.press("Environments");
    app.press("Add a machine");
    app.write(line);
    app.press("Name");
    app.write(name);
    app.picture("remote-add");
    app.press("Add the machine");
    app.until("reached", |app| app.state()["reached"] == json!([name]));
}

fn streams(film: &Path) -> String {
    let asked = Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-show_entries",
            "stream=codec_type",
            "-of",
            "csv=p=0",
        ])
        .arg(film)
        .output();
    String::from_utf8(asked.unwrap().stdout).unwrap()
}

#[test]
fn a_film_is_made_on_a_server_that_goes_away_and_comes_back() {
    let (here, there) = (Place::new(), Place::new());
    let clip = here.clip("shot.mp4", 4);
    let downloads = here.path().join("got");
    fs::create_dir(&downloads).unwrap();
    let server = Server::start(&there, 0);
    let mut app = App::start_with(
        &[
            "--data",
            here.path().join("app").to_str().unwrap(),
            "--size",
            "1440x900",
        ],
        &[("UNCUT_DOWNLOADS", downloads.to_str().unwrap())],
    );
    add(&mut app, "Studio", &server.line(&there));
    app.picture("remote-environments");
    app.press("Use Studio");
    app.key("escape");
    app.until("on the server", |app| {
        app.find("Environment, Studio").is_some()
    });
    app.until("its projects", |app| app.find("Continue").is_some());
    app.picture("remote-welcome");
    app.press("Continue");
    app.until("open", |app| !app.state()["project"].is_null());

    import(&mut app, &[&clip]);
    app.press("Add shot.mp4 to the end of the main track");
    app.until("on the timeline", |app| clips(app, "V1").len() == 1);
    assert!(there.film().join("media/uploads/shot.mp4").is_file());
    app.until("a picture", has_picture);
    app.picture("remote-project");

    let port = server.port;
    server.stop();
    app.until("lost", |app| {
        app.says_now("Reconnecting to Studio… Changes are paused.")
    });
    app.picture_now("remote-lost");
    let _server = Server::start(&there, port);
    app.until("back", |app| app.says_now("Connected to Studio again"));
    app.picture_now("remote-back");
    app.key("home");
    app.key("shift+right");
    app.key("s");
    app.until("split", |_| {
        let saved = there.saved();
        let tracks = saved["tracks"].as_array().unwrap();
        let main = tracks.iter().find(|track| track["role"] == "main");
        main.unwrap()["items"].as_array().unwrap().len() == 2
    });

    app.press("Export");
    app.key("cmd+return");
    app.until("exported", |app| {
        app.state()["exports"][0]["phase"] == "done"
    });
    assert_eq!(app.state()["exports"][0]["error"], json!(null));
    let tree = app.tree();
    let download = tree.iter().rfind(|node| node["name"] == "Download…");
    app.click(middle(download.unwrap()));
    let film = downloads.join("Film.mp4");
    app.until("on this Mac", |_| film.is_file());
    app.picture("remote-export");
    let kinds = streams(&film);
    assert!(
        kinds.contains("video") && kinds.contains("audio"),
        "{kinds}"
    );
}
