//! Views, panels, dividers and the transport.

use serde_json::Value;

use crate::app::{App, At};
use crate::real::Place;

fn panel(state: &Value, name: &str) -> f64 {
    state["panels"][name].as_f64().unwrap()
}

#[test]
fn views_keep_their_own_panels() {
    let mut app = App::film();
    assert_eq!(app.state()["view"], "Edit");
    app.key("shift+cmd+l");
    assert_eq!(panel(&app.state(), "library"), 0.0);
    app.key("alt+cmd+3");
    let state = app.state();
    assert_eq!(state["view"], "Timeline");
    assert_eq!(panel(&state, "library"), 296.0);
    assert_eq!(panel(&state, "inspector"), 296.0);
    assert_eq!(panel(&state, "timeline"), 544.0);
    app.key("alt+cmd+2");
    let state = app.state();
    assert_eq!(panel(&state, "library"), 0.0);
    assert_eq!(panel(&state, "timeline"), 308.0);
    app.key("shift+cmd+f");
    let state = app.state();
    assert_eq!(state["view"], "Chat");
    assert_eq!(panel(&state, "timeline"), 56.0);
    app.key("shift+cmd+f");
    assert_eq!(app.state()["view"], "Edit");
}

fn right_edge(app: &mut App, name: &str) -> f64 {
    let node = app.find(name).unwrap_or_else(|| panic!("no {name:?}"));
    node["x"].as_f64().unwrap() + node["width"].as_f64().unwrap()
}

fn pull_to(app: &mut App, divider: &str, across: f64, down: f64) {
    let at = app.place(divider);
    app.drag(at, At(at.0 + across, at.1 + down), "");
}

#[test]
fn dividers_stop_at_their_limits_and_a_double_click_resets_them() {
    let mut app = App::start(&["--sample", "film", "--size", "1440x1200"]);
    let limits = [
        ("Library width", "library", (180.0, 560.0, 296.0), 1.0),
        ("Inspector width", "inspector", (240.0, 560.0, 296.0), -1.0),
        ("Chat width", "chat", (240.0, 560.0, 360.0), -1.0),
    ];
    let farthest = [
        ("Brand", 180.0),
        ("Canvas, Landscape, 1920 × 1080", 1080.0),
        ("Send", 1440.0),
    ];
    for ((divider, name, sizes, larger), (farthest, edge)) in limits.into_iter().zip(farthest) {
        let (least, most, usual) = sizes;
        if app.find(divider).is_none() {
            app.key("shift+cmd+l");
            app.press("Inspector");
        }
        pull_to(&mut app, divider, 600.0 * larger, 0.0);
        assert_eq!(panel(&app.state(), name), most);
        app.picture(&format!("layout-{name}-most"));
        pull_to(&mut app, divider, -600.0 * larger, 0.0);
        assert_eq!(panel(&app.state(), name), least);
        app.picture(&format!("layout-{name}-least"));
        assert!(right_edge(&mut app, farthest) <= edge, "{farthest}");
        let at = app.place(divider);
        app.double_click(at);
        assert_eq!(panel(&app.state(), name), usual);
    }
    pull_to(&mut app, "Timeline height", 0.0, -1000.0);
    assert_eq!(panel(&app.state(), "timeline"), 900.0);
    app.picture("layout-timeline-most");
    pull_to(&mut app, "Timeline height", 0.0, 1000.0);
    assert_eq!(panel(&app.state(), "timeline"), 120.0);
    app.picture("layout-timeline-least");
    let at = app.place("Timeline height");
    app.double_click(at);
    assert_eq!(panel(&app.state(), "timeline"), 308.0);
}

#[test]
fn sizes_and_closed_panels_are_there_after_a_restart() {
    let place = Place::new();
    let mut app = place.open();
    app.key("alt+cmd+2");
    pull_to(&mut app, "Library width", 64.0, 0.0);
    pull_to(&mut app, "Timeline height", 0.0, -40.0);
    app.key("alt+cmd+3");
    app.key("shift+cmd+l");
    let sizes = |app: &mut App| {
        let state = app.state();
        ["library", "inspector", "chat", "timeline"].map(|name| panel(&state, name))
    };
    let tall = sizes(&mut app);
    app.until("written down", |_| {
        let kept = std::fs::read_to_string(place.data().join("ui.json"));
        kept.is_ok_and(|kept| kept.contains("360"))
    });
    assert!(app.quit());
    let mut app = place.open();
    assert_eq!(app.state()["view"], "Timeline");
    assert_eq!(sizes(&mut app), tall);
    app.key("alt+cmd+2");
    let edit = sizes(&mut app);
    assert_eq!((edit[0], edit[3]), (360.0, 348.0));
}

#[test]
fn a_narrow_window_shows_the_library_over_the_viewer() {
    let mut app = App::film();
    app.resize(1100, 700);
    let state = app.state();
    assert_eq!(state["panels"]["drawer"], true);
    app.picture("drawer");
    app.key("escape");
    assert_eq!(panel(&app.state(), "library"), 0.0);
}

