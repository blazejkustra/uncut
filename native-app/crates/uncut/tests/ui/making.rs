//! Generate, the keys, plugins from a folder and the box that starts a project, on the real service.

use std::fs;
use std::path::PathBuf;

use serde_json::{Value, json};

use crate::app::{App, At, middle};
use crate::real::clips;
use crate::studio::{
    Studio, answered, are_over, asks, into_sight, is_file, last, named, path_text, reach, ready,
    say, timeline_top, turns, until,
};

const KEY: &str = "made-up-key-1234567890";
/// Inside the library also when the window is low.
const LIBRARY: At = At(150.0, 280.0);

fn generate(app: &mut App) {
    ready(app);
    if app.find("Generate").is_none() {
        app.press("Library");
    }
    app.press("Generate");
    app.until("what can be made", |app| app.says("Made with"));
}

fn describe(app: &mut App, words: &str) {
    let field = app.find_role("AXTextArea", "What to make");
    app.click(middle(&field));
    app.write(words);
}

fn generated(studio: &Studio) -> Vec<PathBuf> {
    let folder = studio.place.film().join("media/generated");
    let files = fs::read_dir(folder).into_iter().flatten().flatten();
    files
        .map(|file| file.path())
        .filter(|path| is_file(path))
        .collect()
}

#[test]
fn a_drawing_is_made_and_goes_on_the_timeline() {
    let studio = Studio::new(&json!([])).with("FAKE_SVG_SLEEP", "1500");
    let mut app = studio.open();
    generate(&mut app);
    app.picture("generate-empty");
    describe(&mut app, "A phone on a desk");
    app.key("cmd+return");
    app.until("the work", |app| app.find("Cancel").is_some());
    app.picture_now("generate-working");
    app.until("the drawing", |app| app.says("is in Media."));
    app.picture("generate-done");
    assert_eq!(generated(&studio).len(), 1);
    app.press("Add to timeline");
    app.until("on the timeline", |app| {
        let state = app.state();
        let lanes = state["lanes"].as_array().unwrap();
        lanes
            .iter()
            .any(|lane| !lane["clips"].as_array().unwrap().is_empty())
    });
    app.press("Show in Media");
    assert!(app.says("Generated with SVG drawing, Claude Code"));
    app.picture("generate-in-media");
    choose_for_made(&mut app, "Make again");
    app.until("another drawing", |_| generated(&studio).len() == 2);
    let prompts = studio.prompts();
    assert_eq!(prompts.len(), 2);
    assert_eq!(
        prompts[0]["prompt"], prompts[1]["prompt"],
        "not made from the same words"
    );
    app.press("Media");
    choose_for_made(&mut app, "Edit the prompt");
    app.until("the words to change", |app| app.says("Made with"));
    let field = app.find_role("AXTextArea", "What to make");
    assert_eq!(field["value"], "A phone on a desk");
}

fn choose_for_made(app: &mut App, entry: &str) {
    let tile = named(app, "Phone on a desk");
    app.right_click(tile);
    let item = app.find_role("AXMenuItem", entry);
    app.click(middle(&item));
}

#[test]
fn what_cannot_be_made_says_why_and_can_be_tried_again() {
    let studio = Studio::new(&json!([])).with("FAKE_SVG_FAIL", "Claude is out of ink");
    let mut app = studio.open();
    generate(&mut app);
    describe(&mut app, "A phone on a desk");
    app.key("cmd+return");
    app.until("why", |app| app.says("out of ink"));
    app.picture("generate-failed");
    app.press("Try again");
    app.until("the second failure", |app| {
        app.says("out of ink") && studio.prompts().len() == 2
    });
    assert!(generated(&studio).is_empty());
}

#[test]
fn a_cancelled_drawing_leaves_nothing() {
    let studio = Studio::new(&json!([])).with("FAKE_SVG_SLEEP", "60000");
    let mut app = studio.open();
    generate(&mut app);
    describe(&mut app, "A phone on a desk");
    app.key("cmd+return");
    app.until("the work", |app| app.find("Cancel").is_some());
    app.press("Cancel");
    app.until("no work", |app| app.find("Cancel").is_none());
    assert!(generated(&studio).is_empty());
    crate::studio::rests(&mut app);
}

