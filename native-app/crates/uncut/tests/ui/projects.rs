//! Projects between windows, on the disk and when they are left.

use std::fs;
use std::process::Command;

use serde_json::{Value, json};

use crate::app::App;
use crate::real::{Place, clips, import, make};
use crate::studio::field;

#[test]
fn files_that_were_moved_are_found_in_the_folder_they_are_in_now() {
    let place = Place::new();
    let mut app = place.with_clip(2);
    fs::create_dir(place.path().join("card")).unwrap();
    let moved = place.path().join("card/shot.mp4");
    fs::rename(place.path().join("shot.mp4"), &moved).unwrap();
    app.key("cmd+w");
    app.until("closed", |app| app.state()["project"].is_null());
    drop(app);

    let mut app = place.open();
    app.until("the notice", |app| app.says("1 file is missing"));
    app.picture("missing-notice");
    app.press("Find the missing files");
    app.picture("missing-sheet");
    let at = app.place("Missing files");
    let card = place.path().join("card");
    app.tell(json!({ "do": "drop", "x": at.0, "y": at.1, "paths": [card] }));
    app.until("found", |app| !app.says("1 file is missing"));
    let path = place.saved()["media"][0]["path"].clone();
    assert_eq!(path, json!(moved));
    app.key("cmd+z");
    app.until("missing again", |app| app.says("1 file is missing"));
}

/// The clip of the film again for each of these files, which aren't there yet.
fn with_missing(place: &Place, names: &[&str]) {
    let mut project = place.saved();
    let mut media = project["media"][0].clone();
    let tracks = project["tracks"].as_array_mut().unwrap();
    let main = tracks.iter_mut().find(|track| track["role"] == "main");
    let items = main.unwrap()["items"].as_array_mut().unwrap();
    let mut item = items[0].clone();
    item.as_object_mut().unwrap().remove("link");
    for index in 0..names.len() {
        item["id"] = json!(format!("item-{index}"));
        item["media"] = json!(format!("gone-{index}"));
        items.push(item.clone());
    }
    for (index, name) in names.iter().enumerate() {
        media["id"] = json!(format!("gone-{index}"));
        media["name"] = json!(name);
        media["path"] = json!(place.path().join("gone").join(name));
        project["media"].as_array_mut().unwrap().push(media.clone());
    }
    fs::write(place.film().join("project.json"), project.to_string()).unwrap();
}

#[test]
fn an_export_says_which_files_are_missing_and_goes_on_once_they_are_found() {
    let place = Place::new();
    assert!(place.with_clip(1).quit());
    let long = "Interview with everybody who was on the boat that day, second camera.mp4";
    let names = ["a.mp4", long, "c.mp4", "d.mp4", "e.mp4"];
    with_missing(&place, &names);
    let mut app = place.open();
    app.press("Export");
    app.until("said", |app| {
        app.says("5 files are missing: a.mp4, Interview")
    });
    app.picture("export-missing");
    app.press("Show all");
    app.until("the list", |app| app.says(long));
    app.picture("export-missing-list");
    let found = place.path().join("card");
    fs::create_dir(&found).unwrap();
    for name in names {
        fs::copy(place.path().join("shot.mp4"), found.join(name)).unwrap();
    }
    let at = app.place("Missing files");
    app.tell(json!({ "do": "drop", "x": at.0, "y": at.1, "paths": [found] }));
    app.until("back in the export", |app| {
        app.says("Whole timeline") && !app.says("files are missing")
    });
    app.picture("export-found");
}

fn drop_on_the_viewer(app: &mut App, files: &[&std::path::Path]) {
    let at = app.place("Viewer");
    app.tell(json!({ "do": "drop", "x": at.0, "y": at.1, "paths": files }));
}

fn toast(app: &mut App) -> String {
    app.state()["toast"]
        .as_str()
        .unwrap_or_default()
        .to_string()
}

fn go_to_welcome(app: &mut App) {
    app.key("cmd+w");
    app.until("closed", |app| app.state()["project"].is_null());
}

#[test]
fn a_message_goes_with_its_project_and_with_its_cause() {
    let place = Place::new();
    let mut app = place.with_clip(2);
    let broken = place.path().join("broken.mp4");
    fs::write(&broken, "no film at all").unwrap();
    let empty = place.path().join("empty.mov");
    fs::write(&empty, "").unwrap();

    drop_on_the_viewer(&mut app, &[&broken]);
    app.until("the message", |app| toast(app).starts_with("broken.mp4"));
    assert_eq!(
        toast(&mut app),
        "broken.mp4 wasn't added. The file couldn't be read: it may be damaged or not finished."
    );
    go_to_welcome(&mut app);
    assert_eq!(toast(&mut app), "");
    app.press("Continue");
    app.until("open again", |app| app.state()["project"]["name"] == "Film");
    assert_eq!(toast(&mut app), "");

    drop_on_the_viewer(&mut app, &[&empty]);
    app.until("the next message", |app| {
        toast(app) == "empty.mov wasn't added. The file couldn't be read: it's empty."
    });
    let good = place.clip("other.mp4", 1);
    import(&mut app, &[&good]);
    app.until("no message", |app| toast(app).is_empty());
}

