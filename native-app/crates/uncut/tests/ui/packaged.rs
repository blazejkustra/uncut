//! The packaged app, on a Mac without ffmpeg and whisper.cpp: `UNCUT_APP` names its program, started
//! so that it can't read what Homebrew installed.

use std::fs;
use std::path::Path;
use std::process::Command;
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
        std::thread::sleep(Duration::from_millis(100));
    }
}

#[test]
#[ignore = "needs a packaged app, and downloads a speech model of 78 MB"]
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
    app.press("Add talk.mp4 at the playhead");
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
