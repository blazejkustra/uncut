//! What the interface costs, printed with `--nocapture`. Limits hold for the release build.

use serde_json::{Value, json};

use crate::app::{App, At};

const IS_FAST: bool = cfg!(not(debug_assertions));

#[test]
fn a_frame_of_two_thousand_items_is_quick() {
    let mut app = large();
    let at = app.on_lane("V1", 10.0);
    let whole = quickest(&mut app, at, -3);
    println!("the whole project: {whole}");
    app.picture("large");
    for _ in 0..4 {
        app.key("cmd+=");
    }
    let closer = quickest(&mut app, at, -9);
    println!("closer: {closer}");
    app.picture("large-closer");
    for frames in [&whole, &closer] {
        let draws = |at: &str| frames[at]["timeline"].as_u64().unwrap();
        assert!(draws("after") - draws("before") >= 298, "{frames}");
    }
    is_within(4.0, &whole);
    is_within(4.0, &closer);
}

/// A debug build is only looked at for what it draws, so it needs no quiet Mac.
fn large() -> App {
    match IS_FAST {
        true => App::start_alone(&["--sample", "large"]),
        false => App::start(&["--sample", "large"]),
    }
}

/// Other programs on the Mac only ever make a frame slower, so the best of three runs is the
/// nearest to what the window costs.
fn quickest(app: &mut App, at: At, across: i32) -> Value {
    let runs = (0..3).map(|_| {
        app.tell(json!({
            "do": "frames", "count": 300, "x": at.0, "y": at.1, "across": across,
        }))
    });
    let p95 = |run: &Value| run["p95_ms"].as_f64().unwrap();
    runs.min_by(|a, b| p95(a).total_cmp(&p95(b))).unwrap()
}

fn is_within(limit: f64, frames: &Value) {
    if IS_FAST {
        assert!(frames["p95_ms"].as_f64().unwrap() < limit, "{frames}");
    }
}

#[test]
fn nothing_is_drawn_while_nothing_happens() {
    let mut app = App::film();
    rests(&mut app, "the editor");
}

/// Reading names turns VoiceOver's tree on, which costs more in every frame. So the first window
/// finds where the menu is, and the second one is measured without the tree.
#[test]
fn open_lanes_of_keys_keep_the_timeline_quick() {
    let mut spoken = closer();
    let tracks = spoken.tree();
    let mut heads = tracks.iter().filter_map(|it| it["name"].as_str());
    let head = heads.rfind(|it| it.starts_with("V1, ")).unwrap();
    let mut places = Vec::new();
    for curve in ["Scale", "Opacity"] {
        for name in [head, "Keys", curve] {
            let at = spoken.place(name);
            go(&mut spoken, name == head, at);
            places.push((name == head, at));
        }
    }
    let while_spoken = scroll_keys(&mut spoken);
    println!("two lanes of keys with VoiceOver: {while_spoken}");
    drop(spoken);

    let mut app = closer();
    for (is_head, at) in places {
        go(&mut app, is_head, at);
    }
    let frames = scroll_keys(&mut app);
    println!("two lanes of keys: {frames}");
    app.picture("large-keys");
    is_within(4.0, &frames);
    is_within(8.0, &while_spoken);
}

fn closer() -> App {
    let mut app = large();
    for _ in 0..4 {
        app.key("cmd+=");
    }
    app
}

/// "Keys" shows on a head only under the pointer.
fn go(app: &mut App, is_head: bool, at: At) {
    match is_head {
        true => app.pointer("move", at, 0, ""),
        false => app.click(at),
    }
    app.wait();
}

fn scroll_keys(app: &mut App) -> Value {
    let count = app.state()["curves"].as_array().unwrap().len();
    assert_eq!(count, 2);
    let at = app.on_lane("V1", 10.0);
    quickest(app, at, -9)
}

#[test]
fn every_panel_open_costs_nothing_at_rest() {
    let mut app = App::film();
    app.key("cmd+shift+i");
    app.press("Mixer");
    app.press("Add an effect to Voice");
    app.press("Voice preset, EQ and compressor");
    app.press("EQ on Voice");
    rests(&mut app, "library, Inspector, chat, Mixer and EQ");
    app.picture("every-panel");
    app.key("escape");
    app.key("cmd+,");
    app.press("Shortcuts");
    rests(&mut app, "Settings");
}

/// The pointer leaves for the title bar, or the button under it would still show its name.
fn rests(app: &mut App, what: &str) {
    app.pointer("move", At(500.0, 15.0), 0, "");
    app.wait();
    let seconds = if IS_FAST { 60.0 } else { 3.0 };
    let rest = app.rests(seconds);
    println!("{what} at rest: {rest}");
    if IS_FAST {
        assert!(rest["percent_of_a_core"].as_f64().unwrap() < 0.3, "{rest}");
    }
}