/// Everything a test or VoiceOver can read of the window.
fn all_of(app: &mut App) -> String {
    let tree = app.tree();
    format!("{} {tree:?}", app.state())
}

fn files_with(folder: &std::path::Path, words: &str, found: &mut Vec<PathBuf>) {
    for file in fs::read_dir(folder).into_iter().flatten().flatten() {
        let path = file.path();
        if path.is_dir() {
            files_with(&path, words, found);
        } else if fs::read(&path)
            .is_ok_and(|it| it.windows(words.len()).any(|part| part == words.as_bytes()))
        {
            found.push(path);
        }
    }
}

#[test]
fn a_key_goes_in_from_generate_and_never_comes_back() {
    let studio = Studio::new(&json!([]));
    let mut app = studio.open();
    generate(&mut app);
    let sound = app.find_role("AXRadioButton", "Sound");
    app.click(middle(&sound));
    app.picture("generate-sounds");
    let effects = named(&mut app, "Sound effects by ");
    app.click(effects);
    app.until("the missing key", |app| {
        app.find("Key for ElevenLabs").is_some()
    });
    let edge = timeline_top(&mut app) - 16.0;
    into_sight(&mut app, "Save", LIBRARY, edge);
    app.picture("generate-needs-key");
    app.press("Key for ElevenLabs");
    app.write(KEY);
    let shown = all_of(&mut app);
    assert!(!shown.contains(KEY), "it shows while it is typed");
    app.press("Save");
    app.until("no key is missing", |app| {
        app.find("Key for ElevenLabs").is_none()
    });
    assert!(app.says("$"), "nothing says what a sound costs");
    app.picture("generate-with-key");
    assert!(!all_of(&mut app).contains(KEY));
    app.key("cmd+,");
    app.press("Agent");
    app.until("the stored key", |app| {
        app.find("Replace key for ElevenLabs").is_some()
    });
    assert!(app.says("keys are gone when it quits"));
    app.picture("keys-page");
    assert!(!all_of(&mut app).contains(KEY));
    app.press("Remove key for ElevenLabs");
    app.until("no key", |app| app.find("Add key for ElevenLabs").is_some());
    drop(app);
    let mut found = Vec::new();
    files_with(&studio.place.path(), KEY, &mut found);
    assert_eq!(found, Vec::<PathBuf>::new(), "the key is on the disk");
}

#[test]
fn freesound_asks_for_its_key_where_the_sounds_are() {
    let studio = Studio::new(&json!([]));
    let mut app = studio.open();
    ready(&mut app);
    if app.find("Sound").is_none() {
        app.press("Library");
    }
    app.press("Sound");
    let source = named(&mut app, "Where from");
    app.click(source);
    let freesound = app.find_role("AXMenuItem", "Freesound");
    app.click(middle(&freesound));
    app.until("the missing key", |app| {
        app.find("Key for Freesound").is_some()
    });
    app.picture("sound-needs-key");
    app.press("Key for Freesound");
    app.write(KEY);
    app.key("return");
    app.until("no key is missing", |app| {
        app.find("Key for Freesound").is_none()
    });
    app.picture("sound-with-key");
    assert!(!all_of(&mut app).contains(KEY));
}

fn manifest(folder: &std::path::Path, version: &str) {
    let from = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../test/helpers/fake-plugin"
    );
    let from = PathBuf::from(from);
    fs::create_dir_all(folder).unwrap();
    fs::copy(from.join("server.ts"), folder.join("server.ts")).unwrap();
    let text = fs::read_to_string(from.join("uncut.module.json")).unwrap();
    let mut manifest: Value = serde_json::from_str(&text).unwrap();
    manifest["version"] = json!(version);
    manifest["description"] = json!("Records a made-up screen.");
    fs::write(folder.join("uncut.module.json"), manifest.to_string()).unwrap();
}

fn plugins_page(app: &mut App) {
    app.key("cmd+,");
    app.press("Plugins");
    app.until("the catalog", |app| app.says("Get "));
}

fn is_on(app: &mut App, name: &str) -> bool {
    app.find_role("AXCheckBox", name)["value"] == "1"
}

