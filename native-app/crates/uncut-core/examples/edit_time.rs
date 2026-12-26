//! How long one edit takes in the 2,000-item project that judge/load/projects.ts writes:
//! `cargo run --release -p uncut-core --example edit_time`

use std::hint::black_box;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use uncut_core::{Actor, Base, apply_edit};
use uncut_model::{JsonField, Modules, Op, Project};

const CUTS: usize = 1000;
const CUT_FRAMES: usize = 15;
const TITLES: usize = 500;
const OVERLAYS: usize = 300;
const SOUNDS: usize = 200;
const MEDIA_FRAMES: usize = 1800;
const EDITS: usize = 500;

fn in_point(index: usize) -> usize {
    (index * 37) % (MEDIA_FRAMES - 60)
}

fn spread(count: usize, index: usize) -> usize {
    60 + index * (CUTS * CUT_FRAMES - 120) / count
}

fn items(count: usize, item: impl Fn(usize) -> Value) -> Value {
    (0..count).map(item).collect()
}

fn project() -> Value {
    let cuts = items(CUTS, |index| {
        json!({ "id": format!("cut-{index}"), "type": "clip", "media": "plain",
            "in": in_point(index), "duration": CUT_FRAMES })
    });
    let titles = items(TITLES, |index| {
        json!({ "id": format!("title-{index}"), "type": "text", "start": spread(TITLES, index),
            "duration": 20, "text": format!("Line {index}"),
            "style": { "preset": "text.title", "size": 96 } })
    });
    let overlays = items(OVERLAYS, |index| {
        json!({ "id": format!("overlay-{index}"), "type": "clip", "media": "plain",
            "in": in_point(index), "start": spread(OVERLAYS, index), "duration": 30, "mute": true,
            "transform": { "x": 1280, "y": 60, "w": 560, "h": 315, "fit": "cover" } })
    });
    let sounds = items(SOUNDS, |index| {
        json!({ "id": format!("sound-{index}"), "type": "audio", "media": "plain",
            "in": in_point(index), "start": spread(SOUNDS, index), "duration": 45, "gainDb": -12 })
    });
    json!({
        "format": "uncut/0", "name": "Many items", "textLooks": 1,
        "canvas": { "width": 1920, "height": 1080, "fps": 30 },
        "media": [{ "id": "plain", "kind": "video", "name": "plain.mp4", "path": "media/plain.mp4",
            "probe": { "frames": MEDIA_FRAMES, "fps": 30, "width": 1280, "height": 720,
                "hasAudio": true } }],
        "tracks": [
            { "id": "text", "kind": "text", "name": "Text", "items": titles },
            { "id": "overlay", "kind": "video", "name": "Overlay", "items": overlays },
            { "id": "main", "kind": "video", "role": "main", "name": "Main", "items": cuts },
            { "id": "sound", "kind": "audio", "name": "Sound", "items": sounds },
        ],
    })
}

fn main() {
    let modules = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../spec/modules/builtin");
    let modules = Modules::load(&PathBuf::from(modules)).expect("the built-in modules");
    let project = Project::from_value(project()).expect("a project");
    let project = Arc::new(project);
    let edits = [
        (
            "split",
            json!({ "op": "split_item", "item": "cut-500", "at": 10, "newId": "half" }),
        ),
        (
            "trim",
            json!({ "op": "trim_item", "item": "cut-500", "edge": "end", "frames": 5 }),
        ),
        (
            "rename",
            json!({ "op": "update_project", "set": { "name": "Film" } }),
        ),
    ];
    for (name, op) in edits {
        let ops = [Op::from_value(op).expect("an op")];
        for actor in [Actor::User, Actor::Agent] {
            let mut times: Vec<Duration> = (0..EDITS)
                .map(|_| {
                    let started = Instant::now();
                    let edited = apply_edit(Base::Project(&project), &ops, actor, &modules);
                    black_box(edited.expect("a valid edit"));
                    started.elapsed()
                })
                .collect();
            times.sort();
            let (middle, late, last) =
                (times[EDITS / 2], times[EDITS * 99 / 100], times[EDITS - 1]);
            println!(
                "{name} by {actor:?}: median {middle:?}, 99 of 100 within {late:?}, slowest {last:?}"
            );
        }
    }
}
