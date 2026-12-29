//! The packaged app, on a Mac without ffmpeg and whisper.cpp: `UNCUT_APP` names its program, started
//! so that it can't read what Homebrew installed.

use std::fs;
use std::io;
use std::net::{TcpListener, TcpStream};
use std::path::Path;
use std::process::Command;
use std::sync::mpsc::{Receiver, channel};
use std::thread;
use std::time::{Duration, Instant};

use serde_json::Value;

use crate::app::App;
use crate::real::{Place, clips, import, make};
use crate::talk::text;

const SAYS: &str = "Welcome to the quiet harbour. The boats leave at dawn.";
const PATIENCE: Duration = Duration::from_secs(300);

fn talk(place: &Place) -> std::path::PathBuf {
    let voice = place.path().join("voice.aiff");
    let said = Command::new("/usr/bin/say")
        .args(["-v", "Samantha", "-o"])
        .arg(&voice)
        .arg(SAYS)
        .status();
    assert!(said.unwrap().success());
    let clip = place.path().join("talk.mp4");
    let picture = ["-f", "lavfi", "-i", "testsrc2=s=640x360:r=30:d=4", "-i"];
    let voice = [voice.to_str().unwrap(), "-shortest", "-pix_fmt", "yuv420p"];
    make(&[&picture[..], &voice].concat(), &clip);
    clip
}

fn until(app: &mut App, what: &str, is_so: impl Fn(&Value) -> bool) -> Value {
    let begun = Instant::now();
    loop {
        let state = app.state_now();
        if is_so(&state) {
            return state;
        }
        assert!(begun.elapsed() < PATIENCE, "never {what}: {state}");
        thread::sleep(Duration::from_millis(100));
    }
}

#[test]
#[ignore = "needs a packaged app, and UNCUT_TESTS_ONLINE=1 for a speech model of 78 MB"]
fn it_imports_transcribes_and_exports_with_its_own_programs() {
    let place = Place::new();
    let clip = talk(&place);
    fs::write(
        place.data().join("settings.json"),
        r#"{ "whisperModel": "tiny.en" }"#,
    )
    .unwrap();
    let (film, data) = (place.film(), place.data());
    let arguments = [film.to_str().unwrap(), "--data", data.to_str().unwrap()];
    let mut app = App::start_with(&arguments, &[("PATH", "")]);
    import(&mut app, &[&clip]);
    app.press("Add talk.mp4 to the end of the main track");
    app.until("on the timeline", |app| clips(app, "V1").len() == 1);
    app.press("Transcript");
    app.press("Transcribe talk.mp4");
    until(&mut app, "the words", |state| {
        state["words"]["count"].as_u64() > Some(5)
    });
    let heard = text(&mut app).to_lowercase();
    assert!(heard.contains("boats leave at dawn"), "{heard}");
    app.picture("packaged-words");
    app.press("Export");
    app.key("cmd+return");
    let state = until(&mut app, "the video", |state| {
        let phase = &state["exports"][0]["phase"];
        phase == "done" || phase == "failed"
    });
    let export = &state["exports"][0];
    assert_eq!(export["phase"], "done", "{export}");
    let video = export["output"].as_str().unwrap();
    assert!(fs::metadata(Path::new(video)).unwrap().len() > 100_000);
    app.picture("packaged-export");
}

#[test]
#[ignore = "needs a packaged app, and UNCUT_UPDATE_FEED with a list that has a newer one"]
fn it_gets_a_newer_version_and_restarts_into_it() {
    let feed = std::env::var("UNCUT_UPDATE_FEED").unwrap();
    let place = Place::new();
    let (film, data) = (place.film(), place.data());
    let arguments = [film.to_str().unwrap(), "--data", data.to_str().unwrap()];
    let variables = [
        ("UNCUT_UPDATE_FEED", feed.as_str()),
        ("UNCUT_UPDATE_FIRST_CHECK_MS", "500"),
    ];
    let mut app = App::start_with(&arguments, &variables);
    app.until("the news", |app| app.says_now("is ready"));
    app.picture_now("packaged-update");
    assert!(app.press_and_quit("Restart to update"));
}

/// The address of the list by way of this test, which hears of each look at it.
fn overheard(feed: &str) -> (String, Receiver<Instant>) {
    let rest = feed.strip_prefix("http://").unwrap();
    let (server, page) = rest.split_once('/').unwrap();
    let door = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}/{page}", door.local_addr().unwrap());
    let (send, looks) = channel();
    let server = server.to_string();
    thread::spawn(move || {
        for app in door.incoming() {
            send.send(Instant::now()).ok();
            pass_on(app.unwrap(), TcpStream::connect(&server).unwrap());
        }
    });
    (address, looks)
}

fn pass_on(app: TcpStream, server: TcpStream) {
    let ways = [
        (app.try_clone().unwrap(), server.try_clone().unwrap()),
        (server, app),
    ];
    for (mut from, mut to) in ways {
        thread::spawn(move || io::copy(&mut from, &mut to));
    }
}

#[test]
#[ignore = "needs a packaged app, and UNCUT_UPDATE_FEED with a list that has a newer one"]
fn it_looks_for_a_newer_version_only_after_an_export() {
    const FIRST_LOOK: Duration = Duration::from_secs(40);
    let (feed, looks) = overheard(&std::env::var("UNCUT_UPDATE_FEED").unwrap());
    let place = Place::new();
    let clip = place.path().join("long.mp4");
    let picture = "testsrc2=s=1920x1080:r=30:d=300";
    make(
        &["-f", "lavfi", "-i", picture, "-pix_fmt", "yuv420p"],
        &clip,
    );
    let (film, data) = (place.film(), place.data());
    let arguments = [film.to_str().unwrap(), "--data", data.to_str().unwrap()];
    let first_look = FIRST_LOOK.as_millis().to_string();
    let variables = [
        ("UNCUT_UPDATE_FEED", feed.as_str()),
        ("UNCUT_UPDATE_FIRST_CHECK_MS", first_look.as_str()),
    ];
    let started = Instant::now();
    let mut app = App::start_with(&arguments, &variables);
    import(&mut app, &[&clip]);
    app.press("Add long.mp4 to the end of the main track");
    app.until("on the timeline", |app| clips(app, "V1").len() == 1);
    app.press("Export");
    app.key("cmd+return");
    until(&mut app, "an export", |state| {
        state["exports"][0]["phase"].is_string()
    });
    let begun = started.elapsed();
    assert!(begun < FIRST_LOOK, "the export began after {begun:?}");

    until(&mut app, "past the first look", |_| {
        started.elapsed() > FIRST_LOOK + Duration::from_secs(3)
    });
    app.move_things(false);
    app.picture_now("update-waits-for-export");
    until(&mut app, "the video", |state| {
        state["exports"][0]["phase"] == "done"
    });
    let done = Instant::now();
    assert!(done - started > FIRST_LOOK + Duration::from_secs(3));
    let look = looks.recv_timeout(Duration::from_secs(20)).unwrap();
    println!(
        "export from {begun:?}, look due {FIRST_LOOK:?}, export done {:?}, looked {:?} after the start",
        done - started,
        look - started
    );
    assert!(look + Duration::from_millis(200) > done);
    app.until("the news", |app| app.says_now("is ready"));
    app.picture_now("update-after-export");
}
