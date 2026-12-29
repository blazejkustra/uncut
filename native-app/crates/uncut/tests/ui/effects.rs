//! The Effects section: tiles from the user's own clips, put on by a click or a drag.

use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use crate::app::{App, At, middle};
use crate::real::{clips, import};
use crate::studio::{NARROW, Studio};

pub fn effects(studio: &Studio) -> Vec<Value> {
    let saved = studio.place.saved();
    let tracks = saved["tracks"].as_array().cloned().unwrap_or_default();
    let items = tracks.iter().flat_map(|track| track["items"].as_array());
    let effects = items
        .flatten()
        .flat_map(|item| item["effects"].as_array().cloned().unwrap_or_default());
    effects.collect()
}

/// The menu lies over headings of the same names.
pub fn show_group(app: &mut App, shown: &str, group: &str) {
    app.press(&format!("Section, {shown}"));
    let tree = app.tree();
    let named = |node: &&Value| {
        let role = node["role"].as_str().unwrap_or_default();
        node["name"] == group && role.starts_with("AXMenuItem")
    };
    let entry = tree.iter().find(named).expect(group);
    app.click(middle(entry));
    app.wait();
}

#[test]
fn effects_go_on_by_a_click_and_by_a_drag() {
    let studio = Studio::new(&json!([]));
    let mut app = studio.open();
    let first = studio.place.clip("first.mp4", 3);
    let second = studio.place.clip("second.mp4", 3);
    import(&mut app, &[&first, &second]);
    app.press("Add first.mp4 to the end of the main track");
    app.wait();
    app.key("end");
    app.press("Add second.mp4 to the end of the main track");
    app.wait();
    app.press("Effects");
    app.wait();
    app.picture("effects");

    app.press("Fit the project");
    let clip = app.on_lane("V1", 30.0);
    app.click(clip);
    show_group(&mut app, "All effects", "Looks");
    app.press("Warm");
    app.until("the look", |_| {
        effects(&studio)
            .iter()
            .any(|it| it["params"]["look"] == "warm")
    });
    app.picture("effects-looks");
    app.press("Warm");
    app.until("no look", |_| effects(&studio).is_empty());

    show_group(&mut app, "Looks", "Shaders");
    let ripple = app.place("Ripple");
    app.pull(ripple, clip, "");
    app.picture_now("effects-drag");
    app.pointer("up", clip, 1, "");
    app.until("the shader", |_| {
        effects(&studio)
            .iter()
            .any(|it| it["params"]["name"] == "Ripple")
    });

    show_group(&mut app, "Shaders", "Transitions");
    app.picture("effects-transitions");
    let push = app.place("Push");
    app.pointer("move", push, 0, "");
    app.picture("effects-hover");
    let cut = clips(&mut app, "V1")[1]["start"].as_f64().unwrap();
    let cut = app.on_lane("V1", cut);
    let dip = app.place("Dip to black");
    app.pull(dip, At(cut.0 + 6.0, cut.1), "");
    app.picture_now("effects-cut-drag");
    app.pointer("up", At(cut.0 + 6.0, cut.1), 1, "");
    app.wait();
    app.picture("effects-on-cut");
    assert_eq!(
        clips(&mut app, "V1")[1]["transition"][0],
        "transition.dip-to-black"
    );
    let (width, height) = NARROW.split_once('x').unwrap();
    app.resize(width.parse().unwrap(), height.parse().unwrap());
    app.picture("effects-narrow");
}

/// Red and green change places.
fn swapping(folder: &Path) -> PathBuf {
    let mut lines = vec!["LUT_3D_SIZE 2".to_string()];
    for place in 0..8 {
        let (red, green, blue) = (place & 1, place >> 1 & 1, place >> 2);
        lines.push(format!("{green} {red} {blue}"));
    }
    let file = folder.join("Swapped.cube");
    std::fs::write(&file, lines.join("\n")).unwrap();
    file
}

#[test]
fn a_cube_file_becomes_a_look() {
    let studio = Studio::new(&json!([]));
    let mut app = studio.open();
    let clip = studio.place.clip("first.mp4", 3);
    import(&mut app, &[&clip]);
    app.press("Add first.mp4 to the end of the main track");
    app.press("Effects");
    let folder = tempfile::tempdir().unwrap();
    let viewer = app.place("Viewer");
    let files = [swapping(folder.path())];
    app.tell(json!({ "do": "drop", "x": viewer.0, "y": viewer.1, "paths": files }));
    app.until("the look", |app| app.says_now("Swapped"));
    show_group(&mut app, "All effects", "Looks");
    app.press("Swapped");
    app.until("the look on the clip", |_| {
        let id = studio.place.saved()["luts"][0]["id"].clone();
        !id.is_null() && effects(&studio).iter().any(|it| it["params"]["look"] == id)
    });
    app.picture("effects-lut");
}
