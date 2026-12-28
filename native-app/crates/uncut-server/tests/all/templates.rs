//! An edit kept as a template and used in another project.

use std::fs;

use serde_json::{Value, json};

use crate::support::projects::{project, video};
use crate::support::{Server, insert_title, read_project};

const BAR: &str = "export default () => bar\n";
const PANEL: &str = "import { bar } from './bar.js'\nexport default () => bar\n";

fn items(project: &Value) -> Vec<&Value> {
    let tracks = project["tracks"].as_array().unwrap().iter();
    tracks
        .flat_map(|track| track["items"].as_array().unwrap())
        .collect()
}

#[test]
fn an_edit_is_a_template_for_other_footage_and_words() {
    let server = Server::start();
    let mut client = server.connect();
    let clip = server.work().join("clip.mp4");
    let first = project(&server, &mut client, "First", &[video("walk", &clip)]);
    fs::create_dir_all(first.join("graphics")).unwrap();
    fs::write(first.join("graphics/panel.js"), PANEL).unwrap();
    fs::write(first.join("graphics/bar.js"), BAR).unwrap();
    let shot = json!({ "id": "shot", "type": "clip", "media": "walk", "in": 0, "duration": 10 });
    let panel = json!({ "id": "panel", "type": "graphic", "src": "graphics/panel.js", "start": 0, "duration": 10 });
    let ops = json!([
        { "op": "insert_item", "track": "main", "item": shot },
        { "op": "add_track", "track": { "id": "over", "kind": "video", "name": "Over" }, "index": 0 },
        { "op": "insert_item", "track": "over", "item": panel },
        insert_title("hello", 0),
    ]);
    client.ok("project.edit", json!({ "ops": ops }));
    client.ok(
        "templates.saveFilm",
        json!({ "name": "Weekly", "description": "" }),
    );

    let second = project(&server, &mut client, "Second", &[video("swim", &clip)]);
    fs::create_dir_all(second.join("graphics")).unwrap();
    fs::write(second.join("graphics/bar.js"), "another").unwrap();
    let places = json!([{ "id": "shot", "media": "swim" }, { "id": "hello", "text": "Bye" }]);
    client.ok(
        "templates.useFilm",
        json!({ "id": "weekly", "places": places }),
    );

    let used = read_project(&second);
    let items = items(&used);
    let has = |key: &str, value: &str| items.iter().any(|item| item[key] == value);
    assert!(has("media", "swim") && has("text", "Bye"), "{used}");
    assert!(has("src", "graphics/panel-weekly.js"), "{used}");
    let read = |name: &str| fs::read_to_string(second.join("graphics").join(name)).unwrap();
    assert_eq!(read("bar.js"), "another");
    assert_eq!(read("bar-weekly.js"), BAR);
    assert!(read("panel-weekly.js").contains("'./bar-weekly.js'"));

    client.ok("project.undo", json!({}));
    assert!(!read_project(&second).to_string().contains("panel-weekly"));
}

#[test]
fn a_template_is_fitted_to_the_shape_of_the_project_it_goes_into() {
    let server = Server::start();
    let mut client = server.connect();
    let clip = server.work().join("clip.mp4");
    project(&server, &mut client, "Wide", &[video("walk", &clip)]);
    let place = json!({ "x": 960, "y": 0, "w": 960, "h": 1080, "fit": "cover" });
    let shot = |id: &str, media: &str| json!({ "id": id, "type": "clip", "media": media, "in": 0, "duration": 10 });
    let mut half = shot("half", "walk");
    half["start"] = json!(0);
    half["transform"] = place;
    let title = json!({ "id": "hello", "type": "text", "text": "Hello", "start": 0, "duration": 10,
        "style": { "size": 100 }, "transform": { "x": 1400, "y": 900 } });
    let ops = json!([
        { "op": "insert_item", "track": "main", "item": shot("shot", "walk") },
        { "op": "add_track", "track": { "id": "over", "kind": "video", "name": "Over" }, "index": 0 },
        { "op": "insert_item", "track": "over", "item": half },
        { "op": "insert_item", "track": "text", "item": title },
    ]);
    client.ok("project.edit", json!({ "ops": ops }));
    client.ok(
        "templates.saveFilm",
        json!({ "name": "Halves", "description": "" }),
    );

    let tall = project(&server, &mut client, "Tall", &[video("swim", &clip)]);
    let mut own = shot("own", "swim");
    own["transform"] = json!({ "x": 40, "y": 40, "w": 400, "h": 300 });
    client.ok("project.edit", json!({ "ops": [
        { "op": "update_project", "set": { "canvas": { "width": 1080, "height": 1920, "fps": 30 } } },
        { "op": "insert_item", "track": "main", "item": own },
    ] }));
    let places = ["shot", "half"].map(|id| json!({ "id": id, "media": "swim" }));
    client.ok(
        "templates.useFilm",
        json!({ "id": "halves", "places": places }),
    );

    let used = read_project(&tall);
    let items = items(&used);
    let number = |item: &Value, key: &str| item["transform"][key].as_f64().unwrap();
    let is_own = |item: &&&Value| item["transform"]["w"] == 400;
    assert_eq!(items.iter().filter(is_own).count(), 1, "{used}");
    let title = items.iter().find(|item| item["type"] == "text").unwrap();
    assert!(number(title, "x") < 1080.0, "{title}");
    assert!((960.0..1920.0).contains(&number(title, "y")), "{title}");
    let half = items.iter().find(|item| item["id"] == "half-1").unwrap();
    let sides = ["x", "y", "w", "h"].map(|side| number(half, side));
    assert_eq!(sides, [540.0, 0.0, 540.0, 1920.0], "{half}");
    assert_eq!(used["canvas"]["height"], 1920);

    client.ok("project.undo", json!({}));
    assert_eq!(self::items(&read_project(&tall)).len(), 1);
}
