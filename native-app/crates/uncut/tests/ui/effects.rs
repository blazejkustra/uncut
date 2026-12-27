//! The Effects section: tiles from the user's own clips, put on by a click or a drag.

use serde_json::{Value, json};

use crate::app::{App, At, middle};
use crate::real::{clips, import};
use crate::studio::{NARROW, Studio};

fn effects(studio: &Studio) -> Vec<Value> {
    let saved = studio.place.saved();
    let tracks = saved["tracks"].as_array().cloned().unwrap_or_default();
    let items = tracks.iter().flat_map(|track| track["items"].as_array());
    let effects = items
        .flatten()
        .flat_map(|item| item["effects"].as_array().cloned().unwrap_or_default());
    effects.collect()
}

/// The menu lies over headings of the same names.
fn show_group(app: &mut App, shown: &str, group: &str) {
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
    app.press("Add first.mp4 at the playhead");
    app.wait();
    app.key("end");
    app.press("Add second.mp4 at the playhead");
    app.wait();
    app.press("Effects");
    app.wait();
    app.picture("effects");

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
