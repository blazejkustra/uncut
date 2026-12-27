//! A brand kit on the film, the edit kept as a template, and a skill called in the chat.

use std::fs;

use serde_json::{Value, json};

use crate::app::{App, middle};
use crate::real::Place;
use crate::studio::{Studio, field, ready, title};

const LOGO: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 80 20"><path fill="#ff5a1f" d="M0 0h80v20H0z"/></svg>"##;

fn with_title(place: &Place) {
    let file = place.film().join("project.json");
    let mut project = place.saved();
    let tracks = project["tracks"].as_array_mut().unwrap();
    let texts = tracks.iter_mut().find(|track| track["kind"] == "text");
    let mut item = title("Hello", 0)["item"].clone();
    item["style"] = json!({ "color": "#2288ff" });
    texts.unwrap()["items"] = json!([item]);
    fs::write(file, project.to_string()).unwrap();
}

fn colour(place: &Place) -> Value {
    let project = place.saved();
    let tracks = project["tracks"].as_array().unwrap().iter();
    let mut items = tracks.flat_map(|track| track["items"].as_array().unwrap());
    let title = items.find(|item| item["id"] == "hello");
    title.map_or(Value::Null, |title| title["style"]["color"].clone())
}

fn part(app: &mut App, name: &str) {
    let radio = app.find_role("AXRadioButton", name);
    app.click(middle(&radio));
}

#[test]
fn a_kit_a_template_and_a_skill_are_used_from_the_window() {
    let studio = Studio::new(&json!([]));
    let place = &studio.place;
    with_title(place);
    let press = place.path().join("press");
    fs::create_dir(&press).unwrap();
    fs::write(press.join("acme-dark.svg"), LOGO).unwrap();

    let mut app = studio.open();
    ready(&mut app);
    app.press("Brand");
    app.press("Website, file or folder");
    app.write(press.to_str().unwrap());
    app.press("Make a kit");
    app.until("the kit's colours", |app| app.says("#FF5A1F"));
    let before = app.state()["project"]["revision"].clone();
    app.press("Apply to the edit");
    app.until("the kit on the title", |app| {
        app.state()["project"]["revision"] != before && colour(place) != "#2288ff"
    });
    app.key("cmd+z");
    app.until("the old colour", |_| colour(place) == "#2288ff");

    part(&mut app, "Templates");
    app.press("Save this edit as a template…");
    app.press("Name of the template");
    app.write("Weekly");
    app.press("Save the template");
    app.until("the template", |app| app.says("Weekly, "));
    assert!(place.data().join("templates/weekly/film.json").is_file());

    let at = field(&mut app);
    app.click(at);
    app.write("/laun");
    app.until("the skill", |app| app.says("Launch promo"));
    app.key("return");
    app.until("the skill in the message", |app| {
        app.says("Remove Launch promo")
    });
}
