//! What a mix of six tracks costs, plain and with an EQ, a compressor and noise removal on each:
//! once as fast as it goes, as in an export, and once playing.
//! `cargo run --release -p uncut-audio --example mix_load`

use std::path::Path;
use std::process::Command;
use std::sync::Arc;
use std::thread::sleep;
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use uncut_audio::{BLOCK, FinishedMix, LiveMix, OpenSound, RATE};
use uncut_core::Timeline;
use uncut_media::tools::Tools;
use uncut_media::{MediaAddress, MediaFile};
use uncut_model::Project;

const TRACKS: usize = 6;
const SECONDS: u32 = 120;
const PLAYED: Duration = Duration::from_secs(20);
const FPS: u32 = 30;

type Failure = Box<dyn std::error::Error>;

fn main() -> Result<(), Failure> {
    let tools = Tools::from_environment();
    let folder = tempfile::tempdir()?;
    for track in 0..TRACKS {
        make_media(&tools, folder.path(), track)?;
    }
    for (name, effects) in [("plain", json!([])), ("with effects", effects())] {
        println!("{name}");
        let project = Project::from_file_text(&project(&effects).to_string())?;
        let timeline = Arc::new(Timeline::new(&Arc::new(project)));
        export(&timeline, open(&tools, folder.path()));
        play(&timeline, open(&tools, folder.path()));
    }
    Ok(())
}

fn export(timeline: &Arc<Timeline>, open: OpenSound) {
    let start = (Instant::now(), used());
    let mut mix = FinishedMix::new(open);
    mix.set_timeline(Arc::clone(timeline), Arc::default());
    let mut block = [[0.0; 2]; BLOCK];
    let mut loudest = 0.0_f32;
    while mix.position() < u64::from(SECONDS * RATE) {
        mix.read(&mut block);
        loudest = loudest.max(mix.meters().peak[0]);
    }
    assert!(mix.take_errors().is_empty() && loudest > 0.1);
    drop(mix);
    sleep(Duration::from_millis(300));
    let took = start.0.elapsed().as_secs_f64() - 0.3;
    let speed = f64::from(SECONDS) / took;
    println!(
        "export: {SECONDS} s of {TRACKS} tracks in {took:.2} s, {speed:.0} times as fast as it plays"
    );
    report(start.1, f64::from(SECONDS), "of a second of sound");
}

fn play(timeline: &Arc<Timeline>, open: OpenSound) {
    let start = used();
    let live = LiveMix::new(open, None, Arc::new(|event| println!("{event:?}")));
    live.show(Arc::clone(timeline), Arc::default());
    live.cue(0);
    live.roll();
    sleep(PLAYED);
    assert!(live.levels().is_some());
    drop(live);
    sleep(Duration::from_millis(300));
    report(start, PLAYED.as_secs_f64(), "of a core while it plays");
}

fn report((own, decoders): (f64, f64), seconds: f64, of: &str) {
    let (own_now, decoders_now) = used();
    println!(
        "  mix {:.2} %, decoders {:.2} % {of}",
        (own_now - own) / seconds * 100.0,
        (decoders_now - decoders) / seconds * 100.0,
    );
}

/// Processor time in seconds: of this program, and of the children that have ended.
fn used() -> (f64, f64) {
    let seconds = |time: libc::timeval| time.tv_sec as f64 + time.tv_usec as f64 / 1e6;
    let of = |who| {
        // SAFETY: a zeroed rusage is a valid one, and it lives through the call.
        let usage = unsafe {
            let mut usage = std::mem::zeroed::<libc::rusage>();
            libc::getrusage(who, &raw mut usage);
            usage
        };
        seconds(usage.ru_utime) + seconds(usage.ru_stime)
    };
    (of(libc::RUSAGE_SELF), of(libc::RUSAGE_CHILDREN))
}

/// AAC, two of the tracks at 44.1 kHz.
fn make_media(tools: &Tools, folder: &Path, track: usize) -> Result<(), Failure> {
    let rate = if track < 2 { 44_100 } else { 48_000 };
    let pitch = 110 * (track + 1);
    let tone = format!(
        "aevalsrc='0.2*sin({pitch}*2*PI*t)*(1+sin(3*t))|0.2*sin({pitch}*3*PI*t)':s={rate}:d={SECONDS}"
    );
    let made = Command::new(tools.ffmpeg()?)
        .args([
            "-v", "error", "-nostdin", "-threads", "2", "-f", "lavfi", "-i",
        ])
        .args([&tone, "-c:a", "aac"])
        .arg(folder.join(format!("{track}.m4a")))
        .status()?;
    if made.success() {
        Ok(())
    } else {
        Err("ffmpeg made no sound".into())
    }
}

fn effects() -> Value {
    json!([
        { "module": "audio.eq", "params": {
            "lowCutHz": 80, "lowGainDb": 3, "midGainDb": -4, "highGainDb": 2, "highCutHz": 15000,
        } },
        { "module": "audio.compressor", "params": { "thresholdDb": -24 } },
        { "module": "audio.denoise" },
    ])
}

fn project(effects: &Value) -> Value {
    let tracks = (0..TRACKS).map(|track| {
        json!({
            "id": format!("track-{track}"), "kind": "audio", "name": "sound",
            "mixer": { "gainDb": -3, "pan": track as f64 / 5.0 - 0.5, "effects": effects },
            "items": [{
                "id": format!("item-{track}"), "type": "audio", "media": track.to_string(),
                "in": 0, "start": 0, "duration": SECONDS * FPS, "fadeIn": 30, "fadeOut": 30,
                "gainKeys": [{ "frame": 0, "db": -6 }, { "frame": 900, "db": 2 }],
            }],
        })
    });
    let media = (0..TRACKS).map(|track| {
        json!({
            "id": track.to_string(), "name": "sound", "path": format!("{track}.m4a"),
            "kind": "audio", "probe": { "frames": SECONDS * FPS, "hasAudio": true },
        })
    });
    json!({
        "format": "uncut/0", "name": "six tracks",
        "canvas": { "width": 1920, "height": 1080, "fps": FPS },
        "tracks": tracks.collect::<Vec<_>>(), "media": media.collect::<Vec<_>>(),
    })
}

fn open(tools: &Tools, folder: &Path) -> OpenSound {
    let (tools, folder) = (tools.clone(), folder.to_owned());
    Arc::new(move |id, _| {
        let address = MediaAddress::File(folder.join(format!("{id}.m4a")));
        MediaFile::open(&address, &tools)?.sound()
    })
}
