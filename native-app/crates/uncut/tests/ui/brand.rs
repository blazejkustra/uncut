//! A brand kit on the film, the edit kept as a template, and a skill called in the chat.

use std::fs;

use serde_json::{Value, json};

use crate::app::{App, middle};
use crate::real::Place;
use crate::studio::{Studio, are_over, asks, field, ready, say, title, until};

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

fn kit_file(place: &Place) -> String {
    fs::read_to_string(place.data().join("brand/kits/acme/kit.json")).unwrap()
}

#[test]
fn a_kit_changes_its_colours_only_when_the_user_says_so() {
    let write = |kit: Value| json!([{ "tool": "brand_write", "args": kit }]);
    let start = write(json!({
        "name": "Acme",
        "colors": [
            { "hex": "#0b1d3a", "role": "background", "name": "Navy" },
            { "hex": "#ff5a1f", "role": "accent" },
        ],
        "fonts": [{ "family": "DM Mono", "role": "headline" }],
    }));
    let change = write(json!({
        "kit": "acme",
        "colors": [
            { "hex": "#f4efe6", "role": "background", "name": "Cream" },
            { "hex": "#1f8a5b", "role": "accent" },
        ],
        "fonts": [{ "family": "Inter", "role": "headline", "weight": 700 }],
    }));
    let studio = Studio::new(&json!([start, change, change, change]));
    let place = &studio.place;
    let mut app = studio.open();
    ready(&mut app);
    say(&mut app, "Save our brand");
    until(&mut app, "a new kit without a card", are_over(1));
    say(&mut app, "Make it lighter");
    until(&mut app, "the card", asks);
    assert!(app.says("Colours now: #0b1d3a background (Navy), #ff5a1f accent"));
    assert!(app.says("Colours after: #f4efe6 background (Cream), #1f8a5b accent"));
    assert!(app.says("Fonts after: Inter for headline 700"));
    app.picture("brand-change-asked");
    app.press("Keep the kit");
    until(&mut app, "the no", are_over(2));
    assert!(app.says("Kept the kit Acme as it is"));
    assert!(kit_file(place).contains("#0b1d3a"));
    assert!(app.quit());

    let studio = studio.with("UNCUT_APPROVAL_MS", "1500");
    let place = &studio.place;
    let mut app = studio.open();
    ready(&mut app);
    say(&mut app, "Make it lighter");
    until(&mut app, "the card", asks);
    until(&mut app, "no answer", are_over(3));
    assert!(kit_file(place).contains("#0b1d3a"));
    let told = studio.results()[2].to_string();
    assert!(told.contains("The user didn't answer"), "{told}");
    app.picture("brand-change-not-answered");
    assert!(app.quit());

    let studio = studio.with("UNCUT_APPROVAL_MS", "60000");
    let mut app = studio.open();
    ready(&mut app);
    say(&mut app, "Do make it lighter");
    until(&mut app, "the card", asks);
    app.press("Apply");
    until(&mut app, "the yes", are_over(4));
    let kit = kit_file(&studio.place);
    assert!(kit.contains("#f4efe6") && kit.contains("Inter"), "{kit}");
    app.picture("brand-change-applied");
}
