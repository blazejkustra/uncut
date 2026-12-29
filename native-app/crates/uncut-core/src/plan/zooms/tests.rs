use std::sync::Arc;

use serde_json::{Value, json};
use uncut_model::{JsonField as _, Op, Project};

use super::*;
use crate::plan::agent::expand_arrange;
use crate::plan::item_box::kept_part;

fn desk(canvas: (u32, u32), clip: Value) -> Desk {
    let mut item = json!({ "id": "c", "type": "clip", "media": "m", "duration": 300 });
    for (key, value) in clip.as_object().unwrap() {
        item[key] = value.clone();
    }
    let project = json!({
        "format": "uncut/0", "name": "Zooms",
        "canvas": { "width": canvas.0, "height": canvas.1, "fps": 30 },
        "media": [{ "id": "m", "kind": "video", "name": "Screen", "path": "m.mp4",
            "probe": { "frames": 300, "width": 2560, "height": 1440 } }],
        "tracks": [{ "id": "main", "kind": "video", "role": "main", "name": "Main",
            "items": [item] }],
    });
    Desk::new(Arc::new(Project::from_value(project).unwrap()))
}

fn after(desk: &Desk, plan: Planned) -> Desk {
    Desk::new(desk.draft(&plan.unwrap().ops).unwrap())
}

fn part(x: f64, y: f64, w: f64) -> Rect {
    Rect {
        x,
        y,
        w,
        h: w * 9.0 / 16.0,
    }
}

fn zoomed(desk: &Desk, frame: f64, part: Rect) -> Desk {
    let times = ZoomTimes::default();
    after(desk, desk.zoom_to("c", frame, &part, &times))
}

fn clip(desk: &Desk) -> &Item {
    &desk.project().tracks[0].items[0]
}

fn spans(desk: &Desk) -> Vec<(f64, f64, f64, f64)> {
    let zooms = desk.zooms(clip(desk)).into_iter();
    zooms
        .map(|zoom| (zoom.from, zoom.held, zoom.until, zoom.to))
        .collect()
}

fn covers(desk: &Desk) {
    let canvas = &desk.project().canvas;
    for frame in 0..300 {
        let shown = desk.box_at(clip(desk), f64::from(frame)).unwrap();
        let seen = shown.area.cut_to(&shown.content);
        let is_covered = seen.x <= 0.02
            && seen.y <= 0.02
            && seen.x + seen.w >= canvas.width - 0.02
            && seen.y + seen.h >= canvas.height - 0.02;
        assert!(is_covered, "{frame}: {seen:?}");
    }
}

#[test]
fn a_zoom_moves_in_holds_and_moves_out_with_the_part_as_large_as_the_canvas() {
    let start = desk((1920, 1080), json!({}));
    let drawn = part(1200.0, 700.0, 640.0);
    let now = zoomed(&start, 30.0, drawn);
    assert_eq!(spans(&now), [(30.0, 51.0, 126.0, 147.0)]);
    let shown = now.box_at(clip(&now), 80.0).unwrap();
    let at = |along: f64, start: f64, length: f64, whole: f64| start + along / whole * length;
    let left = at(1200.0, shown.content.x, shown.content.w, 1920.0);
    let right = at(1840.0, shown.content.x, shown.content.w, 1920.0);
    assert!(
        left.abs() < 0.3 && (right - 1920.0).abs() < 0.3,
        "{left} {right}"
    );
    covers(&now);

    let kept = now.zoomed_part("c", 80.0).unwrap();
    assert!(
        (kept.x - 1200.0).abs() < 0.1 && (kept.w - 640.0).abs() < 0.1,
        "{kept:?}"
    );

    let gone = after(&now, now.remove_zoom("c", 0));
    assert!(clip(&gone).keys.is_none());
    let corner = zoomed(&start, 30.0, part(-500.0, 900.0, 640.0));
    covers(&corner);
    let whole = start.zoom_to("c", 0.0, &part(0.0, 0.0, 1920.0), &ZoomTimes::default());
    assert!(whole.unwrap_err().contains("smaller part"));
}

