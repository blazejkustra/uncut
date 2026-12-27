//! What is heard of an edit while other programs keep the computer busy: how long a mute takes, also
//! in the middle of other changes, and whether the sound goes on while settings change. The device's
//! own delay isn't in it. The last figures are of a project too large to be urgent all the time.
//! `cargo run --release -p uncut-audio --example busy [threads that keep the computer busy]`

mod changes;
mod mute;
mod speaker;

use std::process::ExitCode;
use std::sync::Arc;
use std::thread;

use serde_json::{Value, json};
use uncut_core::Timeline;
use uncut_model::Project;

const FRAMES: u32 = speaker::SECONDS * 30;

fn main() -> ExitCode {
    let threads = std::env::args().nth(1).and_then(|count| count.parse().ok());
    for _ in 0..threads.unwrap_or(0) {
        thread::spawn(|| {
            loop {
                std::hint::spin_loop();
            }
        });
    }
    let is_quick = mute::is_heard_in_time(0) && mute::is_heard_in_time(4);
    let is_whole = changes::go_on_playing(4);
    changes::go_on_playing(24);
    if is_quick && is_whole {
        ExitCode::SUCCESS
    } else {
        println!("FAILED");
        ExitCode::FAILURE
    }
}

/// A track with every effect.
fn dressed(id: &str, media: &str, amount: f64) -> Value {
    let effects = json!([
        { "module": "audio.denoise", "params": { "amount": amount } },
        { "module": "audio.eq", "params": { "midGainDb": 12.0 * amount - 5.0, "midHz": 300 } },
        { "module": "audio.compressor", "params": { "thresholdDb": -40.0 * amount - 5.0 } },
    ]);
    track(id, media, json!({ "effects": effects }))
}

fn track(id: &str, media: &str, mixer: Value) -> Value {
    json!({
        "id": id, "kind": "audio", "name": id, "mixer": mixer,
        "items": [{
            "id": format!("in-{id}"), "type": "audio", "media": media,
            "in": 0, "start": 0, "duration": FRAMES,
        }],
    })
}

fn project(tracks: &[Value]) -> Arc<Timeline> {
    let media = ["sound", "silence"].map(|id| {
        json!({
            "id": id, "name": id, "path": format!("{id}.wav"), "kind": "audio",
            "probe": { "frames": FRAMES, "hasAudio": true },
        })
    });
    let project = json!({
        "format": "uncut/0", "name": "busy",
        "canvas": { "width": 1920, "height": 1080, "fps": 30 },
        "media": media,
        "tracks": tracks,
    });
    let project = Project::from_file_text(&project.to_string()).expect("a project");
    Arc::new(Timeline::new(&Arc::new(project)))
}
