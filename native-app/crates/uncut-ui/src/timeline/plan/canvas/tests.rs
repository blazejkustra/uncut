use serde_json::{Value, json};
use uncut_core::clip_box::Rect;

use super::*;
use crate::timeline::board::tests::board as sizeless;
use crate::values::picture_box;

const TALL: (f64, f64) = (1080.0, 1920.0);
const SQUARE: (f64, f64) = (1080.0, 1080.0);
const PORTRAIT: (f64, f64) = (1080.0, 1350.0);
const WIDE: (f64, f64) = (1920.0, 1080.0);

/// With a picture as large as a camera's.
fn board(tracks: Value) -> Board {
    let mut project = sizeless(tracks).project.to_value();
    let probe = &mut project["media"][0]["probe"];
    (probe["width"], probe["height"]) = (3840.into(), 2160.into());
    let project = uncut_model::Project::from_value(project).unwrap();
    Board::new(&Timeline::new(&Arc::new(project)))
}

fn on_main(items: Value) -> Board {
    board(
        json!([{ "id": "main", "kind": "video", "role": "main", "name": "Main", "items": items }]),
    )
}

fn made(board: &Board, size: (f64, f64)) -> Board {
    let plan = resize_canvas(board, size, Keeps::default());
    if let Err(problem) = board.desk().draft(&plan.ops) {
        panic!("{problem}: {:?}", plan.ops);
    }
    Board::new(&plan.made(board).expect("an edit that the project takes"))
}

fn shot(id: &str, transform: Value, keys: Value) -> Value {
    json!({
        "id": id, "type": "clip", "media": "m", "in": 0, "duration": 30,
        "transform": transform, "keys": keys,
    })
}

/// What of a clip is seen, as shares of the canvas.
fn seen(board: &Board, id: &str, local: f64) -> Rect {
    let clip = board.clip(id).unwrap();
    let shown = picture_box(board, clip, clip.start + local);
    let canvas = &board.project.canvas;
    let whole = Rect {
        x: 0.0,
        y: 0.0,
        w: canvas.width,
        h: canvas.height,
    };
    let seen = whole.cut_to(&shown.area).cut_to(&shown.content);
    Rect {
        x: seen.x / canvas.width,
        y: seen.y / canvas.height,
        w: seen.w / canvas.width,
        h: seen.h / canvas.height,
    }
}

fn is_covered(board: &Board, id: &str, local: f64) -> bool {
    let seen = seen(board, id, local);
    seen.w > 0.998 && seen.h > 0.998
}

/// The point of the picture in the middle of the canvas, and the picture's size there.
fn view(board: &Board, id: &str, local: f64) -> (f64, f64, f64) {
    let clip = board.clip(id).unwrap();
    let content = picture_box(board, clip, clip.start + local).content;
    let canvas = &board.project.canvas;
    (
        (canvas.width / 2.0 - content.x) / content.w,
        (canvas.height / 2.0 - content.y) / content.h,
        content.h / canvas.height,
    )
}

#[test]
fn a_shot_that_fills_the_picture_fills_every_shape_and_looks_at_the_same_point() {
    let whole = json!({ "x": -500, "y": -700, "w": 3840, "h": 2160 });
    let board = on_main(json!([
        shot("plain", json!({}), json!([])),
        shot("chosen", whole, json!([])),
        shot(
            "pushed",
            json!({ "x": 0, "scaleBox": true }),
            json!([
                { "frame": 0, "scale": 1, "x": 0, "ease": "inOut" },
                { "frame": 29, "scale": 2, "x": 200 },
            ])
        ),
        shot(
            "trimmed",
            json!({}),
            json!([{ "frame": 0, "scale": 1 }, { "frame": 30, "scale": 1.036471 }])
        ),
        shot("cut", json!({ "scale": 1.5 }), json!([])),
        shot("turned", json!({ "scale": 1.6, "rotate": 10 }), json!([])),
    ]));
    let ids = ["plain", "chosen", "pushed", "trimmed", "cut"];
    let plain = made(&board, TALL)
        .clip("plain")
        .unwrap()
        .item
        .transform
        .clone();
    assert_eq!(plain.unwrap().to_value(), json!({ "fit": "cover" }));
    let looks = |board: &Board| ids.map(|id| [0.0, 29.0].map(|at| view(board, id, at)));
    let before = looks(&board);
    let is_near = |a: f64, b: f64| (a - b).abs() < 0.002;
    let mut now = Board::new(&Timeline::new(&board.project));
    for size in [TALL, SQUARE, PORTRAIT, WIDE] {
        now = made(&now, size);
        for id in ids {
            let (one, last) = (is_covered(&now, id, 0.0), is_covered(&now, id, 29.0));
            assert!(one && last, "{id} at {size:?}");
        }
        for (was, is) in before.iter().flatten().zip(looks(&now).iter().flatten()) {
            assert!(
                is_near(was.0, is.0) && is_near(was.1, is.1),
                "{was:?} {is:?} at {size:?}"
            );
            assert!(is_near(was.2, is.2), "{was:?} {is:?} at {size:?}");
        }
    }
    let same = board
        .clip("chosen")
        .unwrap()
        .item
        .transform
        .clone()
        .unwrap();
    let back = now.clip("chosen").unwrap().item.transform.clone().unwrap();
    assert_eq!(
        (same.x, same.y, same.w, same.h),
        (back.x, back.y, back.w, back.h)
    );
    let keys = &now.clip("trimmed").unwrap().item.keys;
    let scale = keys.as_ref().unwrap()[1].scale.unwrap();
    assert!((scale - 1.036_471).abs() < 0.0002, "{scale}");
    let turned = made(&board, TALL)
        .clip("turned")
        .unwrap()
        .item
        .transform
        .clone()
        .unwrap();
    assert_eq!(turned.rotate, Some(10.0));
    assert!(
        turned.h.unwrap() * turned.scale.unwrap() > 1920.0 * 1.1,
        "{turned:?}"
    );
}