#[test]
fn zooms_that_touch_go_from_one_part_to_the_next() {
    let start = desk((1920, 1080), json!({}));
    let one = zoomed(&start, 30.0, part(0.0, 0.0, 640.0));
    let two = zoomed(&one, 100.0, part(1280.0, 720.0, 480.0));
    assert_eq!(
        spans(&two),
        [(30.0, 51.0, 100.0, 121.0), (100.0, 121.0, 196.0, 217.0)]
    );
    covers(&two);
    let later = after(&two, two.move_zoom("c", 1, 60.0));
    assert_eq!(
        spans(&later),
        [(30.0, 51.0, 100.0, 121.0), (160.0, 181.0, 256.0, 277.0)]
    );
    let back = after(&later, later.move_zoom("c", 1, -45.0));
    assert_eq!(spans(&back)[0], (30.0, 51.0, 115.0, 136.0));
    let first = after(&two, two.remove_zoom("c", 1));
    assert_eq!(spans(&first), [(30.0, 51.0, 100.0, 121.0)]);
    let aimed = zoomed(&two, 101.0, part(0.0, 400.0, 480.0));
    assert_eq!(spans(&aimed), spans(&two));
    covers(&aimed);
}

#[test]
fn a_zoom_gets_longer_and_shorter_and_stays_until_the_clip_ends_without_time_to_go_out() {
    let start = desk((1920, 1080), json!({}));
    let now = zoomed(&start, 30.0, part(0.0, 0.0, 640.0));
    let stretch = |edge, to| spans(&after(&now, now.stretch_zoom("c", 0, edge, to)));
    assert_eq!(stretch(ZoomEdge::End, 200.0), [(30.0, 51.0, 179.0, 200.0)]);
    assert_eq!(stretch(ZoomEdge::End, 10.0), [(30.0, 51.0, 57.0, 78.0)]);
    assert_eq!(stretch(ZoomEdge::End, 400.0), [(30.0, 51.0, 300.0, 300.0)]);
    assert_eq!(stretch(ZoomEdge::Start, 60.0), [(60.0, 81.0, 126.0, 147.0)]);
    let late = zoomed(&start, 260.0, part(0.0, 0.0, 640.0));
    assert_eq!(spans(&late), [(260.0, 281.0, 300.0, 300.0)]);
    let refused = start.zoom_to("c", 295.0, &part(0.0, 0.0, 640.0), &ZoomTimes::default());
    assert!(refused.unwrap_err().contains("no time"));
}

