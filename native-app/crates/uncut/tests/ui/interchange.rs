//! A timeline goes to another editor, and one of another editor comes in.

use std::fs;

use serde_json::{Value, json};

use crate::app::App;
use crate::real::{Place, clips};

fn pick(app: &mut App, select: &str, choice: &str) {
    app.press(select);
    app.press(choice);
}

fn toast(app: &mut App) -> String {
    let toast = app.state()["toast"].clone();
    toast.as_str().unwrap_or_default().to_string()
}

fn main_items(project: &mut Value) -> &mut Vec<Value> {
    let tracks = project["tracks"].as_array_mut().unwrap();
    let main = tracks.iter_mut().find(|track| track["role"] == "main");
    main.unwrap()["items"].as_array_mut().unwrap()
}

#[test]
fn a_timeline_is_written_for_another_editor_with_what_it_leaves_out() {
    let place = Place::new();
    assert!(place.with_clip(2).quit());
    let mut project = place.saved();
    let clip = &mut main_items(&mut project)[0];
    clip["speed"] = json!(2);
    clip["duration"] = json!(30);
    clip["animation"] = json!({ "in": { "module": "move.pop", "duration": 10 } });
    clip["transform"] = json!({ "scale": 0.5 });
    fs::write(place.film().join("project.json"), project.to_string()).unwrap();
    let mut app = place.open();
    app.press("Export");
    pick(&mut app, "For another editor, None", ".fcpxml");
    app.press("Write the timeline file");
    app.until("written", |app| toast(app) == "Film.fcpxml is written");
    assert!(app.says("Film.fcpxml is written. Not everything carried over."));
    app.picture("interchange-written");
    app.press("Write the timeline file");
    app.until("refused", |app| {
        app.says("Film.fcpxml already exists in that folder.")
    });
    app.press("Replace it");
    app.until("replaced", |app| app.says("See all"));
    app.press("See all");
    app.picture("interchange-left-out");
}

#[test]
fn a_timeline_of_another_editor_is_built_in_an_empty_project() {
    let place = Place::new();
    let clip = place.clip("shot.mp4", 2);
    let gone = place.path().join("gone.mov");
    let cut = place.path().join("cut.fcpxml");
    let text = format!(
        r#"<fcpxml version="1.11"><resources>
<format id="r1" frameDuration="1/25s" width="1280" height="720"/>
<asset id="a1" start="0s"><media-rep kind="original-media" src="file://{}"/></asset>
<asset id="a2" start="0s"><media-rep kind="original-media" src="file://{}"/></asset>
</resources><library><event><project name="Cut"><sequence format="r1"><spine>
<asset-clip ref="a1" name="Shot" offset="0s" start="10/25s" duration="1s">
<title name="Hello" lane="1" offset="15/25s" duration="10/25s"><text><text-style ref="t1">Hello</text-style></text></title>
</asset-clip>
<asset-clip ref="a2" name="Gone" offset="1s" duration="2s"/>
</spine></sequence></project></event></library></fcpxml>"#,
        clip.display(),
        gone.display(),
    );
    fs::write(&cut, text).unwrap();
    let mut app = place.open();
    let at = app.place("Viewer");
    app.tell(json!({ "do": "drop", "x": at.0, "y": at.1, "paths": [cut] }));
    app.until("built", |app| clips(app, "V1").len() == 2);
    app.until("told", |app| {
        toast(app) == "cut.fcpxml is on the timeline. 1 thing didn't carry over."
    });
    app.picture("interchange-built");
    app.press("See all");
    app.until("named", |app| {
        app.says("gone.mov: The file doesn't exist. Its clips stay on the timeline, without a picture or sound, until it is back.")
    });
    app.press("Done");
    let project = place.saved();
    assert_eq!(project["canvas"]["fps"], 25);
    assert_eq!(project["canvas"]["width"], 1280);
    app.key("cmd+z");
    app.until("undone", |app| clips(app, "V1").is_empty());
}