#[test]
fn a_crop_that_fills_the_picture_goes_along() {
    let mut cropped = shot(
        "a",
        json!({ "x": -960, "y": -540, "w": 3840, "h": 2160 }),
        json!([]),
    );
    cropped["effects"] = json!([{ "module": "effect.mask", "params": {
        "x": 900, "y": 500, "w": 2100, "h": 1200,
    } }]);
    let board = on_main(json!([cropped]));
    let tall = made(&board, TALL);
    let item = &tall.clip("a").unwrap().item;
    let params = item.effects.as_ref().unwrap()[0].params.clone().unwrap();
    let of = |key: &str| params[key].as_f64().unwrap();
    let place = item.transform.clone().unwrap();
    let (left, top) = (place.x.unwrap() + of("x"), place.y.unwrap() + of("y"));
    assert!(left <= 1.0 && left + of("w") >= 1079.0, "{params:?}");
    assert!(top <= 1.0 && top + of("h") >= 1919.0, "{params:?}");
}

#[test]
fn what_does_not_fill_the_picture_keeps_its_place_and_stays_inside() {
    let board = on_main(json!([
        shot(
            "small",
            json!({ "x": 1440, "y": 0, "w": 480, "h": 270 }),
            json!([])
        ),
        shot(
            "scaled",
            json!({ "x": 600, "y": -300, "scale": 0.25, "scaleBox": true }),
            json!([])
        ),
        shot(
            "half",
            json!({ "x": 0, "y": 0, "w": 960, "h": 1080, "fit": "cover" }),
            json!([])
        ),
        shot(
            "sliding",
            json!({ "x": 1300, "y": 700, "w": 480, "h": 270 }),
            json!([
                { "frame": 0, "x": 1920 }, { "frame": 10, "x": 1300 },
            ])
        ),
    ]));
    let tall = made(&board, TALL);
    let place = |id: &str| {
        let it = tall.clip(id).unwrap().item.transform.clone().unwrap();
        (it.x.unwrap(), it.y.unwrap(), it.w.unwrap(), it.h.unwrap())
    };
    assert_eq!(place("small"), (600.0, 105.0, 480.0, 270.0));
    assert_eq!(place("half"), (0.0, 0.0, 540.0, 1920.0));
    let scaled = seen(&tall, "scaled", 0.0);
    assert!((scaled.w - 480.0 / 1080.0).abs() < 0.002, "{scaled:?}");
    assert!(scaled.x > 0.4 && scaled.x + scaled.w <= 1.0, "{scaled:?}");
    assert_eq!(seen(&tall, "sliding", 0.0).w, 0.0, "still outside");
    assert!((seen(&tall, "sliding", 10.0).w - 480.0 / 1080.0).abs() < 0.002);
}