const LEAST_IMPORTANT_FIRST: [&str; 10] = [
    "Canvas 1920\u{d7}1080, 30 fps",
    "End time",
    "Go to start",
    "Go to end",
    "Previous edit",
    "Next edit",
    "Move the picture about",
    "Back one frame",
    "Forward one frame",
    "Point the agent at a part of the picture",
];
const ALWAYS: [&str; 5] = [
    "Time",
    "Play",
    "Preview volume",
    "Preview size",
    "Full screen",
];

/// The controls that show, which lie in the viewer without touching each other.
fn transport(app: &mut App) -> Vec<&'static str> {
    let tree = app.tree();
    let find = |name: &str| tree.iter().find(|node| node["name"] == name);
    let edges = |node: &Value| {
        let left = node["x"].as_f64().unwrap();
        (left, left + node["width"].as_f64().unwrap())
    };
    let viewer = edges(find("Viewer").unwrap());
    let all = LEAST_IMPORTANT_FIRST.into_iter().chain(ALWAYS);
    let shown: Vec<_> = all.filter(|name| find(name).is_some()).collect();
    let mut places: Vec<_> = shown
        .iter()
        .map(|name| edges(find(name).unwrap()))
        .collect();
    places.sort_by(|a, b| a.0.total_cmp(&b.0));
    assert!(places[0].0 >= viewer.0, "{places:?} in {viewer:?}");
    assert!(
        places.last().unwrap().1 <= viewer.1,
        "{places:?} in {viewer:?}"
    );
    for pair in places.windows(2) {
        assert!(pair[0].1 <= pair[1].0 + 0.5, "{pair:?} of {shown:?}");
    }
    shown
}

fn is_there(shown: &[&str], count_missing: usize) -> bool {
    let kept = &LEAST_IMPORTANT_FIRST[count_missing..];
    shown.len() == kept.len() + ALWAYS.len() && kept.iter().all(|name| shown.contains(name))
}

#[test]
fn a_narrow_transport_goes_without_the_least_important_first() {
    let mut app = App::film();
    app.key("shift+cmd+l");
    let shown = transport(&mut app);
    assert!(is_there(&shown, 0), "{shown:?}");
    app.picture("transport-wide");
    app.key("shift+cmd+l");
    let shown = transport(&mut app);
    assert!(is_there(&shown, 1), "{shown:?}");
    app.picture("transport-usual");
    app.resize(960, 640);
    app.press("Library");
    let shown = transport(&mut app);
    assert!(shown.contains(&"Back one frame"), "{shown:?}");
    app.picture("transport-small");
    pull_to(&mut app, "Library width", 300.0, 0.0);
    assert_eq!(panel(&app.state(), "library"), 560.0);
    let shown = transport(&mut app);
    assert!(ALWAYS.iter().all(|name| shown.contains(name)), "{shown:?}");
    assert!(shown.contains(&LEAST_IMPORTANT_FIRST[9]), "{shown:?}");
    app.picture("transport-narrowest");
}

#[test]
fn every_control_of_the_transport_works() {
    let mut app = App::film();
    app.press("Next edit");
    assert_eq!(app.number("frame"), 105.0);
    app.press("Forward one frame");
    assert_eq!(app.number("frame"), 106.0);
    app.press("Back one frame");
    app.press("Previous edit");
    assert_eq!(app.number("frame"), 0.0);
    app.press("Go to end");
    let end = app.number("shownEnd");
    assert_eq!(app.number("frame"), end);
    app.press("Go to start");
    assert_eq!(app.number("frame"), 0.0);
    app.press("Time");
    app.key("cmd+a");
    app.write("0:03");
    app.key("return");
    assert_eq!(app.number("frame"), 90.0);

    app.press("Move the picture about");
    assert_eq!(app.state()["tool"], "Hand");
    let at = app.place("Viewer");
    let corner = app.pixels().get_pixel(700, 200).0;
    app.drag(at, At(at.0 + 160.0, at.1 + 120.0), "");
    assert_ne!(app.pixels().get_pixel(700, 200).0, corner, "it moved");
    app.picture("transport-hand");
    app.press("Move the picture about");
    assert_eq!(app.state()["tool"], "Select");
    app.press("Preview size");
    app.press("Fit");
    assert_eq!(app.pixels().get_pixel(700, 200).0, corner, "it fits again");

    app.press("Point the agent at a part of the picture");
    app.drag(
        At(at.0 - 60.0, at.1 - 60.0),
        At(at.0 + 60.0, at.1 + 60.0),
        "",
    );
    app.picture("transport-area");
    app.key("escape");
    app.press("Full screen");
    assert_eq!(app.state()["full"], true);
    app.key("escape");
    assert_eq!(app.state()["full"], false);
}

#[test]
fn control_tab_walks_through_the_panels() {
    let mut app = App::film();
    let mut seen = Vec::new();
    for _ in 0..4 {
        app.key("ctrl+tab");
        let tree = app.tree();
        let focused = tree.iter().rfind(|node| node["focused"] == true);
        seen.extend(focused.and_then(|node| node["name"].as_str().map(str::to_string)));
    }
    assert_eq!(seen, ["Library", "Viewer", "Chat", "Timeline"]);
}

#[test]
fn the_words_of_an_empty_chat_leave_room_for_what_is_missing() {
    let place = crate::real::Place::new();
    let mut app = place.with_clip(1);
    app.resize(800, 500);
    app.until("a small window", |app| app.says("Say what should change"));
    app.picture("chat-in-a-small-window");
}
