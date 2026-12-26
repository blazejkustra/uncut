//! How long the plan of one mouse move takes in a project of 2,000 items, with the draft that a
//! window draws: `cargo run --release -p uncut-core --example plan_time`

use std::collections::HashSet;
use std::hint::black_box;
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use uncut_core::plan::{BeatMap, Beats, Desk, Drag, Plan, Planned, Snap};
use uncut_model::{Edge, Frame, Id, JsonField, Project};

const CUTS: usize = 1000;
const CUT_FRAMES: usize = 15;
const TITLES: usize = 500;
const OVERLAYS: usize = 300;
const SOUNDS: usize = 200;
const MEDIA_FRAMES: usize = 1800;
const MOVES: usize = 500;

fn spread(count: usize, index: usize) -> usize {
    60 + index * (CUTS * CUT_FRAMES - 120) / count
}

fn items(count: usize, item: impl Fn(usize) -> Value) -> Value {
    (0..count).map(item).collect()
}

fn project() -> Value {
    let from = |index: usize| (index * 37) % (MEDIA_FRAMES - 60);
    let cuts = items(CUTS, |index| {
        let link = (index < SOUNDS).then(|| format!("link-{index}"));
        json!({ "id": format!("cut-{index}"), "type": "clip", "media": "plain",
            "in": from(index), "duration": CUT_FRAMES, "link": link })
    });
    let titles = items(TITLES, |index| {
        json!({ "id": format!("title-{index}"), "type": "text", "start": spread(TITLES, index),
            "duration": 20, "text": format!("Line {index}"), "style": { "size": 96 } })
    });
    let overlays = items(OVERLAYS, |index| {
        json!({ "id": format!("overlay-{index}"), "type": "clip", "media": "plain",
            "in": from(index), "start": spread(OVERLAYS, index), "duration": 30, "mute": true })
    });
    let sounds = items(SOUNDS, |index| {
        json!({ "id": format!("sound-{index}"), "type": "audio", "media": "plain",
            "in": from(index), "start": index * CUT_FRAMES, "duration": CUT_FRAMES,
            "link": format!("link-{index}") })
    });
    json!({
        "format": "uncut/0", "name": "Many items", "textLooks": 1,
        "canvas": { "width": 1920, "height": 1080, "fps": 30 },
        "media": [{ "id": "plain", "kind": "video", "name": "plain.mp4", "path": "media/plain.mp4",
            "probe": { "frames": MEDIA_FRAMES, "fps": 30, "hasAudio": true } }],
        "tracks": [
            { "id": "text", "kind": "text", "name": "Text", "items": titles },
            { "id": "overlay", "kind": "video", "name": "Overlay", "items": overlays },
            { "id": "main", "kind": "video", "role": "main", "name": "Main", "items": cuts },
            { "id": "sound", "kind": "audio", "name": "Sound", "items": sounds },
        ],
    })
}

fn without_nulls(value: Value) -> Value {
    match value {
        Value::Object(fields) => {
            let fields = fields.into_iter().filter(|(_, value)| !value.is_null());
            fields
                .map(|(key, value)| (key, without_nulls(value)))
                .collect()
        }
        Value::Array(list) => list.into_iter().map(without_nulls).collect(),
        other => other,
    }
}

fn time(name: &str, mut run: impl FnMut(usize)) {
    let mut times: Vec<Duration> = (0..MOVES)
        .map(|index| {
            let started = Instant::now();
            run(index);
            started.elapsed()
        })
        .collect();
    times.sort();
    let (middle, late, last) = (times[MOVES / 2], times[MOVES * 99 / 100], times[MOVES - 1]);
    println!("{name}: median {middle:?}, 99 of 100 within {late:?}, slowest {last:?}");
}

type Drawn<'a> = (&'a str, Box<dyn Fn(Frame) -> Planned + 'a>);

fn main() {
    let project = Project::from_value(without_nulls(project())).expect("a project");
    let project = Arc::new(project);
    time("a desk for a new revision", |_| {
        black_box(Desk::new(Arc::clone(&project)));
    });
    let desk = Desk::new(Arc::clone(&project));
    let beats = BeatMap::from([(
        "plain".to_owned(),
        (0..120).map(|beat| f64::from(beat) / 2.0).collect(),
    )]);
    let beats = Beats {
        by_media: &beats,
        pixels_per_frame: 4.0,
    };
    let moving = HashSet::from(["overlay-150".to_owned()]);
    time("snap targets with beats", |_| {
        black_box(desk.snap_targets(700.0, &moving, Some(&beats)));
    });
    let snap = Snap {
        targets: desk.snap_targets(700.0, &moving, Some(&beats)),
        threshold: 1.5,
    };
    let start = desk.find("overlay-150").expect("an overlay").start;
    let group: Vec<Id> = (100..120).map(|index| format!("title-{index}")).collect();
    let lanes: Vec<Id> = project
        .tracks
        .iter()
        .map(|track| track.id.clone())
        .collect();
    let snap = Some(&snap);
    let gestures: [Drawn; 7] = [
        (
            "move an overlay",
            Box::new(|by| {
                desk.move_item("overlay-150", "overlay", start + by, snap)
                    .map(|moved| moved.plan)
            }),
        ),
        (
            "move a main clip",
            Box::new(|by| {
                desk.move_item("cut-500", "main", 7500.0 + by * 9.0, snap)
                    .map(|moved| moved.plan)
            }),
        ),
        (
            "trim a main clip with its overlays",
            Box::new(|by| {
                let trimmed = desk.trim("cut-500", Edge::End, by % 40.0, None)?;
                Ok(desk.with_overlays(trimmed.plan))
            }),
        ),
        (
            "trim a main clip with linked sound",
            Box::new(|by| {
                desk.trim("cut-50", Edge::End, -(by % 10.0) - 1.0, None)
                    .map(|trimmed| trimmed.plan)
            }),
        ),
        (
            "move 20 titles",
            Box::new(|by| {
                let drag = Drag {
                    frames: by % 10.0 + 1.0,
                    lanes_down: 0,
                    lanes: &lanes,
                };
                desk.move_group(&group, &drag, snap).map(|moved| moved.plan)
            }),
        ),
        (
            "roll a cut",
            Box::new(|by| {
                desk.roll("cut-500", by % 10.0 - 5.0)
                    .map(|shifted| shifted.plan)
            }),
        ),
        (
            "slip a clip",
            Box::new(|by| {
                desk.slip_by_drag("cut-500", by % 200.0 - 100.0)
                    .map(|shifted| shifted.plan)
            }),
        ),
    ];
    for (name, plan) in &gestures {
        time(&format!("{name}: plan"), |index| {
            let _ = black_box(plan(index as Frame));
        });
        time(&format!("{name}: plan and preview"), |index| {
            let plan = plan(index as Frame).unwrap_or_else(|_| Plan::default());
            let _ = black_box(desk.preview(&plan.ops));
        });
    }
}
