//! What the player costs in a window: `player_load <project> <scenario> [seconds] [--live]
//! [--proxies <folder>] [--size <points>x<points>]`. The window never takes the focus, and without
//! `--live` nobody sees it and a timer stands in for the display. The sound is muted.
//!
//! Scenarios: `play` plays the whole project, `memory` does too and asks for the memory (each answer goes to
//! the error output), `pause` plays 5 seconds and rests, `idle` only opens,
//! `scrub` and `seek` measure how long pictures and playback take to come, `sweep` drags the playhead
//! to and fro over the whole project, `sync` compares clicks and pictures of a film it makes itself.
//! It prints `process <pid>` when `judge/load/usage.py` may begin, and one line of JSON at the end.
#![cfg(target_os = "macos")]

use std::error::Error;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, OnceLock};
use std::thread;
use std::time::{Duration, Instant};

use objc2::{MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{
    NSApplication, NSApplicationActivationPolicy, NSBackingStoreType, NSColor, NSView, NSWindow,
    NSWindowStyleMask,
};
use objc2_foundation::{NSPoint, NSRect, NSSize};
use serde_json::{Value, json};
use uncut_core::Timeline;
use uncut_engine::test_support::{
    Clicks, Entry, News, NumberScreen, Reel, SIZE, Shelf, clip, film, make_click_film,
    offset_between, wait_until, whole_view,
};
use uncut_engine::{Pacer, Platform, Player, PlayerStats, Program, Surface, View, timer_pacer};
use uncut_mac::sound::SystemOutput;
use uncut_mac::viewer::{Paced, VideoView};
use uncut_media::LanePool;
use uncut_media::test_support::Random;
use uncut_media::tools::Tools;
use uncut_model::{JsonField, Project};

type Failure = Box<dyn Error + Send + Sync>;

struct Options {
    project: PathBuf,
    scenario: String,
    seconds: f64,
    is_live: bool,
    proxies: Option<PathBuf>,
    size: (f64, f64),
}

fn main() -> Result<(), Failure> {
    let options = read_options()?;
    let of_others = decoder_services();
    let main = MainThreadMarker::new().ok_or("not the main thread")?;
    let app = NSApplication::sharedApplication(main);
    app.setActivationPolicy(NSApplicationActivationPolicy::Accessory);
    let clicks = Clicks::default();
    let player = Player::start(
        platform(&clicks)?,
        Arc::clone(&shelf(&options)?) as _,
        told(),
    )?;
    let window = open_window(main, &options);
    let view = VideoView::open(window.backingScaleFactor())?;
    let run = Run {
        of_others,
        player: player.clone(),
        reel: Reel::default(),
        clicks,
    };
    let _screen = attach(&run, &view, &window, &options);
    let worker = thread::spawn(move || {
        let ended = run.scenario(&options);
        drop(run);
        match &ended {
            Ok(report) => println!("{report}"),
            Err(error) => eprintln!("{error}"),
        }
        std::process::exit(i32::from(ended.is_err()));
    });
    app.run();
    worker.join().map_err(|_| "the scenario failed")?;
    Ok(())
}

fn read_options() -> Result<Options, Failure> {
    let mut arguments = std::env::args().skip(1);
    let mut next = |what: &str| arguments.next().ok_or(format!("{what} is missing"));
    let mut options = Options {
        project: next("the project")?.into(),
        scenario: next("the scenario")?,
        seconds: 60.0,
        is_live: false,
        proxies: None,
        size: (960.0, 540.0),
    };
    while let Ok(option) = next("") {
        match option.as_str() {
            "--live" => options.is_live = true,
            "--proxies" => options.proxies = Some(next("the folder")?.into()),
            "--size" => {
                let size = next("the size")?;
                let (width, height) = size.split_once('x').ok_or("<points>x<points>")?;
                options.size = (width.parse()?, height.parse()?);
            }
            seconds => options.seconds = seconds.parse()?,
        }
    }
    Ok(options)
}

fn platform(clicks: &Clicks) -> Result<Platform, Failure> {
    let clicks = clicks.clone();
    let sound = move || {
        let clicks = clicks.clone();
        let listener = move |samples: &[[f32; 2]], at| clicks.listen(samples, at);
        Ok(Box::new(SystemOutput::for_a_listener(Box::new(listener))) as _)
    };
    Ok(Platform {
        sound: Some(Arc::new(sound)),
        ..uncut_mac::platform(Tools::from_environment())?
    })
}

fn told() -> uncut_engine::TellPlayer {
    let news = News::default();
    let tell = news.teller();
    Arc::new(move |event| {
        tell(event);
        for trouble in news.take_troubles() {
            eprintln!("{trouble}");
        }
    })
}

fn is_sync(options: &Options) -> bool {
    options.scenario == "sync"
}

fn project_of(path: &Path) -> Result<Project, Failure> {
    let text = std::fs::read_to_string(path.join("project.json"))?;
    let project = Project::from_value(serde_json::from_str(&text)?);
    Ok(project.map_err(|error| error.to_string())?)
}

fn shelf(options: &Options) -> Result<Arc<Shelf>, Failure> {
    let shelf = Shelf::default();
    if is_sync(options) {
        shelf.put_file("clicks", options.project.clone());
        return Ok(Arc::new(shelf));
    }
    shelf.put_graphics(options.project.join("graphics"));
    for media in &project_of(&options.project)?.media {
        let original = options.project.join(&media.path);
        let name = original.file_name().map(PathBuf::from);
        let folder = options.proxies.as_ref();
        let proxy = folder.zip(name).map(|(folder, name)| folder.join(name));
        let entry = Entry {
            proxy: proxy.filter(|proxy| proxy.exists()),
            original: Some(original),
            reversed: None,
        };
        shelf.put(&media.id, entry);
    }
    Ok(Arc::new(shelf))
}

fn open_window(main: MainThreadMarker, options: &Options) -> objc2::rc::Retained<NSWindow> {
    let size = NSSize::new(options.size.0, options.size.1);
    let frame = NSRect::new(NSPoint::new(80.0, 80.0), size);
    // SAFETY: a window made here, kept until the process ends, and not released when it closes.
    let window = unsafe {
        let window = NSWindow::initWithContentRect_styleMask_backing_defer(
            NSWindow::alloc(main),
            frame,
            NSWindowStyleMask::Borderless,
            NSBackingStoreType::Buffered,
            false,
        );
        window.setReleasedWhenClosed(false);
        window
    };
    window.setBackgroundColor(Some(&NSColor::blackColor()));
    window.setIgnoresMouseEvents(true);
    if !options.is_live {
        window.setAlphaValue(0.0);
    }
    window
}

enum Screen {
    Window,
    Numbers(#[expect(dead_code, reason = "dropping it detaches it")] Surface<NumberScreen>),
}

fn attach(run: &Run, view: &VideoView, window: &NSWindow, options: &Options) -> Screen {
    let size = NSSize::new(options.size.0, options.size.1);
    if let Some(content) = window.contentView() {
        // SAFETY: the view is alive, and both belong to the main thread.
        let shown = unsafe { view.as_ptr().cast::<NSView>().as_ref() };
        content.addSubview(shown);
    }
    view.set_frame(NSRect::new(NSPoint::ZERO, size));
    window.orderFrontRegardless();
    let pacer: Box<dyn Pacer> = if options.is_live {
        view.display_pacer()
    } else {
        Box::new(Paced(timer_pacer(60.0)))
    };
    if is_sync(options) {
        let (pacer, screen) = run.reel.watch(pacer, SIZE);
        let surface = run.player.attach(screen, Box::new(pacer));
        run.player.set_view(whole_view());
        return Screen::Numbers(surface);
    }
    view.attach(&run.player, pacer);
    let scale = window.backingScaleFactor();
    let (width, height) = (size.width * scale, size.height * scale);
    run.player.set_view(View {
        layer: (width.round() as u32, height.round() as u32),
        picture: uncut_core::clip_box::Rect {
            x: 0.0,
            y: 0.0,
            w: width,
            h: height,
        },
        letterbox: [0.0, 0.0, 0.0, 1.0],
    });
    Screen::Window
}

struct Run {
    /// The decoder services that other programs had when this one began.
    of_others: Vec<String>,
    player: Player,
    reel: Reel,
    clicks: Clicks,
}

impl Run {
    fn scenario(&self, options: &Options) -> Result<Value, Failure> {
        if is_sync(options) {
            return Ok(self.sync(options));
        }
        let project = Arc::new(project_of(&options.project)?);
        let timeline = Arc::new(Timeline::new(&project));
        let frames = timeline.layout().duration;
        self.player.show(Program::Timeline(Arc::clone(&timeline)));
        self.player.last_picture();
        self.find_own_decoder_service();
        let length = Duration::from_secs_f64(options.seconds);
        Ok(match options.scenario.as_str() {
            "idle" => self.idle(length),
            "play" => self.play(false),
            "memory" => self.play(true),
            "pause" => self.pause(length),
            "scrub" => self.scrub(frames),
            "seek" => self.seek(&timeline),
            "sweep" => self.sweep(frames),
            other => return Err(format!("no scenario {other}").into()),
        })
    }

    /// Every program gets a service of its own with its first decoder.
    fn find_own_decoder_service(&self) {
        let mut services = decoder_services();
        services.retain(|service| !self.of_others.contains(service));
        OWN.get_or_init(|| services);
    }

    fn idle(&self, length: Duration) -> Value {
        thread::sleep(Duration::from_secs(12));
        let before = self.player.stats();
        announce();
        thread::sleep(length);
        json!({ "drawn": self.player.stats().drawn - before.drawn, "memory": memory() })
    }

    /// Asking for the memory takes processor time of its own.
    fn play(&self, asks_for_memory: bool) -> Value {
        let before = self.player.stats();
        announce();
        let asked = Instant::now();
        self.player.play(1.0);
        let is_waiting = || self.player.position().waiting;
        wait_until("on", || !is_waiting());
        let waited = asked.elapsed();
        let mut most = Memory::default();
        while self.player.position().rate != 0.0 {
            thread::sleep(Duration::from_secs(2));
            if asks_for_memory {
                let now = Memory::now();
                eprintln!("{:.0} {}", self.player.position().frame, now.json());
                most = most.with(&now);
            }
        }
        let stats = report(&before, &self.player.stats());
        json!({ "startMs": millis(waited), "stats": stats, "memory": most.json() })
    }

    fn pause(&self, length: Duration) -> Value {
        self.player.play(1.0);
        thread::sleep(Duration::from_secs(5));
        let playing = memory();
        self.player.pause();
        thread::sleep(Duration::from_secs(1));
        let paused = memory();
        thread::sleep(Duration::from_secs(10));
        let rested = memory();
        let before = self.player.stats();
        announce();
        thread::sleep(length);
        let drawn = self.player.stats().drawn - before.drawn;
        json!({ "playing": playing, "after1s": paused, "after11s": rested, "drawn": drawn })
    }

    /// Each time until the picture is there, read back from the GPU.
    fn scrub(&self, frames: f64) -> Value {
        let mut random = Random::new(7);
        let mut waits = Vec::new();
        let mut place = 0.0;
        for step in 0..200 {
            let far = random.share() * frames;
            place = if step % 20 == 0 {
                far
            } else {
                (place + 7.0) % frames
            };
            let asked = Instant::now();
            self.player.scrub(place);
            self.player.last_picture();
            waits.push(asked.elapsed());
        }
        self.player.end_scrub();
        json!({ "scrub": spread(waits), "arrows": self.arrows(place) })
    }

    /// As a hand does it: 60 moves a second, one way in four seconds.
    fn sweep(&self, frames: f64) -> Value {
        const LENGTH: Duration = Duration::from_secs(15);
        let before = self.player.stats();
        let started = Instant::now();
        while started.elapsed() < LENGTH {
            let way = started.elapsed().as_secs_f64() / 4.0 % 2.0;
            let share = if way < 1.0 { way } else { 2.0 - way };
            self.player.scrub((0.05 + 0.9 * share) * frames);
            thread::sleep(Duration::from_millis(16));
        }
        let drawn = self.player.stats().drawn - before.drawn;
        let asked = Instant::now();
        self.player.end_scrub();
        self.player.last_picture();
        json!({ "drawn": drawn, "lastMs": millis(asked.elapsed()), "memory": memory() })
    }

    /// One frame after another, read back from the GPU as well.
    fn arrows(&self, place: f64) -> Value {
        const STEPS: u32 = 60;
        let step_to = |frame: f64| {
            let asked = Instant::now();
            self.player.seek(frame);
            self.player.last_picture();
            asked.elapsed()
        };
        let start = place.max(f64::from(STEPS));
        step_to(start);
        let back = (1..=STEPS).map(|step| step_to(start - f64::from(step)));
        let back = spread(back.collect());
        let on = (1..=STEPS).map(|step| step_to(start - f64::from(STEPS - step)));
        json!({ "back": back, "on": spread(on.collect()) })
    }

    /// Each time from the call until it plays: from places shortly before a cut where the picture
    /// has long been there, and at once after a jump to anywhere.
    fn seek(&self, timeline: &Timeline) -> Value {
        const BEFORE_A_CUT: f64 = 6.0;
        let frames = timeline.layout().duration;
        let playing = timeline.items_in(0.0..frames);
        let on_main = playing.iter().filter(|playing| playing.track.is_main());
        let mut cuts: Vec<_> = on_main.map(|playing| playing.frames.start).collect();
        cuts.sort_by(f64::total_cmp);
        let before_cuts = (0..8).map(|k| cuts[4 + k * 5] - BEFORE_A_CUT);
        let mut random = Random::new(7);
        let anywhere = (0..30).map(|_| (random.share() * (frames - 60.0)).floor());
        json!({
            "fromRest": self.starts(before_cuts, Duration::from_millis(500)),
            "atOnce": self.starts(anywhere, Duration::ZERO),
        })
    }

    fn starts(&self, places: impl Iterator<Item = f64>, rest: Duration) -> Value {
        let (mut waits, mut stalled) = (Vec::new(), Vec::new());
        for place in places {
            self.player.seek(place);
            if !rest.is_zero() {
                self.player.last_picture();
                thread::sleep(rest);
            }
            let before = self.player.stats();
            let asked = Instant::now();
            self.player.play(1.0);
            wait_until("on", || !self.player.position().waiting);
            waits.push(asked.elapsed());
            thread::sleep(Duration::from_millis(1200));
            self.player.pause();
            stalled.push(self.player.stats().stalled - before.stalled);
        }
        json!({ "wait": spread(waits), "stalled": spread(stalled) })
    }

    fn sync(&self, options: &Options) -> Value {
        const RATE: f64 = 28.7;
        if !options.project.exists() {
            make_click_film(options.project.clone(), RATE, options.seconds + 5.0);
        }
        let clip = clip(
            "one",
            "clicks",
            0,
            (options.seconds * 30.0) as u32,
            json!({}),
        );
        self.player.show(Program::Timeline(film(30.0, &[clip])));
        self.player.last_picture();
        self.reel.clear();
        announce();
        self.player.play(1.0);
        wait_until("on", || self.player.position().frame > 1.0);
        while self.player.position().rate != 0.0 {
            thread::sleep(Duration::from_millis(500));
        }
        let (shown, clicks) = (self.reel.shown(), self.clicks.times());
        let whole = offset_between(&shown, &clicks, RATE, 0.0);
        let first = shown.first().map_or(0, |shown| shown.at.0);
        let minutes: Vec<_> = (0..(options.seconds / 60.0).ceil() as u64)
            .map(|minute| first + minute * 60_000_000_000..first + (minute + 1) * 60_000_000_000)
            .map(|minute| {
                let part: Vec<_> = shown
                    .iter()
                    .filter(|it| minute.contains(&it.at.0))
                    .copied()
                    .collect();
                let offset = offset_between(&part, &clicks, RATE, 0.0);
                json!([offset.least * 1e3, offset.most * 1e3, offset.changes])
            })
            .collect();
        json!({
            "picturesAheadMs": [whole.least * 1e3, whole.most * 1e3],
            "changes": whole.changes,
            "clicks": clicks.len(),
            "byMinute": minutes,
            "stats": report(&PlayerStats::default(), &self.player.stats()),
        })
    }
}

fn announce() {
    println!("process {}", std::process::id());
}

fn millis(time: Duration) -> f64 {
    (time.as_secs_f64() * 1e5).round() / 100.0
}

fn spread(mut times: Vec<Duration>) -> Value {
    times.sort();
    let at = |share: f64| millis(times[((times.len() - 1) as f64 * share) as usize]);
    json!({ "p50": at(0.5), "p90": at(0.9), "p95": at(0.95), "max": at(1.0) })
}

fn report(before: &PlayerStats, now: &PlayerStats) -> Value {
    json!({
        "drawn": now.drawn - before.drawn,
        "neverShown": now.skipped - before.skipped,
        "late": now.late - before.late,
        "stalledMs": millis(now.stalled - before.stalled),
        "slowestTickMs": millis(now.slowest),
    })
}

/// In megabytes.
#[derive(Default)]
struct Memory {
    process: f64,
    decoder: f64,
    decoder_peak: f64,
    frames: u64,
    references: u64,
    decoders: usize,
}

impl Memory {
    fn now() -> Self {
        const MEGABYTE: u64 = 1024 * 1024;
        let used = LanePool::shared().used();
        let own = OWN.get().into_iter().flatten();
        let held: Vec<_> = own.map(|service| footprint(service)).collect();
        Self {
            process: footprint(&std::process::id().to_string()).0,
            decoder: held.iter().map(|(now, _)| now).sum(),
            decoder_peak: held.iter().map(|(_, peak)| peak).sum(),
            frames: used.frame_bytes / MEGABYTE,
            references: used.reference_bytes / MEGABYTE,
            decoders: used.decoders,
        }
    }

    fn with(self, other: &Self) -> Self {
        Self {
            process: self.process.max(other.process),
            decoder: self.decoder.max(other.decoder),
            decoder_peak: self.decoder_peak.max(other.decoder_peak),
            frames: self.frames.max(other.frames),
            references: self.references.max(other.references),
            decoders: self.decoders.max(other.decoders),
        }
    }

    fn json(&self) -> Value {
        json!({
            "processMb": self.process,
            "decoderServiceMb": self.decoder,
            "decoderServicePeakMb": self.decoder_peak,
            "framesMb": self.frames,
            "referencesMb": self.references,
            "decoders": self.decoders,
        })
    }
}

fn memory() -> Value {
    Memory::now().json()
}

/// The Mac's decoder service that works for this program.
static OWN: OnceLock<Vec<String>> = OnceLock::new();

fn decoder_services() -> Vec<String> {
    let found = Command::new("pgrep").arg("VTDecoderXPC").output();
    let list = found.map_or_else(|_| Vec::new(), |output| output.stdout);
    let list = String::from_utf8_lossy(&list);
    list.split_whitespace().map(str::to_owned).collect()
}

/// What a process holds now, and the most it ever held.
fn footprint(process: &str) -> (f64, f64) {
    let output = Command::new("footprint").arg(process).output();
    let text = output.map_or_else(|_| Vec::new(), |output| output.stdout);
    let text = String::from_utf8_lossy(&text);
    let after = |name: &str| {
        let found = text.lines().find_map(|line| line.split_once(name));
        found.map_or(0.0, |(_, size)| megabytes(size.trim()))
    };
    (after("phys_footprint: "), after("phys_footprint_peak: "))
}

fn megabytes(size: &str) -> f64 {
    let (number, unit) = size.split_once(' ').unwrap_or((size, "MB"));
    let number: f64 = number.parse().unwrap_or(0.0);
    match unit {
        "KB" => number / 1024.0,
        "GB" => number * 1024.0,
        _ => number,
    }
}
