//! Titles: what the section puts on the film, its properties, fonts and the elements of graphics.

use std::fs;

use serde_json::{Value, json};

use crate::app::{App, At, middle};
use crate::inspector::typed;
use crate::properties::seek;
use crate::real::import;
use crate::studio::{NARROW, Studio};

const HEADLINE: &str = r##"
import { rect, text, group } from "uncut";
export default function render(t, { width, height }) {
  return [
    rect({ id: "panel", name: "Panel", at: 0.2, out: 3.6, x: 180, y: 300, w: 900, h: 320, radius: 28, fill: "#14181f" }),
    text({ id: "headline", name: "Headline", at: 0.5, out: 2, x: 240, y: 350, text: "Fly the coast", size: 96, weight: 700 }),
    text({ id: "detail", name: "Detail", at: 2, out: 3.4, x: 240, y: 480, text: "Low and slow", size: 56 }),
  ];
}
"##;

/// Every item of the project on the disk.
fn items(studio: &Studio) -> Vec<Value> {
    let saved = studio.place.saved();
    let tracks = saved["tracks"].as_array().cloned().unwrap_or_default();
    let items = tracks.iter().flat_map(|track| track["items"].as_array());
    items.flatten().cloned().collect()
}

fn saved_as(app: &mut App, studio: &Studio, what: &str, holds: impl Fn(&Value) -> bool) -> Value {
    let find = |studio: &Studio| items(studio).into_iter().find(|item| holds(item));
    app.until(what, |_| find(studio).is_some());
    find(studio).unwrap()
}

fn is_component(item: &Value, name: &str) -> bool {
    item["component"] == format!("component.{name}")
}

fn search(app: &mut App, words: &str) {
    let field = app.place("Search titles");
    app.click(field);
    app.key("cmd+a");
    app.write(words);
    app.wait();
}

/// The control, scrolled into the Inspector's sight.
fn control(app: &mut App, role: &str, name: &str) -> At {
    let bottom = app.number_in("/window/1") - app.number_in("/panels/timeline") - 16.0;
    for _ in 0..60 {
        let at = middle(&app.find_role(role, name));
        let down = match at.1 {
            y if y < 96.0 => 50,
            y if y > bottom => -50,
            _ => return at,
        };
        app.scroll(At(at.0, 300.0), down);
    }
    panic!("{name} never came into sight");
}

fn retype(app: &mut App, name: &str, words: &str) {
    let at = control(app, "AXTextArea", name);
    app.click(at);
    app.key("cmd+a");
    app.write(words);
    app.key("escape");
    app.wait();
}

fn pick(app: &mut App, name: &str, now: &str, choice: &str) {
    let at = control(app, "AXButton", &format!("{name}, {now}"));
    app.click(at);
    app.press(choice);
}