#[test]
fn photos_of_a_phone_have_pictures_and_names_that_differ() {
    let place = Place::new();
    let photo = place.path().join("IMG_0042.jpg");
    let picture = [
        "-f",
        "lavfi",
        "-i",
        "testsrc2=s=2016x1512",
        "-frames:v",
        "1",
    ];
    make(&picture, &photo);
    let of_phone = place.path().join("IMG_0042.HEIC");
    let made = std::process::Command::new("sips")
        .args(["-s", "format", "heic"])
        .arg(&photo)
        .arg("--out")
        .arg(&of_phone)
        .output();
    assert!(made.unwrap().status.success());

    let mut app = place.open();
    drop_on_the_viewer(&mut app, &[&photo, &of_phone]);
    app.until("both", |_| {
        place.saved()["media"].as_array().map(Vec::len) == Some(2)
    });
    let saved = place.saved();
    let names = [0, 1].map(|at| saved["media"][at]["name"].clone());
    assert_eq!(names, [json!("IMG 0042"), json!("IMG_0042.HEIC")]);
    let posters = place.film().join(".cache/thumbs");
    app.until("their pictures", |_| {
        fs::read_dir(&posters).is_ok_and(|made| made.count() == 2)
    });
    app.wait();
    app.picture("photos-of-a-phone");
    let photo = app.place("IMG_0042.HEIC");
    let lane = app.on_lane("V1", 10.0);
    app.drag(photo, lane, "");
    app.until("on the timeline", |app| clips(app, "V1").len() == 1);
    app.wait();
    app.picture("photo-on-the-timeline");
}

#[test]
fn a_change_by_another_app_is_told_with_what_it_did() {
    let place = Place::new();
    let mut app = place.with_clip(2);
    let mut saved = place.saved();
    saved["name"] = json!("Film by hand");
    let text = serde_json::to_string_pretty(&saved).unwrap();
    fs::write(place.film().join("project.json"), text).unwrap();
    app.until("the news", |app| {
        let toast = app.state()["toast"].clone();
        toast
            .as_str()
            .is_some_and(|toast| toast.contains("changed this project"))
    });
    app.press("See what");
    app.picture("outside-change");
    assert_eq!(app.state()["project"]["name"], "Film by hand");
    assert_eq!(clips(&mut app, "V1").len(), 1);
}

#[test]
fn leaving_names_a_message_that_was_not_sent() {
    let mut app = App::film();
    let at = field(&mut app);
    app.click(at);
    app.write("Make it shorter");
    app.key("cmd+w");
    app.until("the question", |app| {
        app.says("A message to the agent isn't sent. It won't be kept")
    });
    app.picture("leave-unsent");
    app.press("Discard and leave");
    app.until("closed", |app| app.state()["project"].is_null());
}

#[test]
fn leaving_asks_only_when_something_would_be_lost() {
    let mut app = App::start(&["--sample", "film", "--fault", "save"]);
    let title = app.state()["lanes"][0]["clips"][0].clone();
    let at = app.on_lane("V2", title["start"].as_f64().unwrap() + 30.0);
    app.click(at);
    app.key("delete");
    app.until("the trouble", |app| {
        app.says("Not saved. The disk is full.")
    });
    app.key("cmd+w");
    app.until("the question", |app| app.says("Leave this project?"));
    app.picture("leave");
    app.press("Cancel");
    assert!(!app.state()["project"].is_null());
    app.key("cmd+w");
    app.press("Save");
    app.until("closed", |app| app.state()["project"].is_null());
}

#[test]
fn a_project_opens_in_the_window_that_has_it_else_in_a_new_one() {
    let place = Place::new();
    let mut app = place.open();
    let dir = place.film().display().to_string();
    app.tell(json!({ "do": "open", "path": dir }));
    app.wait();
    assert_eq!(app.tell(json!({ "do": "windows" })), json!(1));

    let clip = place.clip("shot.mp4", 1);
    import(&mut app, &[&clip]);
    let other = place.path().join("Other.uncut");
    copy_project(&place.film(), &other);
    app.tell(json!({ "do": "open", "path": other }));
    app.until("a second window", |app| {
        app.tell(json!({ "do": "windows" })) == json!(2)
    });
    app.until("the other film", |app| {
        app.state()["project"]["dir"] == json!(other)
    });
}

fn copy_project(from: &std::path::Path, to: &std::path::Path) {
    fs::create_dir(to).unwrap();
    fs::copy(from.join("project.json"), to.join("project.json")).unwrap();
}

