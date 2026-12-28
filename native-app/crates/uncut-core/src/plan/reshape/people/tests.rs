use serde_json::{Value, json};
use uncut_model::JsonField as _;

use super::*;
use crate::Timeline;
use crate::plan::{NewSize, TextRuler, resize_canvas};

const WIDE: (f64, f64) = (1920.0, 1080.0);
const TALL: (f64, f64) = (1080.0, 1920.0);
const SQUARE: (f64, f64) = (1080.0, 1080.0);
const BEFORE: Size = Size {
    width: 1920.0,
    height: 1080.0,
};

struct NoText;

impl TextRuler for NoText {
    fn area(&mut self, _: &Timeline, _: f64, _: &str) -> Option<Rect> {
        None
    }

    fn whole_words_size(&mut self, _: &Timeline, _: &str) -> Option<f64> {
        None
    }
}

fn film(items: Value) -> Arc<Project> {
    let video = |id: &str, name: &str, source: Value| {
        json!({ "id": id, "kind": "video", "name": name, "path": format!("{id}.mp4"),
            "source": source, "probe": { "frames": 3000, "width": 1920, "height": 1080 } })
    };
    let film = json!({
        "format": "uncut/0", "name": "Talk",
        "canvas": { "width": 1920, "height": 1080, "fps": 30 },
        "media": [
            video("take", "Take", json!({ "module": "capture.camera" })),
            video("screen", "Demo", json!({ "module": "capture.screen" })),
        ],
        "tracks": [
            { "id": "main", "kind": "video", "role": "main", "name": "Main", "items": items },
        ],
    });
    Arc::new(Project::from_value(film).unwrap())
}

fn piece(id: &str, from: u32, frames: u32) -> Value {
    json!({ "id": id, "type": "clip", "media": "take", "in": from, "duration": frames })
}

fn with(mut item: Value, fields: Value) -> Value {
    let fields = fields.as_object().unwrap().clone();
    item.as_object_mut().unwrap().extend(fields);
    item
}

fn made(project: &Arc<Project>, ops: &[Op]) -> Arc<Project> {
    if ops.is_empty() {
        return Arc::clone(project);
    }
    Desk::new(Arc::clone(project)).draft(ops).unwrap()
}

fn shaped(project: &Arc<Project>, (width, height): (f64, f64)) -> Arc<Project> {
    let size = NewSize {
        width,
        height,
        keeps_places: false,
    };
    made(project, &resize_canvas(project, size, &mut NoText).ops)
}

/// Four looks a second at both videos. A head is as wide as 0.06 of the picture.
fn seen(heads: impl Fn(f64) -> Vec<f64>) -> SeenInMedia {
    let sight = |look: i32| {
        let seconds = f64::from(look) / 4.0;
        let head = |x: f64| Rect {
            x: x - 0.03,
            y: 0.3,
            w: 0.06,
            h: 0.1,
        };
        Sight {
            seconds,
            faces: heads(seconds).into_iter().map(head).collect(),
            ..Sight::default()
        }
    };
    let sights: Vec<Sight> = (0..400).map(sight).collect();
    ["take", "screen"]
        .map(|media| (media.to_owned(), sights.clone()))
        .into()
}

fn kept(film: &Arc<Project>, size: (f64, f64), seen: &SeenInMedia) -> Arc<Project> {
    let film = shaped(film, size);
    made(&film, &keep_people(&film, BEFORE, seen).ops)
}

fn item<'a>(project: &'a Project, id: &str) -> &'a Item {
    let mut items = project.tracks.iter().flat_map(|track| &track.items);
    items.find(|item| item.id == id).unwrap()
}

/// Where a point of the picture is at a frame of a clip, as a share of the canvas. The picture
/// covers the canvas.
fn place(project: &Project, id: &str, x: f64, frame: f64) -> f64 {
    let item = item(project, id);
    let canvas = &project.canvas;
    let shown = item_box(item, media_of(project, item), canvas, frame);
    for area in [shown.content, shown.area] {
        assert!(
            area.x < 0.05 && area.x + area.w > canvas.width - 0.05,
            "{area:?}"
        );
        assert!(
            area.y < 0.05 && area.y + area.h > canvas.height - 0.05,
            "{area:?}"
        );
    }
    (shown.content.x + x * shown.content.w) / canvas.width
}