#[test]
fn a_picture_on_the_screen_of_a_phone_stays_on_it() {
    let board = board(json!([
        { "id": "V2", "kind": "video", "name": "V2", "items": [
            { "id": "phone", "type": "component", "component": "component.device-frame", "start": 0,
              "duration": 30, "transform": { "x": 1200, "y": 100, "w": 430, "h": 880 } },
        ] },
        { "id": "V1", "kind": "video", "name": "V1", "items": [
            { "id": "screen", "type": "clip", "media": "m", "in": 0, "start": 0, "duration": 30,
              "transform": { "x": 1220, "y": 120, "w": 390, "h": 840, "fit": "cover", "radius": 40 } },
        ] },
        { "id": "main", "kind": "video", "role": "main", "name": "Main", "items": [] },
    ]));
    for size in [TALL, SQUARE, (540.0, 960.0)] {
        let made = made(&board, size);
        let at = |id: &str| {
            let clip = made.clip(id).unwrap();
            picture_box(&made, clip, 0.0).area
        };
        let (phone, screen) = (at("phone"), at("screen"));
        let share = phone.w / 430.0;
        let is_near = |a: f64, b: f64| (a - b).abs() <= 1.5;
        assert!(
            is_near(screen.x - phone.x, 20.0 * share),
            "{phone:?} {screen:?}"
        );
        assert!(
            is_near(screen.y - phone.y, 20.0 * share),
            "{phone:?} {screen:?}"
        );
        assert!(is_near(screen.w, 390.0 * share), "{phone:?} {screen:?}");
        assert!(phone.x >= 0.0 && phone.x + phone.w <= size.0, "{phone:?}");
    }
}

#[test]
fn captions_and_texts_stay_between_the_margins() {
    let board = board(json!([
        { "id": "T1", "kind": "text", "name": "T1", "items": [
            { "id": "said", "type": "captions", "start": 0, "duration": 90,
              "transform": { "x": 72, "y": 930, "w": 1776 },
              "style": { "size": 46 }, "lines": { "maxLines": 1, "maxChars": 40 },
              "keys": [{ "frame": 0, "y": 930 }, { "frame": 30, "y": 800 }],
              "words": [{ "text": "Hello", "start": 0, "end": 2 }] },
        ] },
        { "id": "T2", "kind": "text", "name": "T2", "items": [
            { "id": "one", "type": "text", "text": "The last hour of the longest day", "start": 0,
              "duration": 90, "transform": { "x": 160, "y": 400 }, "style": { "size": 120 } },
        ] },
        { "id": "T3", "kind": "text", "name": "T3", "items": [
            { "id": "two", "type": "text", "text": "above the coast", "start": 0,
              "duration": 90, "transform": { "x": 160, "y": 540 }, "style": { "size": 60 } },
        ] },
        { "id": "T4", "kind": "text", "name": "T4", "items": [
            { "id": "between", "type": "text", "text": "Day four", "start": 0, "duration": 90,
              "transform": { "x": 800, "y": 100 }, "style": { "size": 80, "align": "center" } },
        ] },
        { "id": "T5", "kind": "text", "name": "T5", "items": [
            { "id": "low", "type": "text", "text": "Every evening until the end of October", "start": 0,
              "duration": 90, "transform": { "x": 160, "y": 760 }, "style": { "size": 100 } },
        ] },
        { "id": "main", "kind": "video", "role": "main", "name": "Main", "items": [] },
    ]));
    let middle = |timeline: &Timeline| {
        let outline = crate::outlines::outline_of(timeline, 45.0, "between").unwrap();
        outline.area.middle().0 / timeline.project().canvas.width
    };
    let centred = middle(&Timeline::new(&board.project));
    for size in [TALL, SQUARE, PORTRAIT] {
        let made = made(&board, size);
        let project = &made.project;
        let said = &made.clip("said").unwrap().item;
        let block = uncut_core::captions::caption_box(said, &project.canvas, None);
        assert!(
            block.x >= 72.0 && block.x + block.w.unwrap() <= 1008.0,
            "{block:?}"
        );
        assert!(
            block.y > size.1 * 0.8 && block.bottom() <= size.1 - 72.0,
            "{block:?}"
        );
        let low = crate::outlines::outline_of(&Timeline::new(project), 45.0, "low").unwrap();
        assert!(low.area.y + low.area.h <= block.y, "{low:?} {block:?}");
        let keys = said.keys.as_ref().unwrap();
        assert_eq!(keys[0].y, Some(block.y));
        assert!(keys[1].y.unwrap() < block.y - 100.0 * size.1 / 1080.0);

        let timeline = Timeline::new(project);
        let area = |id: &str| {
            crate::outlines::outline_of(&timeline, 45.0, id)
                .unwrap()
                .area
        };
        assert!((middle(&timeline) - centred).abs() < 0.001);
        let (one, two) = (area("one"), area("two"));
        for text in [one, two] {
            assert!(text.x >= 71.0 && text.x + text.w <= 1009.0, "{text:?}");
            assert!(
                text.y >= 71.0 && text.y + text.h <= size.1 - 71.0,
                "{text:?}"
            );
        }
        assert!(two.y >= one.y + one.h, "{one:?} {two:?} at {size:?}");
    }
}