#[test]
fn a_paste_into_another_project_takes_what_it_can_and_says_what_stays() {
    let place = Place::new();
    assert!(place.with_clip(3).quit());
    let mut project = place.saved();
    let other = place.path().join("Other.uncut");
    fs::create_dir(&other).unwrap();
    let mut empty = project.clone();
    empty["name"] = json!("Other");
    empty["media"] = json!([]);
    empty["tracks"] = json!([
        { "id": "main", "kind": "video", "role": "main", "name": "Main", "items": [] },
    ]);
    fs::write(other.join("project.json"), empty.to_string()).unwrap();
    let tracks = project["tracks"].as_array_mut().unwrap();
    let above = json!([
        { "id": "over", "kind": "text", "name": "Over", "items": [
            { "id": "words", "type": "text", "text": "Day four", "start": 0, "duration": 60 },
        ] },
        { "id": "drawn", "kind": "video", "name": "Drawn", "items": [
            { "id": "old", "type": "graphic", "src": "graphics/panel.html", "start": 30, "duration": 30 },
        ] },
    ]);
    tracks.splice(0..0, above.as_array().unwrap().clone());
    fs::write(place.film().join("project.json"), project.to_string()).unwrap();

    let mut app = place.open();
    let title = app.on_lane("V3", 20.0);
    app.click(title);
    app.key("cmd+a");
    app.key("cmd+c");
    app.tell(json!({ "do": "open", "path": other }));
    app.until("the other project", |app| {
        app.state()["project"]["dir"] == json!(other)
    });
    app.key("cmd+v");
    app.until("said", |app| {
        app.says(
            "Pasted without “Graphic: panel.html”. It works only in the project it comes from.",
        )
    });
    app.until("the picture", crate::real::has_picture);
    app.until("no trouble", |app| !app.says("the file is missing"));
    app.picture("pasted-across");
    let saved = || {
        let text = fs::read_to_string(other.join("project.json")).unwrap();
        serde_json::from_str::<Value>(&text).unwrap()
    };
    app.until("saved", |_| saved()["media"][0].is_object());
    let film = place.film();
    let path = saved()["media"][0]["path"].as_str().unwrap().to_owned();
    assert!(
        film.join(&path).is_file() && path.starts_with('/'),
        "{path}"
    );
    app.key("cmd+z");
    app.until("one step back", |_| saved()["media"] == json!([]));
}

#[test]
fn a_name_has_at_most_a_hundred_letters() {
    let place = Place::new();
    let mut app = place.open();
    app.press("Project");
    app.press("Rename");
    app.write(&"long ".repeat(30));
    app.key("return");
    app.until("renamed", |_| place.saved()["name"] != "Film");
    let name = place.saved()["name"].clone();
    assert_eq!(
        name.as_str().map(|name| name.chars().count() <= 100),
        Some(true)
    );
    assert_eq!(app.state()["trouble"], Value::Null);
    app.until("the name in the Window menu", |app| {
        let menu = app.tell(json!({ "do": "windowMenu" }));
        menu.as_array().unwrap().contains(&name)
    });
}

fn recents(app: &mut App) -> Vec<String> {
    let menus = app.tell(json!({ "do": "menus" }));
    let file = menus
        .as_array()
        .unwrap()
        .iter()
        .find(|menu| menu["name"] == "File");
    let mut items = file.unwrap()["items"].as_array().unwrap().iter();
    let recent = items.find(|item| item["name"] == "Open Recent").unwrap();
    let recent = recent["items"].as_array().unwrap().iter();
    recent
        .map(|item| item["name"].as_str().unwrap().to_string())
        .collect()
}

#[test]
fn the_start_page_tells_projects_apart_and_takes_a_paste() {
    let place = Place::new();
    let mut app = place.with_footage("testsrc2=s=400x400:r=30:d=4");
    app.press("Titles");
    let search = app.place("Search titles");
    app.click(search);
    app.write("arrow");
    go_to_welcome(&mut app);
    let other = place.path().join("Second/Film.uncut");
    fs::create_dir(other.parent().unwrap()).unwrap();
    let copied = Command::new("cp")
        .arg("-R")
        .args([place.film(), other.clone()])
        .status();
    assert!(copied.unwrap().success());
    app.tell(json!({ "do": "open", "path": other }));
    app.until("the other film", |app| !app.state()["project"].is_null());
    let search = app.find_role("AXTextField", "Search titles");
    assert_eq!(search["value"].as_str().unwrap_or_default(), "");
    go_to_welcome(&mut app);
    app.until("both in the menu", |app| recents(app).len() == 2);
    let names = recents(&mut app);
    assert!(
        names[0].starts_with("Film, in ") && names[0].ends_with("Second"),
        "{names:?}"
    );
    assert!(
        names[1].starts_with("Film, in ") && names[1] != names[0],
        "{names:?}"
    );

    app.tell(json!({ "do": "paste", "paths": [place.path().join("shot.mp4")] }));
    app.until("the footage", |app| app.find("Remove shot.mp4").is_some());
    app.picture("welcome-pasted");
    app.resize(960, 640);
    app.picture("welcome-pasted-960");
}

#[test]
fn files_copied_in_finder_are_pasted_into_the_library() {
    let place = Place::new();
    let mut app = place.open();
    let clip = place.clip("shot.mp4", 1);
    app.tell(json!({ "do": "paste", "paths": [clip], "outside": true }));
    app.until("in the project", |_| {
        place.saved()["media"][0]["name"] == "shot.mp4"
    });
}