fn has_keys(project: &Project, id: &str) -> bool {
    !keys_of(item(project, id)).is_empty()
}

#[test]
fn somebody_who_sits_still_gets_one_crop_in_every_shape_and_the_way_back_is_exact() {
    let zoom = json!({ "keys": [{ "frame": 0, "scale": 1 }, { "frame": 299, "scale": 1.2 }] });
    let film = film(json!([
        piece("still", 0, 300),
        with(piece("closer", 0, 300), zoom),
    ]));
    let sways = seen(|seconds| vec![0.3 + 0.02 * (seconds * 2.0).sin()]);
    for size in [TALL, SQUARE, (1080.0, 1350.0)] {
        let now = kept(&film, size, &sways);
        assert!(!has_keys(&now, "still"));
        for frame in [0.0, 150.0, 299.0] {
            for id in ["still", "closer"] {
                let at = place(&now, id, 0.3, frame);
                assert!(
                    (0.35..0.65).contains(&at),
                    "{id} at {frame} in {size:?}: {at}"
                );
            }
        }
        assert_eq!(shaped(&now, WIDE).tracks, film.tracks);
        let next = shaped(&now, (1080.0, 1440.0));
        assert_eq!(shaped(&next, WIDE).tracks, film.tracks);
    }
}

#[test]
fn only_somebody_who_walks_is_followed() {
    let film = film(json!([piece("walk", 0, 300)]));
    let walker = |seconds: f64| 0.2 + 0.6 * ((seconds - 3.0) / 4.0).clamp(0.0, 1.0);
    let now = kept(&film, TALL, &seen(|seconds| vec![walker(seconds)]));
    let keys = keys_of(item(&now, "walk"));
    assert!((2..=6).contains(&keys.len()), "{keys:?}");
    for frame in 0..300 {
        let at = place(
            &now,
            "walk",
            walker(f64::from(frame) / 30.0),
            f64::from(frame),
        );
        assert!((0.25..0.75).contains(&at), "{frame}: {at}");
    }
}

#[test]
fn the_camera_keeps_up_with_somebody_who_walks_when_the_shot_begins_and_who_comes_back() {
    let film = film(json!([piece("walk", 0, 300)]));
    let walker = |seconds: f64| match seconds {
        ..3.0 => 0.2 + 0.2 * seconds,
        ..5.0 => 0.8,
        ..8.0 => 0.8 - 0.1 * (seconds - 5.0),
        _ => 0.5 - 0.2 * (seconds - 8.0),
    };
    let now = kept(&film, TALL, &seen(|seconds| vec![walker(seconds)]));
    let keys = keys_of(item(&now, "walk"));
    assert!(
        keys.windows(2).all(|pair| pair[0].frame < pair[1].frame),
        "{keys:?}"
    );
    for frame in 0..300 {
        let at = f64::from(frame);
        let at = place(&now, "walk", walker(at / 30.0), at);
        assert!((0.2..0.8).contains(&at), "{frame}: {at}");
    }
}

#[test]
fn two_people_who_fit_are_both_there_and_else_the_one_who_is_there_most() {
    let film = film(json!([piece("two", 0, 300)]));
    let near = kept(&film, TALL, &seen(|_| vec![0.24, 0.42]));
    let places = [0.24, 0.42].map(|x| place(&near, "two", x, 0.0));
    assert!(places[0] > 0.1 && places[1] < 0.9, "{places:?}");
    let far = seen(|seconds| match seconds < 7.0 {
        true => vec![0.2, 0.8],
        false => vec![0.8],
    });
    let now = kept(&film, TALL, &far);
    assert!(!has_keys(&now, "two"));
    assert!((0.4..0.6).contains(&place(&now, "two", 0.8, 0.0)));
}