#[test]
fn an_end_card_keeps_its_share_and_all_of_it_reads_on_a_phone() {
    let card = |id: &str, props: Value| {
        json!({ "id": id, "kind": "video", "name": id, "items": [{
            "id": id, "type": "component", "component": "component.end-card",
            "start": 0, "duration": 90, "props": props,
        }] })
    };
    let wide = board(json!([
        card("usual", json!({ "title": "Trial" })),
        card("large", json!({ "title": "Trial", "size": 1.2 })),
        card("small", json!({ "title": "Trial", "url": "trial.app", "size": 0.38 })),
        { "id": "main", "kind": "video", "role": "main", "name": "Main", "items": [] },
    ]));
    let sizes = |board: &Board| {
        ["usual", "large", "small"].map(|id| {
            let props = board.clip(id).unwrap().item.props.clone();
            props.unwrap().get("size").and_then(Value::as_f64)
        })
    };
    let tall = made(&wide, TALL);
    assert_eq!(sizes(&tall), [Some(1.25), Some(1.5), Some(0.88)]);
    assert_eq!(sizes(&made(&tall, WIDE)), [None, Some(1.2), Some(0.38)]);
}

#[test]
fn locked_tracks_and_what_is_nested_go_along_and_places_can_stay() {
    let nested = shot(
        "inside",
        json!({ "x": -960, "y": -540, "w": 3840, "h": 2160 }),
        json!([]),
    );
    let outside = shot(
        "outside",
        json!({ "x": 0, "y": 0, "w": 1920, "h": 1080 }),
        json!([]),
    );
    let plain = on_main(json!([outside]));
    let mut project = (*plain.project).clone();
    Arc::make_mut(&mut project.tracks[0]).locked = Some(true);
    let mut value = project.to_value();
    value["sequences"] = json!([{ "id": "nest", "name": "Nest", "tracks": [
        { "id": "inner", "kind": "video", "role": "main", "name": "Main", "items": [nested] },
    ] }]);
    let project = uncut_model::Project::from_value(value).unwrap();
    let board = Board::new(&Timeline::new(&Arc::new(project)));
    let tall = made(&board, TALL);
    assert_eq!(tall.project.tracks[0].locked, Some(true));
    assert!(is_covered(&tall, "outside", 0.0));
    let sequence = &tall.project.sequences.as_ref().unwrap()[0];
    let inside = sequence.tracks[0].items[0].transform.clone().unwrap();
    assert_eq!(inside.h, Some(3840.0));
    let keeps = Keeps {
        places: true,
        people: Some(true),
    };
    let kept = resize_canvas(&board, TALL, keeps);
    assert!(!kept.keeps_people);
    assert_eq!(kept.ops.len(), 1);
}