#[test]
fn titles_go_on_the_film_and_change_in_the_inspector() {
    let studio = Studio::new(&json!([]));
    let mut app = studio.open();
    let shot = studio.place.clip("shot.mp4", 2);
    import(&mut app, &[&shot]);
    app.press("Inspector");
    app.press("Titles");
    app.picture("titles");
    app.press("Add big title at the playhead");
    let title = saved_as(&mut app, &studio, "the title", |it| it["type"] == "text");
    assert_eq!(title["style"]["preset"], "text.big-title");
    assert!(title["style"]["size"].is_number(), "the look is copied");

    search(&mut app, "speaker");
    assert!(app.find("Add steps at the playhead").is_none());
    app.press("Add lower third at the playhead");
    let is_third = |item: &Value| is_component(item, "lower-third");
    let third = saved_as(&mut app, &studio, "the lower third", is_third);
    let start = third["start"].as_f64().unwrap();
    assert_eq!(app.number("frame"), start, "the playhead stays");
    retype(&mut app, "Name", "Ada Moss");
    pick(&mut app, "Style", "Bar", "Pill");
    let named = saved_as(&mut app, &studio, "the new style", |it| {
        is_third(it) && it["props"]["style"] == "pill"
    });
    assert_eq!(named["props"]["name"], "Ada Moss");
    app.picture("lower-third");
    let reset = control(&mut app, "AXButton", "Reset style");
    app.click(reset);
    saved_as(&mut app, &studio, "the style of the look", |it| {
        is_third(it) && it["props"]["style"] == "bar"
    });

    search(&mut app, "graph");
    app.press("Add chart at the playhead");
    let is_chart = |item: &Value| is_component(item, "chart");
    saved_as(&mut app, &studio, "the chart", is_chart);
    let add = control(&mut app, "AXButton", "Add bar");
    app.click(add);
    retype(&mut app, "Bar 3, label", "Later");
    let chart = saved_as(&mut app, &studio, "the third bar", |it| {
        is_chart(it) && it["props"]["bars"][2]["label"] == "Later"
    });
    assert_eq!(chart["props"]["bars"][2]["value"], 0);
    let remove = control(&mut app, "AXButton", "Remove bar 1");
    app.click(remove);
    saved_as(&mut app, &studio, "two bars", |it| {
        is_chart(it)
            && it["props"]["bars"]
                .as_array()
                .is_some_and(|bars| bars.len() == 2)
    });
    app.picture("chart");

    search(&mut app, "phone");
    app.press("Add device frame at the playhead");
    let is_frame = |item: &Value| is_component(item, "device-frame");
    let phone = saved_as(&mut app, &studio, "the phone", is_frame);
    pick(
        &mut app,
        "Footage",
        "Empty, shows what is under it",
        "shot.mp4",
    );
    let under = |items: &[Value]| items.iter().filter(|it| it["type"] == "clip").count();
    app.until("footage on the screen", |_| under(&items(&studio)) == 1);
    pick(&mut app, "Device", "Phone", "Browser");
    let browser = saved_as(&mut app, &studio, "the browser", |it| {
        is_frame(it) && it["props"]["device"] == "browser"
    });
    assert_ne!(phone["transform"], browser["transform"]);
    app.picture("device");
    app.resize(960, 640);
    app.picture("device-small");
    assert!(app.quit());
}

#[test]
fn a_font_is_found_by_its_name() {
    let studio = Studio::new(&json!([]));
    let mut app = studio.open();
    app.press("Inspector");
    app.press("Titles");
    app.press("Add title at the playhead");
    let is_text = |item: &Value| item["type"] == "text";
    saved_as(&mut app, &studio, "the title", is_text);
    let font = control(&mut app, "AXButton", "Font, As in the look");
    app.click(font);
    app.wait();
    app.picture("fonts");
    let chosen = |app: &mut App, name: &str| {
        let line = app.find_role("AXMenuItem", name);
        line["value"] == "1"
    };
    assert!(chosen(&mut app, "As in the look"));
    assert!(!chosen(&mut app, "DM Sans"));
    app.write("georgia");
    app.wait();
    app.picture("fonts-found");
    app.key("return");
    saved_as(&mut app, &studio, "the font", |it| {
        is_text(it) && it["style"]["font"] == "Georgia"
    });
    assert!(app.quit());
}

#[test]
fn a_plugin_adds_its_text_style_and_its_component() {
    let studio = Studio::new(&json!([]));
    let mut app = studio.open();
    app.press("Titles");
    app.key("cmd+,");
    app.press("Plugins");
    let asks = "Allow Taste extra?";
    app.until("the catalog", |app| app.find("Get Taste extra").is_some());
    app.press("Get Taste extra");
    app.until("what it asks", |app| app.find(asks).is_some());
    app.press("Allow");
    app.until("the yes", |app| app.find(asks).is_none());
    app.key("escape");
    let card = "Add soft card at the playhead";
    app.until("the plugin's style", |app| app.find(card).is_some());
    search(&mut app, "taste extra");
    app.wait();
    app.press(card);
    let text = saved_as(&mut app, &studio, "the card", |it| it["type"] == "text");
    assert_eq!(text["text"], "Soft card");
    assert!(
        text["style"]["background"].is_object(),
        "the look is copied"
    );
    app.press("Add corner sticker at the playhead");
    let sticker = saved_as(&mut app, &studio, "the sticker", |it| {
        it["type"] == "graphic"
    });
    assert_eq!(sticker["props"]["label"], "New");
    let script = sticker["src"].as_str().unwrap();
    assert!(studio.place.film().join(script).is_file());
    app.key("cmd+z");
    app.until("the undo", |_| items(&studio).len() == 1);
    app.wait();
    app.key("cmd+shift+z");
    app.until("the redo", |_| items(&studio).len() == 2);
    for _ in 0..2 {
        app.key("shift+right");
    }
    app.wait();
    app.picture("titles-plugin");
    app.key("cmd+,");
    app.press("Plugins");
    app.until("what stays", |app| {
        app.says("The open project uses it, and keeps its effects")
    });
    app.picture("plugin-in-use");
    app.press("Remove Taste extra");
    app.until("back in the catalog", |app| {
        app.find("Get Taste extra").is_some()
    });
    assert_eq!(items(&studio).len(), 2);
    assert!(app.quit());
}