#[test]
fn both_halves_of_a_cut_move_belong_to_the_zoom() {
    let start = desk((1920, 1080), json!({}));
    let now = zoomed(&start, 30.0, part(1200.0, 700.0, 640.0));
    let halves = |at: f64| {
        let split = json!([{ "op": "split_item", "item": "c", "at": at, "newId": "d" }]);
        let ops = Vec::<Op>::from_value(split).unwrap();
        let cut = Desk::new(now.draft(&ops).unwrap());
        let items = &cut.project().tracks[0].items;
        let zooms = items.iter().map(|item| cut.zooms(item).into_iter());
        zooms
            .map(|zooms| {
                zooms
                    .map(|it| (it.from, it.until, it.to))
                    .collect::<Vec<_>>()
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(
        halves(40.0),
        [vec![(30.0, 40.0, 40.0)], vec![(0.0, 86.0, 107.0)]]
    );
    assert_eq!(
        halves(140.0),
        [vec![(30.0, 126.0, 140.0)], vec![(0.0, 0.0, 7.0)]]
    );
}

#[test]
fn what_the_clip_did_before_stays_around_a_zoom() {
    let keys = json!([
        { "frame": 0, "scale": 1, "opacity": 0 },
        { "frame": 40, "opacity": 1 },
        { "frame": 299, "scale": 1.2 },
    ]);
    let start = desk((1920, 1080), json!({ "keys": keys }));
    let now = zoomed(&start, 100.0, part(300.0, 300.0, 640.0));
    assert_eq!(spans(&now).len(), 1);
    covers(&now);
    let before = start.box_at(clip(&start), 250.0).unwrap();
    let with = now.box_at(clip(&now), 250.0).unwrap();
    assert!((before.scale - with.scale).abs() < 0.001);
    let gone = after(&now, now.remove_zoom("c", 0));
    assert_eq!(keys_of(clip(&gone)), keys_of(clip(&start)));
}

#[test]
fn turned_cropped_and_letterboxed_clips_never_show_what_is_beside_them() {
    let mask = |params: Value| json!([{ "module": "effect.mask", "params": params }]);
    let clips = [
        json!({ "transform": { "rotate": 12, "scale": 1.6, "scaleBox": true } }),
        json!({ "transform": { "radius": 80 } }),
        json!({ "effects": mask(json!({ "x": 400, "y": 200, "w": 900, "h": 700 })) }),
        json!({ "transform": { "x": 1200, "y": 60, "w": 640, "h": 360 } }),
    ];
    for one in clips {
        for canvas in [(1920, 1080), (1080, 1920)] {
            let start = desk(canvas, one.clone());
            let zooming = Zooming::of(&start, "c").unwrap();
            let lying = zooming.lying(50.0).unwrap();
            let view = lying.view_of(&lying.nearest(&part(0.0, 0.0, 200.0)));
            let transform = Transform {
                x: Some(view.x),
                y: Some(view.y),
                scale: Some(view.scale),
                scale_box: Some(true),
                ..clip(&start)
                    .transform
                    .clone()
                    .unwrap_or_else(Transform::new)
            };
            let there = Item {
                transform: Some(transform),
                ..clip(&start).clone()
            };
            let shown = start.box_at(&there, 0.0).unwrap();
            let kept = kept_part(&there, &shown, 0.0, 30.0);
            let kept = kept.scaled_about((0.0, 0.0), shown.grown);
            let turn = there.transform.as_ref().unwrap().rotate.unwrap_or(0.0);
            let (sin, cos) = turn.to_radians().sin_cos();
            let middle = shown.area.middle();
            let (width, height) = (f64::from(canvas.0), f64::from(canvas.1));
            for (x, y) in [(0.0, 0.0), (width, 0.0), (0.0, height), (width, height)] {
                let (x, y) = (x - middle.0, y - middle.1);
                let (x, y) = (x * cos + y * sin, y * cos - x * sin);
                let x = x + shown.area.w / 2.0 - kept.x;
                let y = y + shown.area.h / 2.0 - kept.y;
                let inside = |at: f64, length: f64| at > -0.1 && at < length + 0.1;
                assert!(
                    inside(x, kept.w) && inside(y, kept.h),
                    "{one} {canvas:?}: {x} {y}"
                );
            }
        }
    }
}

#[test]
fn an_agent_zooms_with_one_op() {
    let start = desk((1920, 1080), json!({}));
    let zoom = |start: u32, x: u32| {
        json!({ "op": "zoom_to", "item": "c", "start": start, "hold": 60,
            "box": { "x": x, "y": 300, "w": 600, "h": 200 } })
    };
    let ops = expand_arrange(start.project(), &[zoom(30, 900), zoom(100, 0)]).unwrap();
    let ops = ops.into_iter().map(|op| Op::from_value(op).unwrap());
    let now = Desk::new(start.draft(&ops.collect::<Vec<_>>()).unwrap());
    assert_eq!(
        spans(&now),
        [(30.0, 51.0, 100.0, 121.0), (100.0, 121.0, 181.0, 202.0)]
    );
    covers(&now);
    let late = expand_arrange(start.project(), &[zoom(300, 0)]).unwrap_err();
    assert!(late.contains("where the item shows"), "{late}");
}
