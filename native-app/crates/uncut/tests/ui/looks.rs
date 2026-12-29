//! Pictures of every state for a person to look at, saved where `UNCUT_PICTURES` says, with
//! `--ignored looks`.

use image::{RgbaImage, imageops};

use crate::app::App;

#[test]
#[ignore = "draws pictures to look at"]
fn the_views_at_their_usual_size() {
    let mut app = App::film();
    app.key("end");
    for _ in 0..5 {
        app.key("shift+left");
    }
    let at = app.on_lane("V1", 560.0);
    app.click(at);
    app.picture("edit");
    app.key("alt+cmd+3");
    app.picture("timeline");
    app.key("alt+cmd+1");
    app.picture("chat");
    app.key("alt+cmd+2");
    app.key("cmd+e");
    app.picture("export");
    assert_eq!(app.state()["sheet"], true);
}

#[test]
#[ignore = "draws pictures to look at"]
fn the_views_in_the_smallest_window() {
    let mut app = App::film();
    let at = app.on_lane("V1", 150.0);
    app.click(at);
    app.resize(960, 600);
    app.picture("edit-small");
    app.key("alt+cmd+3");
    app.picture("timeline-small");
    app.key("alt+cmd+1");
    app.picture("chat-small");
    assert_eq!(app.state()["window"], serde_json::json!([960.0, 600.0]));
}

#[test]
#[ignore = "draws pictures to look at"]
fn the_welcome_screen_in_three_sizes() {
    let mut app = App::start(&["--sample", "welcome", "--size", "1440x900"]);
    app.picture("welcome-large");
    app.resize(1000, 720);
    app.picture("welcome");
    app.resize(760, 560);
    app.picture("welcome-small");
    assert!(app.find("New project").is_some());
}

#[test]
#[ignore = "draws pictures to look at"]
fn menus_and_hints_lie_over_the_panels() {
    let mut app = App::film();
    let at = app.on_lane("V1", 150.0);
    app.click(at);
    app.right_click(at);
    app.picture("menu");
    app.key("escape");
    app.press("Project");
    app.picture("project-menu");
    app.key("escape");
    let undo = app.place("Undo");
    app.pointer("move", undo, 0, "");
    std::thread::sleep(std::time::Duration::from_millis(700));
    app.picture("hint");
    let head = app.place("V1, Footage");
    app.pointer("move", head, 0, "");
    app.picture("head");
    assert_eq!(app.state()["covered"], false);
}

/// The sheet's own pixels, without its round corners.
fn sheet(app: &mut App) -> RgbaImage {
    const CORNER: f64 = 14.0;
    let place = app.find_role("AXWindow", "Export");
    let window = app.state()["window"][0].as_f64().unwrap();
    let pixels = app.pixels();
    assert!(pixels.pixels().all(|pixel| pixel.0[3] == 255));
    let scale = f64::from(pixels.width()) / window;
    let side =
        |name: &str, corner: f64| ((place[name].as_f64().unwrap() + corner) * scale).round() as u32;
    let (x, y) = (side("x", CORNER), side("y", CORNER));
    let (width, height) = (side("width", -2.0 * CORNER), side("height", -2.0 * CORNER));
    assert!(width > 800 && height > 400, "{place}");
    imageops::crop_imm(&pixels, x, y, width, height).to_image()
}

#[test]
fn nothing_from_below_shows_through_a_sheet() {
    let mut app = App::film();
    app.key("cmd+e");
    let over_the_viewer = sheet(&mut app);
    app.key("escape");
    app.key("alt+cmd+3");
    app.key("cmd+e");
    assert!(
        over_the_viewer == sheet(&mut app),
        "the sheet changes with what is below"
    );
}