fn with_graphic(studio: &Studio) {
    let film = studio.place.film();
    fs::create_dir_all(film.join("graphics")).unwrap();
    fs::write(film.join("graphics/headline.js"), HEADLINE).unwrap();
    let mut saved = studio.place.saved();
    let graphic = json!({
        "id": "headline", "type": "graphic", "start": 30, "duration": 120,
        "src": "graphics/headline.js",
    });
    let above = json!({ "id": "over", "kind": "video", "name": "Over", "items": [graphic] });
    saved["tracks"].as_array_mut().unwrap().insert(0, above);
    fs::write(film.join("project.json"), saved.to_string()).unwrap();
}

fn edit_of(studio: &Studio, element: &str) -> Value {
    let item = items(studio).into_iter().find(|it| it["id"] == "headline");
    item.map_or(Value::Null, |item| item["elements"][element].clone())
}

fn block(app: &mut App, name: &str, from: f64, to: f64) -> At {
    let name = format!("{name}, element, {from:.1} to {to:.1} seconds");
    middle(&app.find_role("AXCell", &name))
}

#[test]
fn elements_of_a_graphic_move_and_change_on_their_own() {
    let studio = Studio::new(&json!([]));
    with_graphic(&studio);
    let mut app = studio.open();
    app.until("the elements", |app| {
        app.says("Headline, element, 1.5 to 3.0 seconds")
    });
    let from = block(&mut app, "Headline", 1.5, 3.0);
    app.click(from);
    app.press("Inspector");
    app.picture("elements");
    assert_eq!(app.selected(), ["headline"]);
    let frame = app.number("frame");
    assert!(
        (45.0..90.0).contains(&frame),
        "the playhead stays outside: {frame}"
    );

    let step = 15.0 * app.number("perFrame");
    app.drag(from, At(from.0 + step, from.1), "cmd");
    app.until("another time", |_| edit_of(&studio, "headline")["in"] == 30);
    assert_eq!(edit_of(&studio, "headline")["out"], 75);

    retype(&mut app, "Element text", "Fly the cliffs");
    app.until("other words", |_| {
        edit_of(&studio, "headline")["text"] == "Fly the cliffs"
    });
    app.picture("elements-changed");

    let detail = block(&mut app, "Detail", 3.0, 4.4);
    app.click(detail);
    app.key("delete");
    app.until("deleted", |_| edit_of(&studio, "detail")["hidden"] == true);
    assert!(app.find("Detail, Deleted").is_some());
    app.key("cmd+z");
    app.until("back again", |_| edit_of(&studio, "detail").is_null());
    assert_eq!(items(&studio).len(), 1, "the graphic itself stays");

    app.press("Hide the elements");
    assert!(app.find("Panel, element, 1.2 to 4.6 seconds").is_none());
    app.press("Show the elements");
    app.resize(960, 640);
    app.picture("elements-small");
    let panel = block(&mut app, "Panel", 1.2, 4.6);
    app.right_click(panel);
    app.picture("element-menu");
    app.press("Delete element");
    app.until("without its panel", |_| {
        edit_of(&studio, "panel")["hidden"] == true
    });
    assert!(app.quit());
}