#[test]
fn pieces_of_one_take_rest_in_the_same_place() {
    let film = film(json!([
        piece("one", 0, 60),
        piece("two", 90, 60),
        piece("gone", 200, 40),
        piece("three", 270, 30),
    ]));
    let shifting = seen(|seconds| match seconds {
        ..3.0 => vec![0.30],
        ..6.5 => vec![0.34],
        ..8.5 => vec![],
        _ => vec![0.27],
    });
    let now = kept(&film, TALL, &shifting);
    let transform = |id| item(&now, id).transform.clone();
    assert!((0.2..0.8).contains(&place(&now, "one", 0.3, 0.0)));
    for id in ["two", "gone", "three"] {
        assert!(!has_keys(&now, id));
        assert_eq!(transform(id), transform("one"), "{id}");
    }
}

#[test]
fn shots_without_people_screens_and_those_framed_by_hand_stay_as_the_new_shape_has_them() {
    let zoomed = json!({ "transform": { "scaleBox": true }, "keys": [
        { "frame": 0, "x": 0, "y": 0, "scale": 1 }, { "frame": 20, "x": 400, "y": 0, "scale": 2 },
    ] });
    let boxed = json!({ "transform": { "x": -200, "y": 0, "w": 2400, "h": 1350, "fit": "cover" } });
    let film = film(json!([
        with(piece("demo", 0, 60), json!({ "media": "screen" })),
        with(piece("zoomed", 0, 60), zoomed),
        with(piece("boxed", 0, 60), boxed),
    ]));
    let sitting = seen(|_| vec![0.3]);
    let tall = shaped(&film, TALL);
    assert_eq!(people_to_find(&tall, BEFORE), []);
    assert_eq!(keep_people(&tall, BEFORE, &sitting).ops, []);

    let alone = self::film(json!([piece("empty", 30, 300)]));
    let tall = shaped(&alone, TALL);
    let steps = std::iter::once(0..6).collect::<Vec<_>>();
    assert_eq!(people_to_find(&tall, BEFORE), [("take".to_owned(), steps)]);
    assert_eq!(keep_people(&tall, BEFORE, &seen(|_| vec![])).ops, []);

    let moved = json!([{ "op": "update_item", "item": "empty",
        "set": { "transform": { "fit": "cover", "x": -100 } } }]);
    let by_hand = made(&tall, &Vec::<Op>::from_value(moved).unwrap());
    assert_eq!(keep_people(&by_hand, BEFORE, &sitting).ops, []);
    assert_eq!(keep_people(&tall, BEFORE, &sitting).ops.len(), 1);
}

#[test]
fn what_is_nested_and_locked_goes_along() {
    let mut film = (*film(json!([piece("still", 0, 60)]))).clone().to_value();
    let mut inside = film["tracks"][0].clone();
    inside["id"] = "inside".into();
    inside["items"][0]["id"] = "deep".into();
    inside["locked"] = true.into();
    film["sequences"] = json!([{ "id": "s", "name": "Part", "tracks": [inside] }]);
    let film = Arc::new(Project::from_value(film).unwrap());
    eprintln!(
        "{:?}",
        shaped(&film, TALL).sequences.as_ref().unwrap()[0].tracks[0].items[0]
    );
    let now = kept(&film, TALL, &seen(|_| vec![0.3]));
    let sequence = &now.sequences.as_ref().unwrap()[0];
    let nested = sequence_timeline(&now, sequence);
    assert!((0.4..0.6).contains(&place(&nested, "deep", 0.3, 0.0)));
    assert_eq!(nested.tracks[0].locked, Some(true));
    assert_eq!(shaped(&now, WIDE).sequences, film.sequences);
}

#[test]
fn a_shape_as_wide_as_the_pictures_cuts_nobody() {
    let film = film(json!([piece("still", 0, 60)]));
    assert!(cuts_sides(&film, TALL) && cuts_sides(&film, SQUARE));
    assert!(!cuts_sides(&film, WIDE) && !cuts_sides(&film, (2560.0, 1080.0)));
}
