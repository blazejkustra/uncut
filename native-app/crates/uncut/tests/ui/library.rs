//! What the Media section finds beyond the project: moments in the footage, the media of other
//! projects, and downloads from links.

use std::fs;
use std::os::unix::fs::symlink;
use std::path::Path;
use std::sync::Arc;

use serde_json::{Value, json};
use uncut_analysis::Fingerprint;
use uncut_store::{NewProject, Projects, Recents};

use crate::app::{App, At, middle};
use crate::real::{clips, import};
use crate::studio::{Studio, named};

const SAID_IN_TALK: &str = "we sail from the old harbour at dawn";
const SAID_IN_WALK: &str = "a walk along the harbour wall today";

/// Leaves the transcript of a file in the cache of a project, a word a second.
fn transcribed(project: &Path, file: &Path, words: &str) {
    let fingerprint = Fingerprint::of(file).unwrap();
    let folder = project.join(".cache/analysis").join(fingerprint.as_str());
    fs::create_dir_all(&folder).unwrap();
    let words = words.split(' ').enumerate();
    let words = words
        .map(|(at, word)| json!({ "text": word, "start": at, "end": at as f64 + 0.5, "p": 1 }));
    let stored = json!({
        "format": "uncut.analysis/0",
        "analyzer": "transcript",
        "version": 2,
        "fingerprint": fingerprint.as_str(),
        "createdAt": "2026-10-14T10:00:00.000Z",
        "result": { "hasAudio": true, "segments": [], "words": words.collect::<Vec<_>>() },
    });
    fs::write(folder.join("transcript.json"), stored.to_string()).unwrap();
}

/// "Harbour" has talk.mp4 and boats.mp4. "Film", which opens, has walk.mp4.
fn two_projects(size: &str) -> (Studio, App) {
    let studio = Studio::new(&json!([]));
    let place = &studio.place;
    let modules = uncut_server::modules(None).unwrap();
    let projects = Projects::new(Arc::new(modules), Recents::in_folder(&place.data()));
    projects
        .create(&NewProject::new(place.path(), "Harbour"))
        .unwrap();
    let harbour = place.path().join("Harbour.uncut");
    let data = place.data();
    let mut app = App::start(&[harbour.to_str().unwrap(), "--data", data.to_str().unwrap()]);
    let talk = place.clip("talk.mp4", 9);
    transcribed(&harbour, &talk, SAID_IN_TALK);
    import(&mut app, &[&talk, &place.clip("boats.mp4", 4)]);
    app.quit();
    let walk = place.clip("walk.mp4", 8);
    transcribed(&place.film(), &walk, SAID_IN_WALK);
    let mut app = studio.open_at(size);
    import(&mut app, &[&walk]);
    (studio, app)
}

fn starting(app: &mut App, start: &str) -> Option<Value> {
    app.tree().into_iter().find(|node| {
        let name = node["name"].as_str();
        name.is_some_and(|name| name.starts_with(start))
    })
}

fn search_everywhere(app: &mut App) {
    let at = named(app, "Where to search");
    app.click(at);
    app.press("All projects");
}

#[test]
fn moments_and_media_of_other_projects_come_onto_the_timeline() {
    let (studio, mut app) = two_projects("1440x900");
    app.press("Find");
    app.write("harbour");
    app.until("the moment", |app| {
        starting(app, "walk.mp4, 0:04").is_some()
    });
    assert!(
        starting(&mut app, "talk.mp4").is_none(),
        "another project's"
    );
    app.picture("media-moments");
    let moment = middle(&starting(&mut app, "walk.mp4, 0:04").unwrap());
    let lane = app.on_lane("V1", 0.0);
    app.pull(At(moment.0 - 60.0, moment.1), At(lane.0 + 4.0, lane.1), "");
    app.picture("media-moment-dragged");
    app.pointer("up", At(lane.0 + 4.0, lane.1), 1, "");
    app.until("the stretch", |app| clips(app, "V1").len() == 1);
    let film = studio.place.saved();
    let tracks = film["tracks"].as_array().unwrap();
    let main = tracks.iter().find(|track| track["role"] == "main").unwrap();
    let stretch = &main["items"][0];
    let part = ["in", "duration"].map(|field| stretch[field].as_f64());
    assert_eq!(part, [Some(105.0), Some(45.0)], "{stretch}");

    search_everywhere(&mut app);
    app.until("the other one", |app| {
        starting(app, "talk.mp4, 0:05").is_some()
    });
    app.press("Add talk.mp4 from Harbour to this project");
    app.until("here", |app| app.says("talk.mp4 is in this project"));
    app.until("to drag", |app| app.find("Add talk.mp4 at 0:05").is_some());
    app.press("Add talk.mp4 at 0:05");
    app.until("both", |app| clips(app, "V1").len() == 2);

    app.press("Clear the search");
    let boats = "boats.mp4, Import from Harbour, 4 s";
    app.until("what is left there", |app| app.find(boats).is_some());
    assert!(
        starting(&mut app, "talk.mp4, Import").is_none(),
        "it is here"
    );
    app.picture("media-recent");
    app.press("Add boats.mp4 from Harbour to this project");
    app.until("none left", |app| {
        app.says("No other projects yet") || app.find(boats).is_none()
    });
    app.key("escape");
    app.write("zebra");
    app.until("nothing", |app| app.says("Nothing matches"));
    app.picture("media-nothing");
}