#[test]
fn a_graphic_moves_by_the_animation_picked_for_it() {
    let studio = Studio::new(&json!([]));
    with_graphic(&studio);
    let mut app = studio.open();
    app.until("the elements", |app| {
        app.says("Headline, element, 1.5 to 3.0 seconds")
    });
    let headline = block(&mut app, "Headline", 1.5, 3.0);
    app.click(headline);
    app.key("escape");
    app.press("Inspector");
    seek(&mut app, "1.5");
    let animation = control(&mut app, "AXButton", "Animation");
    app.click(animation);
    let slot = control(&mut app, "AXButton", "In, None");
    app.click(slot);
    assert!(app.find("Typewriter").is_none());
    app.picture("graphic-animations");
    let zoom = middle(&app.find_role("AXMenuItem", "Zoom"));
    app.click(zoom);
    typed(&mut app, "In length", "1");
    saved_as(&mut app, &studio, "the zoom", |it| {
        it["animation"]["in"]["module"] == "move.zoom"
    });
    app.picture("graphic-zoomed");
    assert!(app.quit());
}

/// Left, top, width and height of an element on the canvas, and its middle in the window.
fn element_box(app: &mut App, key: &str) -> ([f64; 4], At) {
    let state = app.state();
    let boxes = state["onPicture"]["elements"]["boxes"].as_array().unwrap();
    let one = boxes.iter().find(|one| one["key"] == key).unwrap();
    let number = |of: &str, index: usize| one[of][index].as_f64().unwrap();
    let area = [0, 1, 2, 3].map(|index| number("area", index));
    (area, At(number("at", 0), number("at", 1)))
}

fn chosen_element(app: &mut App) -> Value {
    app.state()["onPicture"]["elements"]["chosen"].clone()
}

#[test]
fn elements_of_a_graphic_are_picked_and_moved_in_the_picture() {
    let studio = Studio::new(&json!([]));
    with_graphic(&studio);
    let mut app = studio.open();
    app.until("the elements", |app| {
        app.says("Headline, element, 1.5 to 3.0 seconds")
    });
    let from = block(&mut app, "Headline", 1.5, 3.0);
    app.click(from);
    app.key("escape");
    app.wait();
    assert_eq!(app.selected(), ["headline"], "the whole graphic stays");
    assert_eq!(chosen_element(&mut app), Value::Null);

    let scale = app.number_in("/onPicture/scale");
    let (panel, middle) = element_box(&mut app, "panel");
    assert_eq!(panel, [180.0, 300.0, 900.0, 320.0]);
    let (_, words) = element_box(&mut app, "headline");
    app.click(At(words.0, middle.1 + 100.0 * scale));
    assert_eq!(chosen_element(&mut app), "panel");
    app.key("escape");
    assert_eq!(chosen_element(&mut app), Value::Null);
    assert_eq!(app.selected(), ["headline"], "Esc leaves the element only");
    app.click(words);
    assert_eq!(chosen_element(&mut app), "headline");
    app.press("Inspector");
    app.wait();
    app.picture("element-picked");

    let (before, words) = element_box(&mut app, "headline");
    let scale = app.number_in("/onPicture/scale");
    let to_edge = (panel[0] - before[0]) * scale;
    let to = At(words.0 + to_edge + 3.0, words.1 + 60.0 * scale);
    app.pull(words, to, "");
    assert!(app.number_in("/onPicture/guides") >= 1.0);
    app.picture("element-dragged");
    app.pointer("up", to, 1, "");
    app.until("another place", |_| {
        edit_of(&studio, "headline")["x"].is_number()
    });
    app.wait();
    let x = edit_of(&studio, "headline")["x"].as_f64().unwrap();
    assert!((x - (panel[0] - before[0])).abs() < 0.1, "{x}");
    let (after, words) = element_box(&mut app, "headline");
    assert!((after[0] - panel[0]).abs() < 0.1 && after[1] > before[1] + 40.0);

    let y = edit_of(&studio, "headline")["y"].clone();
    let aside = At(words.0 + 90.0, words.1 + 20.0);
    app.pull(words, aside, "");
    app.pointer("drag", aside, 1, "shift");
    app.pointer("up", aside, 1, "shift");
    app.until("further right", |_| {
        edit_of(&studio, "headline")["x"].as_f64().unwrap() > x + 50.0
    });
    app.wait();
    assert_eq!(edit_of(&studio, "headline")["y"], y, "along one axis");
    let (after, words) = element_box(&mut app, "headline");
    app.pull(words, At(words.0 + 90.0, words.1 + 90.0), "");
    app.key("escape");
    app.pointer("up", At(words.0 + 90.0, words.1 + 90.0), 1, "");
    app.wait();
    assert_eq!(edit_of(&studio, "headline")["y"], y, "given up");
    assert_eq!(element_box(&mut app, "headline").0, after);
    assert_eq!(chosen_element(&mut app), "headline");

    app.key("cmd+z");
    app.key("cmd+z");
    app.until("back again", |_| edit_of(&studio, "headline").is_null());
    app.wait();
    assert_eq!(element_box(&mut app, "headline").0, before);
    let corner = At(middle.0 + 520.0 * scale, middle.1 + 250.0 * scale);
    app.click(corner);
    assert_eq!(chosen_element(&mut app), Value::Null, "nothing is there");
    assert_eq!(app.selected(), ["headline"]);
    assert!(app.quit());
}

