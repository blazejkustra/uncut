//! The player with VideoToolbox, zero-copy import and this Mac's sound output, muted.
#![cfg(target_os = "macos")]

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use uncut_core::Timeline;
use uncut_engine::test_support::{
    Clicks, Entry, News, NumberScreen, Reel, SIZE, Shelf, clip, film, make_click_film,
    offset_between, shown_number, wait_until, whole_view,
};
use uncut_engine::{Platform, Player, Program, Surface, timer_pacer};
use uncut_mac::sound::SystemOutput;
use uncut_media::test_support::{Truth, measured, media_set, tools};
use uncut_media::{LanePool, MediaTime};
use uncut_model::{JsonField, Project};

struct Stage {
    player: Player,
    shelf: Arc<Shelf>,
    news: News,
    reel: Reel,
    clicks: Clicks,
    _surface: Surface<NumberScreen>,
    /// The decoders of a process are counted together, so one stage runs at a time.
    _alone: MutexGuard<'static, ()>,
}

fn alone() -> MutexGuard<'static, ()> {
    static STAGE: Mutex<()> = Mutex::new(());
    STAGE.lock().unwrap_or_else(PoisonError::into_inner)
}

fn platform(clicks: &Clicks) -> Platform {
    let clicks = clicks.clone();
    let make = move || {
        let clicks = clicks.clone();
        let listener = move |samples: &[[f32; 2]], at| clicks.listen(samples, at);
        let output = SystemOutput::for_a_listener(Box::new(listener));
        Ok(Box::new(output) as _)
    };
    Platform {
        sound: Some(Arc::new(make)),
        ..uncut_mac::platform(tools()).expect("a GPU")
    }
}

impl Stage {
    fn new() -> Self {
        let alone = alone();
        let (shelf, news) = (Shelf::of_the_media_set(), News::default());
        let (reel, clicks) = (Reel::default(), Clicks::default());
        let player = Player::start(platform(&clicks), Arc::clone(&shelf) as _, news.teller());
        let player = player.expect("a player");
        let (pacer, screen) = reel.watch(timer_pacer(60.0), SIZE);
        let surface = player.attach(screen, Box::new(pacer));
        player.set_view(whole_view());
        Self {
            player,
            shelf,
            news,
            reel,
            clicks,
            _surface: surface,
            _alone: alone,
        }
    }

    fn show(&self, timeline: &Arc<Timeline>) {
        self.player.show(Program::Timeline(Arc::clone(timeline)));
    }

    fn play_until(&self, frame: f64) {
        self.player.play(1.0);
        wait_until("there", || self.player.position().frame >= frame);
    }
}

/// 500 places in films of every rate, at every speed and in ramps, with the moment of the file the
/// TypeScript core shows there. `judge/ts/player-seeks.ts` writes them.
#[test]
fn a_seek_shows_the_very_frame_the_typescript_core_names() {
    let cases: Value = serde_json::from_str(include_str!("seeks.json")).expect("the seeks");
    let stage = Stage::new();
    let films: Vec<_> = list(&cases["films"])
        .iter()
        .map(|project| Project::from_value(project.clone()).expect("a project"))
        .map(|project| Arc::new(Timeline::new(&Arc::new(project))))
        .collect();
    let truths: Vec<_> = list(&cases["films"][0]["media"])
        .iter()
        .map(|media| text(&media["id"]))
        .map(|name| (name, Truth::of(name)))
        .collect();
    let mut on_show = None;
    for (index, seek) in list(&cases["seeks"]).iter().enumerate() {
        let film = seek["film"].as_u64();
        if on_show != film {
            on_show = film;
            stage.show(&films[film.expect("a film") as usize]);
        }
        let frame = seek["frame"].as_f64().expect("a frame");
        let seconds = seek["seconds"].as_f64().expect("a time");
        let media = text(&seek["media"]);
        let (_, truth) = truths.iter().find(|(name, _)| *name == media).expect("one");
        let expected = truth.number_at(MediaTime::from_seconds(seconds));
        stage.player.seek(frame);
        let shown = shown_number(&stage.player);
        assert_eq!(shown, expected, "seek {index}: {media} at {seconds} s");
    }
    assert_eq!(stage.news.troubles(), Vec::<String>::new());
}

fn list(value: &Value) -> &Vec<Value> {
    value.as_array().expect("a list")
}

fn text(value: &Value) -> &str {
    value.as_str().expect("a text")
}

#[test]
fn a_fast_drag_ends_on_the_right_frame_in_time() {
    let stage = Stage::new();
    stage.show(&film(
        30.0,
        &[clip("one", "hevc-10bit.mov", 0, 240, json!({}))],
    ));
    shown_number(&stage.player);
    let mut waits = Vec::new();
    for round in 0..20_u32 {
        for step in 0..10_u32 {
            let place = (round * 37 + step * 23) % 240;
            stage.player.scrub(f64::from(place));
            thread::sleep(Duration::from_millis(4));
        }
        let last = (round * 61 + 7) % 240;
        let started = Instant::now();
        stage.player.scrub(f64::from(last));
        assert_eq!(shown_number(&stage.player), last);
        waits.push(started.elapsed());
    }
    stage.player.end_scrub();
    waits.sort();
    let (median, p95) = (waits[10], waits[18]);
    println!("after a drag: median {median:?}, p95 {p95:?}");
    assert!(p95 < Duration::from_millis(250), "{waits:?}");
}

#[test]
fn pictures_and_the_macs_sound_leave_together() {
    measured(pictures_and_clicks_are_together);
}

