//! A brand kit on the film, the edit kept as a template, and a skill called in the chat.

use std::fs;

use serde_json::{Value, json};

use crate::app::{App, middle};
use crate::properties::seek;
use crate::real::{Place, make, named};
use crate::studio::{Studio, are_over, asks, field, ready, say, title, until};

const LOGO: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 80 20"><path fill="#ff5a1f" d="M0 0h80v20H0z"/></svg>"##;

fn with_title(place: &Place) {
    let file = place.film().join("project.json");
    let mut project = place.saved();
    let tracks = project["tracks"].as_array_mut().unwrap();
    let texts = tracks.iter_mut().find(|track| track["kind"] == "text");
    let mut item = title("Hello", 0)["item"].clone();
    item["text"] = json!("Hello [[bay]]");
    item["style"] = json!({ "color": "#2288ff" });
    texts.unwrap()["items"] = json!([item]);
    fs::write(file, project.to_string()).unwrap();
}

fn texts(place: &Place) -> Vec<Value> {
    let project = place.saved();
    let tracks = project["tracks"].as_array().unwrap().iter();
    let items = tracks.flat_map(|track| track["items"].as_array().unwrap());
    items
        .map(|item| item["text"].clone())
        .filter(Value::is_string)
        .collect()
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
    app.resize(960, 640);
    app.press("Library");
    app.picture("brand-kit-960");
    app.resize(1440, 900);
    app.key("cmd+alt+l");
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
    let weekly = named(&mut app, "Weekly, ");
    app.click(weekly);
    let words = app.find_role("AXTextField", "Words at 0:00");
    assert_eq!(words["value"], "Hello bay");
    app.click(middle(&words));
    app.key("cmd+a");
    app.write("Hello harbour");
    app.picture("template-words");
    app.press("Put it on the timeline");
    app.until("the words with their mark", |_| {
        texts(place).contains(&json!("Hello [[harbour]]"))
    });
    app.picture("template-placed");

    let at = field(&mut app);
    app.click(at);
    app.write("/laun");
    app.until("the skill", |app| app.says("Launch promo"));
    app.key("return");
    app.until("the skill in the message", |app| {
        app.says("Remove Launch promo")
    });
}

/// A marked title and an end card, neither with a colour or a font of its own.
fn with_plain_looks(place: &Place) {
    let kit = place.data().join("brand/kits/acme");
    fs::create_dir_all(&kit).unwrap();
    let about = json!({
        "id": "acme", "name": "Acme", "logos": {},
        "colors": [
            { "hex": "#fff3d6", "role": "text" }, { "hex": "#0b1d3a", "role": "background" },
            { "hex": "#1f8a5b", "role": "accent" },
        ],
        "fonts": [{ "family": "DM Mono", "role": "headline" }],
    });
    fs::write(kit.join("kit.json"), about.to_string()).unwrap();
    let mut project = place.saved();
    let tracks = project["tracks"].as_array_mut().unwrap();
    let texts = tracks.iter_mut().find(|track| track["kind"] == "text");
    texts.unwrap()["items"] = json!([
        { "id": "marked", "type": "text", "start": 0, "duration": 60, "text": "Make it [[stand out]]",
          "style": { "preset": "text.highlight" } },
    ]);
    let end = json!({ "id": "end", "type": "component", "component": "component.end-card",
        "start": 60, "duration": 60, "props": { "title": "Try it today", "url": "acme.com" } });
    tracks.insert(
        1,
        json!({ "id": "cards", "kind": "video", "name": "Cards", "items": [end] }),
    );
    fs::write(place.film().join("project.json"), project.to_string()).unwrap();
}