#[test]
fn a_zoom_on_a_part_keeps_the_part_in_the_frame_and_the_way_back_is_exact() {
    let title = |id: &str, y: f64| {
        json!({ "id": id, "type": "text", "text": "Baker Beach / San Francisco", "start": 0,
            "duration": 90, "transform": { "x": 200, "y": y, "w": 1500 },
            "style": { "size": 110 } })
    };
    let track =
        |id: &str, item: Value| json!({ "id": id, "kind": "text", "name": id, "items": [item] });
    let still = json!({ "scale": 1, "x": 0, "y": 0, "ease": "inOut" });
    let near = json!({ "scale": 3, "x": 1700, "y": 500, "ease": "inOut" });
    let at = |place: &Value, frame: f64| {
        let mut key = place.clone();
        key["frame"] = frame.into();
        key
    };
    let zoomed = shot(
        "zoomed",
        json!({ "scaleBox": true }),
        json!([
            at(&still, 4.0),
            at(&near, 10.0),
            at(&near, 20.0),
            at(&still, 26.0)
        ]),
    );
    let captions = json!({ "id": "said", "type": "captions", "start": 0, "duration": 90,
        "transform": { "x": 72, "y": 930, "w": 1776 }, "style": { "size": 49 },
        "words": [{ "text": "Hello", "start": 0, "end": 2 }] });
    let board = board(json!([
        track("T1", captions),
        track("T2", title("title", 300.0)),
        track("T3", title("moved", 600.0)),
        { "id": "main", "kind": "video", "role": "main", "name": "Main", "items": [zoomed] },
    ]));
    let part = |board: &Board| {
        let clip = board.clip("zoomed").unwrap();
        let content = picture_box(board, clip, 15.0).content;
        let canvas = &board.project.canvas;
        let (left, width) = (-content.x / content.w, canvas.width / content.w);
        (left, left + width)
    };
    let (left, right) = part(&board);
    let mut now = Board::new(&Timeline::new(&board.project));
    for size in [TALL, SQUARE, PORTRAIT] {
        now = made(&now, size);
        let (from, to) = part(&now);
        assert!(
            from < left + 0.015 && to > right - 0.015,
            "{from} {to} at {size:?}"
        );
        for local in 0..30 {
            assert!(
                is_covered(&now, "zoomed", f64::from(local)),
                "{local} at {size:?}"
            );
        }
        let style = now.clip("said").unwrap().item.style.clone().unwrap();
        assert_eq!(style["size"].as_f64(), Some(74.0), "at {size:?}");
    }
    let mut project = (*now.project).clone();
    let moved = Arc::make_mut(&mut project.tracks[2]);
    let moved = Arc::make_mut(&mut moved.items[0]);
    moved.transform.as_mut().unwrap().y = Some(40.0);
    let back = made(&Board::new(&Timeline::new(&Arc::new(project))), WIDE);
    for id in ["zoomed", "title", "said"] {
        assert_eq!(back.clip(id).unwrap().item, board.clip(id).unwrap().item);
    }
    let moved = back.clip("moved").unwrap().item.transform.clone().unwrap();
    assert!(moved.y.unwrap() < 100.0, "{moved:?}");
}

fn edited(board: &Board, plan: uncut_core::plan::Plan) -> Board {
    let after = board.desk().draft(&plan.ops).unwrap();
    Board::new(&Timeline::new(&after))
}

/// A part of the canvas that a zoom goes to.
fn part(x: f64, y: f64, w: f64) -> Rect {
    Rect {
        x,
        y,
        w,
        h: w * 9.0 / 16.0,
    }
}

#[test]
fn the_zooms_of_a_clip_come_back_after_an_edit_in_another_shape() {
    let clip =
        |id: &str| json!({ "id": id, "type": "clip", "media": "m", "in": 0, "duration": 290 });
    let zoom = |board: &Board, id: &str, at: f64, to: Rect| {
        let start = board.clip(id).unwrap().start;
        let plan = board
            .desk()
            .zoom_to(id, start + at, &to, &Default::default());
        edited(board, plan.unwrap())
    };
    let mut wide = on_main(json!([clip("added"), clip("faster"), clip("cut")]));
    for id in ["added", "faster", "cut"] {
        wide = zoom(&wide, id, 60.0, part(900.0, 300.0, 660.0));
    }
    let zooms = |board: &Board, id: &str| {
        let clip = board.clip(id).unwrap();
        board.desk().zooms(&clip.item)
    };
    let tall = made(&wide, TALL);
    for id in ["added", "faster", "cut"] {
        let bars = |board: &Board| {
            let zooms = zooms(board, id);
            zooms
                .iter()
                .map(|it| (it.from, it.end()))
                .collect::<Vec<_>>()
        };
        assert_eq!(bars(&tall), bars(&wide));
    }

    let tall = zoom(&tall, "added", 200.0, part(0.0, 700.0, 540.0));
    let speed = tall.desk().set_speed("faster", 2.0, None).unwrap().plan;
    let tall = edited(&tall, speed);
    let start = tall.clip("cut").unwrap().start;
    let tall = edited(
        &tall,
        tall.desk()
            .split(&["cut".into()], start + 70.0)
            .unwrap()
            .plan,
    );
    let back = made(&tall, WIDE);
    let was = view(&wide, "added", 100.0);
    for (id, held, count) in [("added", 100.0, 2), ("faster", 50.0, 1), ("cut-1", 40.0, 1)] {
        assert_eq!(zooms(&back, id).len(), count, "{id}");
        let now = view(&back, id, held);
        let is_same = (now.0 - was.0).abs() < 0.001 && (now.2 - was.2).abs() < 0.01;
        assert!(is_same, "{id}: {now:?}, was {was:?}");
    }
    assert_eq!(view(&back, "added", 0.0), view(&wide, "added", 0.0));
    let (tall_new, new) = (view(&tall, "added", 240.0), view(&back, "added", 240.0));
    assert!(
        (tall_new.0 - new.0).abs() < 0.12 && new.2 > 1.02,
        "{tall_new:?} {new:?}"
    );
}