#[test]
fn a_whole_graphic_offers_only_what_changes_it() {
    let studio = Studio::new(&json!([]));
    with_graphic(&studio);
    let mut saved = studio.place.saved();
    let kept = json!({ "x": 40, "w": 600, "rotate": 10 });
    saved["tracks"][0]["items"][0]["transform"] = kept.clone();
    fs::write(studio.place.film().join("project.json"), saved.to_string()).unwrap();
    let mut app = studio.open();
    app.until("the elements", |app| {
        app.says("Headline, element, 1.5 to 3.0 seconds")
    });
    let inside = block(&mut app, "Headline", 1.5, 3.0);
    app.click(inside);
    app.key("escape");
    app.press("Inspector");
    app.wait();
    assert_eq!(app.selected(), ["headline"]);
    assert_eq!(app.state()["onPicture"]["boxes"][0]["id"], "headline");
    for name in ["X", "Y", "W", "H", "Rotation", "To the left edge"] {
        assert!(app.find(name).is_none(), "{name} changes nothing");
    }
    assert_eq!(app.state()["onPicture"]["handles"], json!({}));
    app.picture("graphic-layout");
    typed(&mut app, "Opacity", "50");
    let faded = saved_as(&mut app, &studio, "the opacity", |it| {
        it["transform"]["opacity"] == 0.5
    });
    for (name, value) in kept.as_object().unwrap() {
        assert_eq!(faded["transform"][name], *value, "the file keeps {name}");
    }
    assert!(app.quit());
}

#[test]
#[ignore = "draws pictures to look at"]
fn titles_in_the_smallest_window() {
    let studio = Studio::new(&json!([]));
    let mut saved = studio.place.saved();
    let tracks = saved["tracks"].as_array_mut().unwrap();
    let texts = tracks.iter_mut().find(|track| track["kind"] == "text");
    texts.expect("a track for texts")["items"] = json!([{
        "id": "gone", "type": "text", "start": 0, "duration": 90,
        "text": "مرحبا بالعالم 👋 and so on", "style": { "preset": "text.title", "font": "Papyrus Gone" },
    }]);
    fs::write(studio.place.film().join("project.json"), saved.to_string()).unwrap();
    let mut app = studio.open_at(NARROW);
    let text = app.on_lane("V2", 45.0);
    app.click(text);
    app.press("Inspector");
    app.picture("font-missing");
    if app.find("Titles").is_none() {
        app.press("Library");
    }
    app.press("Titles");
    app.picture("titles-small");
    search(&mut app, "arrow");
    app.picture("titles-found");
    assert!(app.find("Add callout at the playhead").is_some());
}