#[test]
fn a_kit_is_used_in_one_step_and_takes_a_logo_where_it_is_dropped() {
    let place = Place::new();
    with_plain_looks(&place);
    let logo = place.path().join("logo.svg");
    fs::write(&logo, LOGO).unwrap();
    let mut app = place.open();
    app.resize(1440, 900);
    let looks = |app: &mut App, name: &str| {
        ["1", "3"].map(|time| {
            seek(app, time);
            app.picture(&format!("kit-{name}-{time}"));
            viewer(app)
        })
    };
    let before = looks(&mut app, "before");
    app.press("Brand");
    app.until("the kit", |app| {
        app.find("Acme, 3 colours, 1 font").is_some()
    });
    app.press("Acme, 3 colours, 1 font");
    app.press("Use in this project");
    app.until("the kit in the edit", |_| {
        place.saved()["theme"]["colors"]["accent"] == "#1f8a5b"
    });
    let after = looks(&mut app, "after");
    for (before, after) in before.iter().zip(&after) {
        assert!(before != after);
    }

    let tile = middle(&app.find("Add a logo on light").unwrap());
    app.tell(json!({ "do": "drop", "x": tile.0, "y": tile.1, "paths": [&logo] }));
    app.until("the logo", |app| app.find("Logo on light").is_some());
    assert!(app.find("Add a logo on dark").is_some());
    app.until("the saved logo", |_| kit_file(&place).contains("\"light\""));
    assert!(!place.saved().to_string().contains("logo.svg"));
    app.picture("kit-logo");
    app.resize(960, 640);
    app.press("Library");
    app.picture("kit-logo-960");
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

#[test]
fn a_kit_gets_the_weight_of_its_font_and_a_style_from_a_reference() {
    let write = |kit: Value| json!([{ "tool": "brand_write", "args": kit }]);
    let start = write(json!({
        "name": "Acme",
        "fonts": [{ "family": "Inter", "role": "headline" }],
    }));
    let style = write(json!({
        "kit": "acme",
        "style": {
            "palette": [{ "hex": "#0b1d3a" }, { "hex": "#f4efe6" }],
            "type": "Large, tight headlines", "shotLengths": "2 to 4 s",
            "transitions": "Hard cuts on the beat", "camera": "Slow pushes", "grain": "Fine",
        },
    }));
    let studio = Studio::new(&json!([start, style]));
    let reference = studio.place.clip("reference.mp4", 1);
    let reference = reference.to_str().unwrap();
    let studio = studio.with("UNCUT_TEST_CHOOSES", reference);
    let mut app = studio.open();
    ready(&mut app);
    say(&mut app, "Save our brand");
    until(&mut app, "the kit", are_over(1));
    app.press("Brand");
    app.until("the kit", |app| app.find("Acme, 1 font").is_some());
    app.press("Acme, 1 font");
    app.press("Weight of Inter");
    app.key("cmd+a");
    app.write("700");
    app.key("return");
    app.until("the weight", |_| kit_file(&studio.place).contains("700"));
    app.picture("brand-weight");
    let fonts = middle(&app.find("Weight of Inter").unwrap());
    app.scroll(fonts, -4000);
    app.picture("brand-no-style");
    app.press("Make a style from a reference");
    until(&mut app, "the style", are_over(2));
    let asked = studio.prompts()[1]["prompt"].to_string();
    assert!(asked.contains("style guide for the kit"), "{asked}");
    assert!(asked.contains("(acme) from this reference") && asked.contains("reference.mp4"));
    app.until("the style in the kit", |app| {
        app.says("Hard cuts on the beat")
    });
    app.picture("brand-style");
    let kit = kit_file(&studio.place);
    assert!(kit.contains("700") && kit.contains("Slow pushes"), "{kit}");
}

/// A font without a name of its own, as the old app kept it for a kit and for a project.
const WEB_FONT: &[u8] = include_bytes!("../../../uncut-scene/tests/fonts/nameless.woff2");

fn with_web_fonts(place: &Place) {
    let kit = place.data().join("brand/kits/acme");
    let own = place.film().join("fonts");
    let brand = place.film().join("brand");
    for folder in [&kit, &own, &brand] {
        fs::create_dir_all(folder).unwrap();
    }
    let font = json!({ "family": "Acme Headline", "role": "headline", "weight": 500, "file": "AcmeHeadline-Medium.woff2" });
    let about = json!({ "id": "acme", "name": "Acme", "logos": {}, "fonts": [font] });
    fs::write(kit.join("kit.json"), about.to_string()).unwrap();
    fs::write(kit.join("AcmeHeadline-Medium.woff2"), WEB_FONT).unwrap();
    fs::write(own.join("Acme_Sans-Medium.woff2"), WEB_FONT).unwrap();
    fs::write(
        brand.join("active.json"),
        json!({ "kit": "acme", "skills": [] }).to_string(),
    )
    .unwrap();
}

/// The same words in one font after another, two seconds each.
fn with_words_in(place: &Place, fonts: &[&str]) {
    let mut project = place.saved();
    let tracks = project["tracks"].as_array_mut().unwrap();
    let texts = tracks.iter_mut().find(|track| track["kind"] == "text");
    let items = fonts.iter().enumerate().map(|(index, font)| {
        json!({
            "id": format!("words-{index}"), "type": "text", "start": index * 60, "duration": 60,
            "text": "Quick brown fox", "style": { "font": font, "weight": 500, "size": 120 },
        })
    });
    texts.unwrap()["items"] = items.collect();
    fs::write(place.film().join("project.json"), project.to_string()).unwrap();
}

/// The film's picture in the window.
fn viewer(app: &mut App) -> Vec<u8> {
    let state = app.state();
    let read = |path: String| state.pointer(&path).unwrap().as_f64().unwrap();
    let shot = app.pixels();
    let density = f64::from(shot.width()) / read("/window/0".to_string());
    let [x, y, width, height] =
        [0, 1, 2, 3].map(|index| (read(format!("/onPicture/picture/{index}")) * density) as u32);
    let shown = image::imageops::crop_imm(&shot, x, y, width, height).to_image();
    shown.into_raw()
}

#[test]
fn a_film_of_the_old_app_draws_in_its_web_fonts() {
    let place = Place::new();
    with_web_fonts(&place);
    with_words_in(
        &place,
        &["Acme Headline", "Acme Sans", "DM Mono", "Nobody Has It"],
    );
    let mut app = place.open();
    let mut shown = |time: &str| {
        seek(&mut app, time);
        app.picture(&format!("web-font-{time}"));
        viewer(&mut app)
    };
    let [kit, own, wanted, missing] = ["1", "3", "5", "7"].map(&mut shown);
    assert!(wanted != missing);
    assert!(kit == wanted, "the font of the kit");
    assert!(own == wanted, "the font of the project");

    app.press("Export");
    let draft = named(&mut app, "Draft, ");
    app.click(draft);
    app.key("cmd+return");
    app.until("exported", |app| {
        app.state()["exports"][0]["phase"] == "done"
    });
    let output = app.state()["exports"][0]["output"].clone();
    let frame = |second: &str| {
        let picture = place.path().join(format!("{second}.png"));
        make(
            &[
                "-ss",
                second,
                "-i",
                output.as_str().unwrap(),
                "-frames:v",
                "1",
            ],
            &picture,
        );
        let bytes = fs::read(picture).unwrap();
        let read = image::load_from_memory_with_format(&bytes, image::ImageFormat::Png);
        read.unwrap().into_luma8()
    };
    let [kit, own, wanted, missing] = ["1", "3", "5", "7"].map(frame);
    assert!(difference(&missing, &wanted) > 2.0);
    assert!(difference(&kit, &wanted) < 0.5);
    assert!(difference(&own, &wanted) < 0.5);
}

/// How far two pictures are apart, of 255 on average.
fn difference(one: &image::GrayImage, other: &image::GrayImage) -> f64 {
    let pairs = one.iter().zip(other.iter());
    let sum: u64 = pairs.map(|(a, b)| u64::from(a.abs_diff(*b))).sum();
    sum as f64 / one.len() as f64
}