#[test]
fn a_plugin_from_a_folder_runs_only_after_a_yes_to_what_it_shows() {
    let studio = Studio::new(&json!([]));
    let source = studio.place.path().join("fake capture");
    manifest(&source, "0.1.0");
    let mut app = studio.open();
    ready(&mut app);
    plugins_page(&mut app);
    assert!(!app.says("pnpm"), "a command for developers");
    app.picture("plugins-page");
    let add = "Add a plugin from a folder or from git";
    reach(&mut app, add, 540.0);
    app.press(add);
    app.press("Folder or git address");
    app.write(&path_text(&source));
    app.picture("plugins-add");
    app.press("Add");
    let asks = "Allow Fake capture?";
    app.until("what it asks", |app| app.find(asks).is_some());
    app.picture("plugins-asks");
    for shown in [
        "node",
        "server.ts",
        "--from-manifest",
        "process:spawn",
        "0.1.0",
        "fake_echo",
    ] {
        assert!(app.says(shown), "it doesn't show {shown}");
    }
    app.key("return");
    app.key("cmd+return");
    assert!(app.find(asks).is_some(), "a key gave the yes");
    app.press("Not now");
    assert!(!is_on(&mut app, "Fake capture"));

    app.scroll(At(460.0, 300.0), 2000);
    app.press("Fake capture");
    app.until("the question", |app| app.find(asks).is_some());
    let installed = installed(&studio);
    manifest(&installed, "0.2.0");
    app.press("Allow");
    app.until("what changed", |app| {
        app.says("It changed while this was open")
    });
    app.picture("plugins-changed");
    app.press("Allow");
    assert!(app.says("It changed while this was open"));
    app.press("Show it");
    assert!(app.says("0.2.0"));
    app.press("Allow");
    app.until("on", |app| {
        app.find(asks).is_none() && is_on(app, "Fake capture")
    });
    app.picture("plugins-on");
    app.press("Fake capture");
    app.until("off", |app| !is_on(app, "Fake capture"));
    app.press("Remove Fake capture");
    app.until("gone", |app| app.find("Remove Fake capture").is_none());
    assert!(
        source.join("uncut.module.json").is_file(),
        "the source is gone"
    );
}

/// Where Uncut put its copy of the plugin.
fn installed(studio: &Studio) -> PathBuf {
    let mut found = Vec::new();
    files_with(
        &studio.place.data(),
        "Records a made-up screen.",
        &mut found,
    );
    let manifest = found.iter().find(|it| it.ends_with("uncut.module.json"));
    let manifest = manifest.unwrap_or_else(|| panic!("no copy among {found:?}"));
    manifest.parent().unwrap().to_path_buf()
}

#[test]
fn a_plugin_of_the_catalog_asks_and_goes_back() {
    let studio = Studio::new(&json!([]));
    let mut app = studio.open();
    ready(&mut app);
    plugins_page(&mut app);
    let (get, asks) = ("Get Example kit", "Allow Example kit?");
    app.key("cmd+f");
    app.write("nothing like this");
    app.until("no plugin", |app| app.says("No setting is called that"));
    app.key("cmd+a");
    app.write("example");
    app.until("the one plugin", |app| {
        app.find(get).is_some() && app.find("Get TypeGPU effects").is_none()
    });
    app.picture("plugins-search");
    app.press(get);
    app.until("what it asks", |app| app.find(asks).is_some());
    app.picture("plugins-teaches");
    assert!(app.says("Teaches") && app.says("Lower thirds"), "no skill");
    app.press("Allow");
    app.until("on", |app| {
        app.find(asks).is_none() && is_on(app, "Example kit")
    });
    app.press("Remove Example kit");
    app.until("back in the catalog", |app| app.find(get).is_some());
}