#[test]
fn a_double_click_on_a_component_leads_to_its_words() {
    let studio = Studio::new(&json!([]));
    let mut app = studio.open();
    app.press("Titles");
    search(&mut app, "speaker");
    app.press("Add lower third at the playhead");
    let is_third = |item: &Value| is_component(item, "lower-third");
    saved_as(&mut app, &studio, "the lower third", is_third);
    app.key("escape");
    app.key("escape");
    if app.find("History").is_some() {
        app.key("cmd+shift+i");
    }
    assert!(app.find("History").is_none());
    let clip = app.on_lane("V2", 10.0);
    app.click(clip);
    let state = app.state();
    let place = |index: usize| {
        state["onPicture"]["boxes"][0]["at"][index]
            .as_f64()
            .unwrap()
    };
    app.double_click(At(place(0), place(1)));
    app.until("the Inspector", |app| app.find("History").is_some());
    app.write("Ada Moss");
    app.picture("component-words");
    app.key("cmd+return");
    let named = saved_as(&mut app, &studio, "the name", |it| {
        is_third(it) && it["props"]["name"] == "Ada Moss"
    });
    assert!(named["props"]["role"] != "Ada Moss");
}

#[test]
fn typed_words_stay_however_the_field_is_left() {
    let studio = Studio::new(&json!([]));
    let mut app = studio.open();
    app.press("Inspector");
    app.press("Titles");
    let says = |words: &'static str| move |it: &Value| it.to_string().contains(words);
    let type_in = |app: &mut App, name: &str, words: &str| {
        let at = control(app, "AXTextArea", name);
        app.click(at);
        app.key("cmd+a");
        app.write(words);
    };

    app.press("Add kicker and title at the playhead");
    app.until("the title", |app| app.selected() == ["kicker-title-1"]);
    app.key("escape");
    let clip = app.on_lane("V2", 10.0);
    app.click(clip);
    app.until("the pair", |app| app.selected().len() == 2);
    type_in(&mut app, "Text 1", "How it works");
    app.picture("kicker-and-title");
    app.key("tab");
    saved_as(&mut app, &studio, "after Tab", says("How it works"));
    type_in(&mut app, "Text 2", "Record and cut");
    let viewer = app.place("Preview");
    app.click(At(viewer.0 - 120.0, viewer.1 - 60.0));
    saved_as(&mut app, &studio, "after a click", says("Record and cut"));
    app.resize(960, 640);
    app.picture("kicker-and-title-small");
    app.resize(1440, 900);

    search(&mut app, "end card");
    app.press("Add end card at the playhead");
    let is_card = |item: &Value| is_component(item, "end-card");
    let card = saved_as(&mut app, &studio, "the end card", is_card);
    type_in(&mut app, "Title", "Try it now");
    let state = app.state();
    let title = state["selected"][0].clone();
    assert_eq!(title, card["id"]);
    let kicker = app.on_lane("V2", 10.0);
    app.click(kicker);
    app.until("another item", |app| {
        app.selected() != [title.as_str().unwrap()]
    });
    saved_as(&mut app, &studio, "with another item", says("Try it now"));
    app.key("cmd+z");
    app.until("undone", |_| !items(&studio).iter().any(says("Try it now")));

    type_in(&mut app, "Text 1", "See uncut.example");
    app.key("cmd+w");
    app.until("closed", |app| {
        app.find("Add clips").is_none() && app.says("New project")
    });
    assert!(items(&studio).iter().any(says("uncut.example")));
    assert!(app.quit());
}

/// How different the picture is from another around a point of the window.
fn change_around(app: &mut App, before: &image::RgbaImage, at: At) -> f64 {
    let now = app.pixels();
    let scale = f64::from(now.width()) / app.number_in("/window/0");
    let across = -90..=90;
    let around = across.flat_map(|x| (-20..=20).map(move |y| (x, y)));
    let places = around.map(|(x, y)| {
        let place = |middle: f64, by: i32| ((middle + f64::from(by)) * scale) as u32;
        (place(at.0, x), place(at.1, y))
    });
    let changes = places.map(|(x, y)| {
        let pair = now
            .get_pixel(x, y)
            .0
            .into_iter()
            .zip(before.get_pixel(x, y).0);
        pair.map(|(a, b)| f64::from(a.abs_diff(b)))
            .fold(0.0, f64::max)
    });
    let (sum, count) = changes.fold((0.0, 0.0), |(sum, count), it| (sum + it, count + 1.0));
    sum / count
}