/// The folder of a "yt-dlp" that is the stand-in of the TypeScript app's tests.
fn put_yt_dlp(studio: &Studio) {
    let place = &studio.place;
    let helper = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../test/helpers");
    let log = place.path().join("yt-dlp.jsonl");
    let lines = format!(
        "export FAKE_YTDLP_VIDEO='{}' FAKE_YTDLP_TITLE='Sunset over the sea'\nexport FAKE_YTDLP_LOG='{}'\nexec '{}' '{}' \"$@\"",
        place.clip("remote.mp4", 4).display(),
        log.display(),
        crate::lacks::node(),
        helper.join("fake-yt-dlp.ts").display(),
    );
    studio.program("bin/yt-dlp", &lines);
}

fn from_a_link(app: &mut App) {
    app.press("Add media");
    app.press("From a link…");
}

fn allow_the_plugin(app: &mut App) {
    app.press("Open Plugins");
    app.until("the page", |app| app.state()["page"] == "Plugins");
    app.press("Get Import from link");
    app.until("what it asks", |app| {
        app.find("Allow Import from link?").is_some()
    });
    app.picture("link-allow");
    app.press("Allow");
    app.until("on", |app| {
        app.find_role("AXCheckBox", "Import from link")["value"] == "1"
    });
    app.key("escape");
}

fn import_link(app: &mut App, link: &str) {
    let field = middle(&app.find_role("AXTextField", "Link"));
    app.click(field);
    app.key("cmd+a");
    app.write(link);
    app.press("Import");
}

#[test]
fn a_link_comes_in_through_the_persons_own_yt_dlp() {
    let studio = Studio::new(&json!([]));
    let programs = studio.place.path().join("bin");
    fs::create_dir(&programs).unwrap();
    symlink(crate::lacks::node(), programs.join("node")).unwrap();
    let path = format!("{}:/usr/bin:/bin", programs.display());
    let studio = studio.with("PATH", &path);
    let mut app = studio.open();
    from_a_link(&mut app);
    app.until("the lack", |app| app.find("Open Plugins").is_some());
    app.picture("link-no-plugin");
    allow_the_plugin(&mut app);
    app.press("Check again");
    app.until("how to get it", |app| app.says("yt-dlp isn't on this Mac"));
    assert!(app.says("Uncut doesn't include it"));
    app.picture("link-no-tool");
    put_yt_dlp(&studio);
    app.press("Check again");
    app.until("the rights", |app| app.find("Continue").is_some());
    app.picture("link-rights");
    app.press("Continue");
    import_link(&mut app, "ftp://example.com/v");
    app.until("a no", |app| {
        app.says("Only http and https links can be imported.")
    });
    app.picture("link-form");
    import_link(&mut app, "https://example.com/slow");
    app.until("the download", |app| app.find("Cancel import").is_some());
    app.picture_now("link-downloads");
    app.press("Hide");
    app.until("its line", |app| app.says("Cancel the import of"));
    app.picture_now("link-in-media");
    let stop = named(&mut app, "Cancel the import of");
    app.click(stop);
    app.until("the end of it", |app| !app.says_now("Cancel the import of"));
    from_a_link(&mut app);
    app.until("the rights again", |app| app.find("Continue").is_some());
    app.press("Continue");
    import_link(&mut app, "https://example.com/v");
    app.until("the video", |app| {
        starting(app, "Sunset over the sea, 0:0").is_some()
    });
    app.until("no dialog", |app| app.state()["sheet"] == false);
    let at = app.on_lane("V1", 45.0);
    let link = ["https://example.com/v"];
    app.tell(json!({ "do": "drop", "x": at.0, "y": at.1, "paths": link, "hovers": true }));
    app.picture_now("link-over");
    app.tell(json!({ "do": "drop", "x": at.0, "y": at.1, "paths": link }));
    app.until("the rights for it", |app| app.find("Continue").is_some());
    app.press("Continue");
    app.picture("link-dropped");
    app.press("Import");
    app.until("the video on the timeline", |app| {
        clips(app, "V1").len() == 1
    });
    let first = clips(&mut app, "V1")[0]["id"].clone();
    app.until("no dialog", |app| app.state()["sheet"] == false);
    let front = app.on_lane("V1", 2.0);
    app.tell(json!({ "do": "drop", "x": front.0, "y": front.1, "paths": link }));
    app.until("the rights once more", |app| app.find("Continue").is_some());
    app.press("Continue");
    app.press("Import");
    app.until("a second video", |app| clips(app, "V1").len() == 2);
    let both = clips(&mut app, "V1");
    assert_eq!(both[1]["id"], first, "{both:?}");
    let runs = fs::read_to_string(studio.place.path().join("yt-dlp.jsonl")).unwrap();
    assert!(runs.contains("--no-cookies"), "{runs}");
    assert!(runs.contains("--no-playlist"), "{runs}");
    app.resize(960, 640);
    app.picture("link-narrow");
}

#[test]
fn what_is_found_fits_a_small_window() {
    let (_studio, mut app) = two_projects("1440x900");
    app.resize(960, 640);
    if app.find("Find").is_none() {
        app.press("Library");
    }
    app.press("Find");
    app.write("harbour");
    search_everywhere(&mut app);
    app.until("both", |app| starting(app, "talk.mp4, 0:05").is_some());
    app.picture("media-found-narrow");
}