#[test]
fn a_description_and_footage_start_a_project() {
    let studio = Studio::new(&json!([[{ "text": "I see your shot." }]]));
    let shot = studio.place.clip("harbour.mp4", 2);
    let mut app = studio.open();
    app.press("Titles");
    app.key("cmd+w");
    app.until("Welcome", |app| app.state()["project"].is_null());
    app.until("an agent", |app| app.says("is ready"));
    let field = app.find_role("AXTextArea", "Describe the video");
    let at = middle(&field);
    app.tell(json!({ "do": "drop", "x": at.0, "y": at.1, "paths": [&shot] }));
    app.click(at);
    app.write("Calm harbour teaser. Slow cuts");
    app.picture("welcome-description");
    app.key("return");
    let state = until(&mut app, "the project", |state| {
        state["project"]["name"] == "Calm harbour teaser"
    });
    assert!(
        state["project"]["dir"]
            .as_str()
            .unwrap()
            .ends_with("Calm harbour teaser.uncut")
    );
    app.picture_now("welcome-started");
    let state = until(&mut app, "the first turn", |state| !turns(state).is_empty());
    assert_eq!(state["importing"], Value::Null, "it went out too early");
    let state = until(&mut app, "the answer", are_over(1));
    assert_eq!(last(&state)["prompt"], "Calm harbour teaser. Slow cuts");
    assert!(answered(&state, "I see your shot."), "{}", last(&state));
    assert!(app.says("harbour.mp4, 0:02"), "the footage isn't there");
    assert!(
        clips(&mut app, "V1").is_empty(),
        "nobody asked for a clip on the timeline"
    );
    app.picture("welcome-answered");
}

#[test]
fn an_agent_asks_before_it_spends_more_than_a_dollar() {
    let video = json!({ "generator": "generate.veo", "prompt": "a lake at dawn", "seconds": 4 });
    let turn = json!([{ "tool": "generate_media", "args": video }]);
    let studio = Studio::new(&json!([turn, turn]));
    let mut app = studio.open();
    generate(&mut app);
    let video = app.find_role("AXRadioButton", "Video");
    app.click(middle(&video));
    let veo = named(&mut app, "Veo");
    app.click(veo);
    app.until("the missing key", |app| {
        app.find("Key for Google").is_some()
    });
    let edge = timeline_top(&mut app) - 16.0;
    into_sight(&mut app, "Save", LIBRARY, edge);
    app.press("Key for Google");
    app.write(KEY);
    app.press("Save");
    app.until("no key is missing", |app| {
        app.find("Key for Google").is_none()
    });
    say(&mut app, "Make a lake");
    until(&mut app, "the request", asks);
    assert!(app.says("about $1.60 on your Google key"));
    app.picture("agent-spend");
    app.press("Don't");
    until(&mut app, "the end", are_over(1));
    assert_eq!(generated(&studio), Vec::<PathBuf>::new());
    say(&mut app, "Make it after all");
    until(&mut app, "the second request", asks);
    app.press("Allow");
    until(&mut app, "the second end", are_over(2));
    let results = studio.results();
    let (refused, allowed) = (results[0].to_string(), results[1].to_string());
    assert!(refused.contains("didn't allow it"), "{refused}");
    assert!(allowed.contains("Couldn't reach Google"), "{allowed}");
}

const RISING: &str = "import { rect, ellipse, spring } from \"uncut\";
export default (t, { width, height }) => [
  rect({ w: width, h: height, fill: \"#0b1d3a\" }),
  ellipse({ x: width / 2, y: height * (1.2 - 0.7 * spring(t)), w: 240, h: 240, anchor: \"center\", fill: \"#f5a524\" }),
];";

#[test]
fn an_animation_is_drawn_from_words() {
    let studio = Studio::new(&json!([]));
    let answer = studio.place.path().join("answer.txt");
    fs::write(&answer, RISING).unwrap();
    let studio = studio.with("FAKE_SVG", &path_text(&answer));
    let mut app = studio.open();
    generate(&mut app);
    let video = app.find_role("AXRadioButton", "Video");
    app.click(middle(&video));
    describe(&mut app, "A sun that rises over a dark sea");
    app.picture("generate-animation");
    app.key("cmd+return");
    app.until("the video", |app| app.says("is in Media."));
    app.press("Add to timeline");
    app.until("on the timeline", |app| {
        app.state()["shownEnd"]
            .as_f64()
            .is_some_and(|end| end == 90.0)
    });
    app.key("end");
    app.picture("generate-animated");
    let made = &generated(&studio)[0];
    assert!(made.extension().is_some_and(|it| it == "mp4"));
}