fn pictures_and_clicks_are_together() {
    const RATE: f64 = 28.7;
    let folder = tempfile::tempdir().expect("a folder");
    let path: PathBuf = make_click_film(folder.path().join("clicks.mov"), RATE, 8.0);
    let stage = Stage::new();
    stage.shelf.put_file("clicks", path);
    stage.show(&film(30.0, &[clip("one", "clicks", 0, 240, json!({}))]));
    shown_number(&stage.player);
    stage.reel.clear();
    stage.play_until(200.0);
    stage.player.pause();
    let offset = offset_between(&stage.reel.shown(), &stage.clicks.times(), RATE, 0.0);
    println!("pictures ahead of the sound: {offset:?}");
    assert!(offset.changes > 100, "{offset:?}");
    assert!(offset.least < 0.005 && offset.most > -0.005, "{offset:?}");
    assert!(offset.most - offset.least < 0.004, "{offset:?}");
}

#[test]
fn ten_seconds_after_a_pause_the_decoders_are_gone_and_come_back() {
    let stage = Stage::new();
    let clips: Vec<_> = ["h264-bframes.mp4", "hevc-10bit.mov", "h264-one-gop.mp4"]
        .iter()
        .enumerate()
        .map(|(index, media)| clip(&format!("clip-{index}"), media, 0, 40, json!({})))
        .collect();
    stage.show(&film(30.0, &clips));
    stage.play_until(20.0);
    assert!(LanePool::shared().used().decoders >= 2);
    stage.player.pause();
    let paused = Instant::now();
    wait_until("closed", || {
        let used = LanePool::shared().used();
        (used.decoders, used.reference_bytes) == (0, 0)
    });
    assert!(paused.elapsed() > Duration::from_secs(9), "too early");
    wait_until("the lanes are gone", || stage.player.stats().lanes <= 1);
    for frame in [30.0, 45.0, 100.0] {
        stage.player.seek(frame);
        assert_eq!(shown_number(&stage.player), frame as u32 % 40);
    }
}

#[test]
fn no_decoder_is_left_behind() {
    let stage = Stage::new();
    let one = |media: &str| film(30.0, &[clip("one", media, 0, 200, json!({}))]);
    let films = [one("h264-bframes.mp4"), one("hevc-10bit.mov")];
    for round in 0..30 {
        stage.show(&films[round % 2]);
        stage.player.seek((round * 6) as f64);
        assert_eq!(shown_number(&stage.player), round as u32 * 6);
        stage.player.play(if round % 3 == 0 { 2.0 } else { 1.0 });
        thread::sleep(Duration::from_millis(40));
        stage.player.pause();
    }
    let used = LanePool::shared().used();
    assert!(used.decoders <= 5, "{used:?}");
    let Stage {
        player,
        _surface,
        _alone,
        ..
    } = stage;
    drop(_surface);
    drop(player);
    wait_until("closed", || {
        let used = LanePool::shared().used();
        used.decoders == 0 && used.frame_bytes == 0
    });
}

/// White, so its number is one no other film shows, and with many frames to refer to.
fn make_large_film(path: PathBuf) -> PathBuf {
    let made = Command::new(tools().ffmpeg().expect("ffmpeg"))
        .args(["-v", "error", "-nostdin", "-y", "-f", "lavfi", "-i"])
        .arg("color=white:size=3840x2160:rate=30:duration=4,format=yuv420p")
        .args(["-c:v", "libx264", "-preset", "veryfast", "-threads", "2"])
        .args(["-refs", "4", "-bf", "3", "-g", "30"])
        .arg(&path)
        .status();
    assert!(made.expect("ffmpeg runs").success());
    path
}

fn five_layers(media: &str) -> Arc<Timeline> {
    let track = |index: usize| {
        let mut track = json!({
            "id": format!("track-{index}"), "kind": "video", "name": "Layer",
            "items": [clip(&format!("clip-{index}"), media, 0, 120, json!({ "start": 0 }))],
        });
        if index == 4 {
            track["role"] = json!("main");
        }
        track
    };
    let project = json!({
        "format": "uncut/0", "name": "Layers",
        "canvas": { "width": SIZE.0, "height": SIZE.1, "fps": 30 },
        "media": [{
            "id": media, "kind": "video", "name": media, "path": media,
            "probe": { "frames": 120, "width": 3840, "height": 2160 },
        }],
        "tracks": (0..5).map(track).collect::<Vec<_>>(),
    });
    let project = Project::from_value(project).expect("a project");
    Arc::new(Timeline::new(&Arc::new(project)))
}

fn known_megabytes() -> u64 {
    let used = LanePool::shared().used();
    (used.reference_bytes + used.frame_bytes) / 1024 / 1024
}

#[test]
fn large_layers_play_their_proxies_from_the_start_and_rest_on_their_originals() {
    const WHITE: u32 = 0xffff;
    let folder = tempfile::tempdir().expect("a folder");
    let large = make_large_film(Path::join(folder.path(), "large.mp4"));
    let stage = Stage::new();
    let entry = Entry {
        original: Some(large),
        proxy: Some(media_set().join("h264-bframes.mp4")),
        reversed: None,
    };
    stage.shelf.put("large", entry);
    stage.show(&five_layers("large"));
    assert_eq!(shown_number(&stage.player), WHITE);
    assert!(known_megabytes() > 400, "{}", known_megabytes());
    thread::sleep(Duration::from_millis(500));
    // The size of the originals that go on changes at their next sync sample, at frame 30.
    stage.play_until(60.0);
    let while_playing = known_megabytes();
    assert!(while_playing < 320, "{while_playing}");
    stage.play_until(100.0);
    stage.player.pause();
    assert_eq!(shown_number(&stage.player), WHITE);
}