#[test]
fn a_tile_over_the_picture_shows_what_it_adds_and_lands_there() {
    let studio = Studio::new(&json!([]));
    let mut app = studio.open();
    let shot = studio.place.clip("shot.mp4", 4);
    import(&mut app, &[&shot]);
    app.press("Add shot.mp4 to the end of the main track");
    app.until("the shot", |_| {
        items(&studio).iter().any(|it| it["type"] == "clip")
    });
    app.press("Titles");
    let viewer = app.place("Viewer");
    let left = At(viewer.0 - 180.0, viewer.1 - 90.0);
    let right = At(viewer.0 + 120.0, viewer.1 + 110.0);
    let count = items(&studio).len();
    let before = app.pixels();

    app.press("Media");
    let media = app.place("shot.mp4, 0:04");
    app.double_click(media);
    app.until("open on its own", |app| !app.state()["source"].is_null());
    app.press("Titles");
    let tile = app.place("Add title at the playhead");
    app.pull(tile, left, "");
    assert_eq!(app.state()["source"], Value::Null, "back to the timeline");
    app.picture("ghost-title-left");
    assert!(
        change_around(&mut app, &before, left) > 8.0,
        "it shows there"
    );
    assert_eq!(app.number("frame"), 0.0);
    app.pointer("move", right, 1, "");
    assert!(change_around(&mut app, &before, right) > 8.0, "it follows");
    app.picture("ghost-title-right");
    let away = At(viewer.0, 20.0);
    app.pointer("move", away, 1, "");
    assert_eq!(app.state()["skimmed"], Value::Null);
    app.pointer("move", right, 1, "");
    app.key("escape");
    assert_eq!(app.state()["skimmed"], Value::Null);
    app.pointer("up", right, 1, "");
    assert_eq!(items(&studio).len(), count, "it was given up");

    app.pull(tile, right, "");
    let shown = app.pixels();
    app.pointer("up", right, 1, "");
    let title = saved_as(&mut app, &studio, "the title", |it| it["type"] == "text");
    assert!(
        title["transform"]["x"].as_f64().unwrap() > 1000.0,
        "{title}"
    );
    app.picture("ghost-title-dropped");
    let handles = change_around(&mut app, &shown, right);
    assert!(handles < 12.0, "it lands as it was shown: {handles}");

    search(&mut app, "speaker");
    let third = app.place("Add lower third at the playhead");
    app.pull(third, left, "");
    app.picture("ghost-lower-third");
    app.pointer("up", left, 1, "");
    let third = saved_as(&mut app, &studio, "the lower third", |it| {
        is_component(it, "lower-third")
    });
    let area = &third["transform"];
    let middle = area["x"].as_f64().unwrap() + area["w"].as_f64().unwrap() / 2.0;
    assert!(middle < 700.0, "{third}");
}

#[test]
fn an_effect_dropped_on_the_picture_goes_on_the_clip_there() {
    let studio = Studio::new(&json!([]));
    let mut app = studio.open();
    let shot = studio.place.clip("shot.mp4", 4);
    import(&mut app, &[&shot]);
    app.press("Add shot.mp4 to the end of the main track");
    app.until("the shot", |_| {
        items(&studio).iter().any(|it| it["type"] == "clip")
    });
    app.press("Effects");
    crate::effects::show_group(&mut app, "All effects", "Looks");
    let viewer = app.place("Viewer");
    let before = app.pixels();
    let look = app.place("Noir");
    app.pull(look, viewer, "");
    app.picture("ghost-look");
    assert!(
        change_around(&mut app, &before, viewer) > 8.0,
        "the look shows"
    );
    assert_eq!(items(&studio)[0]["effects"], Value::Null);
    app.pointer("up", viewer, 1, "");
    saved_as(&mut app, &studio, "the look", |it| it["effects"].is_array());
    crate::effects::show_group(&mut app, "Looks", "Transitions");
    let fade = app.place("Crossfade");
    app.drag(fade, viewer, "");
    assert_eq!(app.state()["toast"], "Drop it on a cut in the timeline.");
}
