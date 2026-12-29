//! How long the numbers of a frame take in a long project:
//! `cargo run --release -p uncut-core --example frame_time`

use std::hint::black_box;
use std::sync::Arc;
use std::time::{Duration, Instant};

use uncut_compat::json;
use uncut_core::{Layout, Timeline};
use uncut_model::{JsonField, Project};

const CLIPS: usize = 1000;
const TEXTS: usize = 600;
const OVERLAYS: usize = 200;
const SOUNDS: usize = 199;
const CLIP_FRAMES: usize = 90;
const WORDS: usize = 9000;
const MEASURED_FRAMES: usize = 5000;

fn list(count: usize, item: impl Fn(usize) -> String) -> String {
    (0..count).map(item).collect::<Vec<_>>().join(",")
}

fn clip(index: usize) -> String {
    let transition = match index {
        0 => "",
        index if index.is_multiple_of(3) => {
            r#""transitionIn": {"module": "transition.push-left", "duration": 20},"#
        }
        _ => r#""transitionIn": {"module": "transition.crossfade", "duration": 12},"#,
    };
    format!(
        r#"{{"id": "clip-{index}", "type": "clip", "media": "video", "in": {}, {transition}
            "duration": {CLIP_FRAMES},
            "effects": [{{"module": "effect.zoom-pulse"}}],
            "keys": [{{"frame": 0, "scale": 1}}, {{"frame": 80, "scale": 1.2, "ease": "spring"}}]}}"#,
        index * CLIP_FRAMES + 100,
    )
}

fn text(index: usize) -> String {
    format!(
        r#"{{"id": "text-{index}", "type": "text", "start": {}, "duration": 120,
            "text": "Some [[words]] of a **title** that arrive one by one",
            "animation": {{"in": {{"module": "move.word-by-word", "duration": 60}},
                           "out": {{"module": "move.rise", "duration": 60}}}}}}"#,
        index * 150,
    )
}

fn overlay(index: usize) -> String {
    format!(
        r#"{{"id": "overlay-{index}", "type": "component", "component": "component.callout",
            "start": {}, "duration": 300}}"#,
        index * 400,
    )
}

fn sound(index: usize) -> String {
    format!(
        r#"{{"id": "sound-{index}", "type": "audio", "media": "sound", "start": {},
            "duration": 200}}"#,
        index * 400,
    )
}

fn word(index: usize) -> String {
    let start = index as f64 / 3.0;
    let end = start + 0.3;
    format!(r#"{{"text": "word{index}", "start": {start}, "end": {end}}}"#)
}

fn project() -> Arc<Project> {
    let length = CLIPS * CLIP_FRAMES;
    let text = format!(
        r#"{{"format": "uncut/1", "name": "Long",
            "canvas": {{"width": 1920, "height": 1080, "fps": 30}},
            "media": [
                {{"id": "video", "kind": "video", "name": "v", "path": "v.mp4",
                  "probe": {{"frames": 200000, "width": 3840, "height": 2160}}}},
                {{"id": "sound", "kind": "audio", "name": "s", "path": "s.wav"}}],
            "tracks": [
                {{"id": "words", "kind": "text", "name": "Captions", "items": [
                    {{"id": "captions", "type": "captions", "start": 0, "duration": {length},
                      "source": "video", "mode": "word", "words": [{}]}}]}},
                {{"id": "texts", "kind": "text", "name": "Text", "items": [{}]}},
                {{"id": "overlays", "kind": "video", "name": "Overlay", "items": [{}]}},
                {{"id": "main", "kind": "video", "name": "Main", "role": "main", "items": [{}]}},
                {{"id": "sounds", "kind": "audio", "name": "Sound", "items": [{}]}}]}}"#,
        list(WORDS, word),
        list(TEXTS, text),
        list(OVERLAYS, overlay),
        list(CLIPS, clip),
        list(SOUNDS, sound),
    );
    Arc::new(Project::from_value(json::parse(&text).unwrap()).unwrap())
}

fn main() {
    let project = project();
    let items: usize = project.tracks.iter().map(|track| track.items.len()).sum();

    let started = Instant::now();
    let timeline = Timeline::new(&project);
    let prepared = started.elapsed();
    let started = Instant::now();
    black_box(timeline.visuals_at(0.0));
    let first = started.elapsed();

    let length = timeline.layout().duration as usize;
    let (mut layouts, mut visuals) = (Vec::new(), Vec::new());
    let mut shown = 0;
    for step in 0..MEASURED_FRAMES {
        let frame = (step * length / MEASURED_FRAMES) as f64;
        let started = Instant::now();
        black_box(Layout::new(&project.tracks));
        layouts.push(started.elapsed());
        let started = Instant::now();
        shown += black_box(timeline.visuals_at(frame)).len();
        visuals.push(started.elapsed());
    }

    println!("{items} items, {length} frames, {WORDS} words in captions");
    println!("preparing the timeline: {prepared:.1?}, its first frame: {first:.1?}");
    print_times("layout", layouts);
    print_times("visuals_at", visuals);
    println!(
        "{:.1} visuals a frame",
        shown as f64 / MEASURED_FRAMES as f64
    );
}

fn print_times(name: &str, mut times: Vec<Duration>) {
    times.sort();
    let at = |share: usize| times[(times.len() - 1) * share / 100];
    let (median, late, worst) = (at(50), at(99), at(100));
    println!("{name}: median {median:.1?}, 99th of 100 {late:.1?}, slowest {worst:.1?}");
}
