//! The player with the parts every system has: ffmpeg's decoders, a timer and a made-up speaker.

use std::ops::Range;
use std::path::PathBuf;
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use serde_json::json;
use tempfile::TempDir;
use uncut_audio::HostTime;
use uncut_core::Timeline;
use uncut_core::clip_box::Rect;
use uncut_engine::test_support::{
    Clicks, Entry, News, Reel, SIZE, Shelf, Speaker, clip, film, make_click_film, number_of,
    offset_between, shown_number, wait_until, whole_view,
};
use uncut_engine::{
    EngineError, Grabber, Platform, Player, PlayerEvent, Program, Surface, View, timer_pacer,
};
use uncut_media::test_support::{Truth, measured, media_set, tools};
use uncut_media::{
    Decoders, Frame, FrameSource, LaneOptions, LaneState, MediaError, MediaFile, MediaTime,
    SourceInfo, Taken, first_able,
};

const DELAY: f64 = 0.12;

struct Stage {
    player: Player,
    shelf: Arc<Shelf>,
    news: News,
    reel: Reel,
    clicks: Clicks,
    _surface: Surface<uncut_engine::test_support::NumberScreen>,
}

fn platform(clicks: &Clicks) -> Platform {
    Platform {
        sound: Some(Speaker::maker(DELAY, clicks)),
        ..Platform::portable(tools()).expect("a GPU")
    }
}

impl Stage {
    fn new() -> Self {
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
        }
    }

    fn show(&self, timeline: &Arc<Timeline>) {
        self.player.show(Program::Timeline(Arc::clone(timeline)));
    }

    fn number_at(&self, frame: f64) -> u32 {
        self.player.seek(frame);
        shown_number(&self.player)
    }

    fn play_until(&self, frame: f64) {
        self.player.play(1.0);
        wait_until("there", || self.player.position().frame >= frame);
    }

    fn is_at_rest(&self) -> bool {
        let position = self.player.position();
        position.rate == 0.0 && !position.waiting
    }
}

fn main_film() -> Arc<Timeline> {
    let clips = [
        clip("one", "h264-bframes.mp4", 30, 60, json!({})),
        clip("two", "h264-29.97.mp4", 90, 60, json!({})),
        clip("three", "h264-one-gop.mp4", 0, 90, json!({ "speed": 2 })),
    ];
    film(30.0, &clips)
}

#[test]
fn a_seek_shows_the_frame_of_the_edit() {
    let stage = Stage::new();
    stage.show(&main_film());
    assert_eq!(stage.number_at(0.0), 30);
    assert_eq!(stage.number_at(59.0), 89);
    let truth = Truth::of("h264-29.97.mp4");
    let at = |frame: f64| truth.number_at(MediaTime::from_seconds(frame / 30.0));
    assert_eq!(stage.number_at(60.0), at(90.0));
    assert_eq!(stage.number_at(110.0), at(140.0));
    assert_eq!(stage.number_at(150.0), 60);
    assert_eq!(stage.number_at(7.4), 37);
}

#[test]
fn the_place_is_known_at_once_and_stays_within_the_edit() {
    let stage = Stage::new();
    stage.show(&main_film());
    let ends = [(-5.0, 0.0), (12.6, 13.0), (209.0, 209.0), (900.0, 210.0)];
    for (asked, given) in ends {
        stage.player.seek(asked);
        assert_eq!(stage.player.position().frame, given);
    }
    stage.player.skim(Some(40.0));
    assert_eq!(shown_number(&stage.player), 70);
    assert_eq!(stage.player.position().frame, 210.0);
    stage.player.skim(None);
    stage.player.seek(3.0);
    stage.player.pause();
    assert_eq!(shown_number(&stage.player), 33);
}

#[test]
fn it_plays_every_frame_to_the_end_and_begins_again_there() {
    let stage = Stage::new();
    stage.show(&film(
        30.0,
        &[clip("one", "h264-bframes.mp4", 30, 75, json!({}))],
    ));
    assert_eq!(stage.number_at(0.0), 30);
    stage.reel.clear();
    stage.player.play(1.0);
    wait_until("at the end", || {
        stage.player.position().frame == 74.0 && stage.is_at_rest()
    });
    let last = shown_number(&stage.player);
    assert_eq!(last, 104);
    let numbers = stage.reel.numbers();
    assert!(numbers.is_sorted(), "{numbers:?}");
    let missed = 74 - numbers.iter().filter(|number| **number > 30).count();
    assert!(missed <= 3, "{missed} of 74 weren't drawn");
    stage.player.play(1.0);
    assert!(stage.player.position().frame < 5.0);
}

#[test]
fn it_plays_backwards_and_fast_without_sound() {
    let stage = Stage::new();
    stage.show(&main_film());
    stage.player.seek(100.0);
    stage.player.play(-2.0);
    wait_until("on its way back", || stage.player.position().frame < 40.0);
    assert_eq!(stage.player.position().rate, -2.0);
    wait_until("at the beginning", || stage.is_at_rest());
    assert_eq!(stage.player.position().frame, 0.0);
    let started = Instant::now();
    stage.player.play(4.0);
    wait_until("at the end", || stage.is_at_rest());
    let took = started.elapsed().as_secs_f64();
    assert!((1.6..2.2).contains(&took), "{took} s");
    assert!(stage.clicks.times().is_empty());
}

struct ClickFilm {
    stage: Stage,
    _folder: TempDir,
}

/// Pictures at a rate that hits the ticks of 60 a second at ever other moments.
const CLICK_RATE: f64 = 28.7;

impl ClickFilm {
    fn new(seconds: f64) -> Self {
        let folder = TempDir::new().expect("a folder");
        let path = make_click_film(folder.path().join("clicks.mov"), CLICK_RATE, seconds);
        let stage = Stage::new();
        stage.shelf.put_file("clicks", path);
        let duration = (seconds * 30.0) as u32;
        stage.show(&film(
            30.0,
            &[clip("one", "clicks", 0, duration, json!({}))],
        ));
        Self {
            stage,
            _folder: folder,
        }
    }
}

#[test]
fn pictures_and_sound_leave_together() {
    measured(pictures_and_clicks_are_together);
}

fn pictures_and_clicks_are_together() {
    let ClickFilm { stage, _folder } = ClickFilm::new(10.0);
    for from in [0.0, 90.0] {
        stage.player.seek(from);
        shown_number(&stage.player);
        stage.reel.clear();
        stage.clicks.clear();
        stage.play_until(from + 150.0);
        stage.player.pause();
        let (shown, clicks) = (stage.reel.shown(), stage.clicks.times());
        let offset = offset_between(&shown, &clicks, CLICK_RATE, from / 30.0);
        assert!(offset.changes > 80, "{offset:?}");
        assert!(offset.least < 0.005 && offset.most > -0.005, "{offset:?}");
        assert!(offset.most - offset.least < 0.004, "{offset:?}");
    }
}

#[test]
fn after_a_seek_nothing_of_the_old_place_shows_or_counts() {
    let ClickFilm { stage, _folder } = ClickFilm::new(10.0);
    stage.play_until(40.0);
    for goal in [200.0, 100.0, 250.0] {
        stage.player.seek(goal);
        let mut position = stage.player.position();
        assert_eq!((position.frame, position.waiting), (goal, true));
        // A picture may just have been on its way.
        thread::sleep(Duration::from_millis(30));
        stage.reel.clear();
        while position.waiting {
            assert_eq!(position.frame, goal);
            position = stage.player.position();
        }
        wait_until("on", || stage.player.position().frame >= goal + 15.0);
        let first = (goal / 30.0 * CLICK_RATE + 1e-3) as u32;
        let numbers = stage.reel.numbers();
        let is_new = |number: &u32| (first..first + 25).contains(number);
        assert!(numbers.iter().all(is_new), "{goal}: {numbers:?}");
    }
}

#[test]
fn a_drag_shows_pictures_on_the_way_and_the_right_one_at_its_end() {
    let stage = Stage::new();
    stage.show(&film(
        30.0,
        &[clip("one", "h264-bframes.mp4", 0, 240, json!({}))],
    ));
    shown_number(&stage.player);
    stage.reel.clear();
    for step in 0..200 {
        stage.player.scrub(f64::from(step));
        thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(shown_number(&stage.player), 199);
    let on_the_way = stage.reel.numbers();
    assert!(on_the_way.len() >= 3, "{on_the_way:?}");
    stage.player.end_scrub();
    assert_eq!(shown_number(&stage.player), 199);
    assert!(stage.is_at_rest());
}

#[test]
fn a_drag_shows_the_proxy_and_its_end_the_original() {
    measured(drag_over_a_proxy);
}

fn drag_over_a_proxy() {
    let stage = Stage::new();
    let folder = media_set();
    let entry = Entry {
        original: Some(folder.join("h264-one-gop.mp4")),
        proxy: Some(folder.join("h264-29.97.mp4")),
        reversed: None,
    };
    stage.shelf.put("film", entry);
    stage.show(&film(30.0, &[clip("one", "film", 0, 200, json!({}))]));
    let of_the_proxy = Truth::of("h264-29.97.mp4").number_at(MediaTime::from_seconds(4.0));
    assert_ne!(of_the_proxy, 120);
    assert_eq!(stage.number_at(120.0), 120);
    wait_until("its proxy", || {
        stage.player.scrub(120.0);
        shown_number(&stage.player) == of_the_proxy
    });
    stage.player.end_scrub();
    assert_eq!(shown_number(&stage.player), 120);
}

#[test]
fn a_drag_during_playback_stands_still_and_then_goes_on() {
    let ClickFilm { stage, _folder } = ClickFilm::new(8.0);
    stage.play_until(20.0);
    stage.player.scrub(150.0);
    let held = stage.player.position();
    thread::sleep(Duration::from_millis(200));
    assert_eq!(stage.player.position(), held);
    assert_eq!((held.frame, held.rate, held.waiting), (150.0, 1.0, true));
    stage.player.end_scrub();
    wait_until("on", || stage.player.position().frame > 160.0);
}

#[test]
fn an_edit_while_it_plays_goes_on_from_the_same_place() {
    let stage = Stage::new();
    let clips = |media: &str| [clip("one", media, 0, 200, json!({}))];
    stage.show(&film(30.0, &clips("h264-bframes.mp4")));
    stage.play_until(30.0);
    let before = stage.player.position().frame;
    let started = HostTime::now();
    let mut edited = clips("h264-bframes.mp4").to_vec();
    edited[0]["in"] = json!(40);
    stage.show(&film(30.0, &edited));
    let after = stage.player.position().frame;
    let passed = (HostTime::now().0 - started.0) as f64 / 1e9 * 30.0;
    assert!((after - before - passed).abs() < 1.0, "{before} {after}");
    wait_until("on", || stage.player.position().frame > before + 30.0);
    stage.player.pause();
    let place = stage.player.position().frame;
    assert_eq!(shown_number(&stage.player), place as u32 + 40);
    stage.player.play(1.0);
    stage.show(&film(
        30.0,
        &[clip("one", "h264-bframes.mp4", 0, 20, json!({}))],
    ));
    wait_until("stopped", || stage.is_at_rest());
    assert_eq!(stage.player.position().frame, 19.0);
}

fn damaged(name: &str) -> PathBuf {
    media_set().join(name)
}

#[test]
fn a_file_that_cant_play_is_told_once_and_the_rest_plays() {
    let stage = Stage::new();
    stage.shelf.put_file("gone", "/nowhere/gone.mp4".into());
    stage.shelf.put_file("empty", damaged("empty.mp4"));
    let clips = [
        clip("one", "gone", 0, 20, json!({})),
        clip("two", "empty", 0, 20, json!({})),
        clip("three", "unknown", 0, 20, json!({})),
        clip("four", "h264-bframes.mp4", 0, 60, json!({})),
    ];
    stage.show(&film(30.0, &clips));
    stage.play_until(75.0);
    stage.player.pause();
    let place = stage.player.position().frame;
    assert_eq!(shown_number(&stage.player), place as u32 - 60);
    let failed = |event: &PlayerEvent| match event {
        PlayerEvent::Media { media, error } => Some((media.clone(), error.clone())),
        _ => None,
    };
    let mut told: Vec<_> = stage.news.all().iter().filter_map(failed).collect();
    told.sort_by(|one, other| one.0.cmp(&other.0));
    let names: Vec<_> = told.iter().map(|(media, _)| media.as_str()).collect();
    assert_eq!(names, ["empty", "gone", "unknown"], "{told:?}");
    assert!(matches!(told[1].1, MediaError::NotFound(_)), "{told:?}");
}

#[test]
fn a_file_cut_short_plays_as_far_as_it_goes_and_playback_goes_on() {
    let stage = Stage::new();
    stage.shelf.put_file("short", damaged("truncated.mp4"));
    let clips = [
        clip("one", "short", 0, 230, json!({})),
        clip("two", "h264-bframes.mp4", 0, 60, json!({})),
    ];
    stage.show(&film(30.0, &clips));
    stage.player.seek(170.0);
    stage.play_until(240.0);
    stage.player.pause();
    let place = stage.player.position().frame;
    assert_eq!(shown_number(&stage.player), place as u32 - 230);
}

#[test]
fn a_file_that_goes_missing_while_it_plays_doesnt_stop_the_rest() {
    let folder = TempDir::new().expect("a folder");
    let path = folder.path().join("film.mp4");
    std::fs::copy(media_set().join("h264-bframes.mp4"), &path).expect("a copy");
    let stage = Stage::new();
    stage.shelf.put_file("film", path);
    stage.show(&film(30.0, &[clip("one", "film", 0, 100, json!({}))]));
    stage.play_until(10.0);
    folder.close().expect("it can go");
    stage.show(&film(30.0, &[clip("one", "film", 0, 60, json!({}))]));
    wait_until("at the end", || stage.is_at_rest());
    assert_eq!(stage.player.position().frame, 59.0);
}

#[test]
fn a_reversed_clip_shows_its_copy() {
    let stage = Stage::new();
    let folder = media_set();
    let entry = Entry {
        original: Some(folder.join("h264-bframes.mp4")),
        reversed: Some(folder.join("h264-one-gop.mp4")),
        proxy: None,
    };
    stage.shelf.put("film", entry);
    let reversed = clip("one", "film", 120, 60, json!({ "reverse": true }));
    let timeline = film(30.0, &[reversed]);
    stage.show(&timeline);
    for frame in [0.0, 31.0] {
        let seconds = timeline.visuals_at(frame)[0].source;
        assert_eq!(stage.number_at(frame), (seconds * 30.0).round() as u32);
    }
}

#[test]
fn the_source_viewer_plays_one_file() {
    let stage = Stage::new();
    let program = Program::Source {
        media: "h264-bframes.mp4".into(),
        fps: 30.0,
    };
    stage.player.show(program);
    stage.player.seek(100.0);
    wait_until("open", || stage.reel.numbers().contains(&100));
    assert_eq!(stage.number_at(100.0), 100);
    assert_eq!(stage.number_at(239.0), 239);
    stage.player.show(Program::Nothing);
    assert_eq!(stage.player.position().frame, 0.0);
}

#[test]
fn nothing_is_drawn_while_nothing_changes() {
    let stage = Stage::new();
    stage.show(&main_film());
    assert_eq!(stage.number_at(20.0), 50);
    let (before, ticks) = (stage.player.stats(), stage.reel.shown().len());
    thread::sleep(Duration::from_secs(1));
    stage.show(&main_film());
    thread::sleep(Duration::from_secs(1));
    assert_eq!(stage.player.stats().drawn, before.drawn);
    let more = stage.reel.shown().len() - ticks;
    assert!(more <= 5, "{more} ticks");
}

#[test]
fn a_picture_that_found_no_drawable_comes_a_little_later() {
    let stage = Stage::new();
    stage.show(&main_film());
    assert_eq!(stage.number_at(20.0), 50);
    stage.reel.clear();
    stage.reel.withhold(3);
    stage.player.seek(21.0);
    wait_until("the picture", || stage.reel.numbers() == [51]);
}

#[test]
fn a_resize_gets_its_picture_and_another_screen_takes_over() {
    let stage = Stage::new();
    stage.show(&main_film());
    assert_eq!(stage.number_at(20.0), 50);
    assert!(stage._surface.resize((1280, 720)).is_some());
    let picture = stage.player.last_picture().expect("a picture");
    assert_eq!((picture.size, number_of(&picture)), ((1280, 720), 50));
    let other = Reel::default();
    let (pacer, screen) = other.watch(timer_pacer(60.0), SIZE);
    let surface = stage.player.attach(screen, Box::new(pacer));
    assert!(surface.resize(SIZE).is_some());
    stage.reel.clear();
    assert_eq!(stage.number_at(21.0), 51);
    assert_eq!(other.numbers(), [50, 51]);
    assert!(stage.reel.numbers().is_empty());
}

fn view_of(layer: (u32, u32), picture: [f64; 4]) -> View {
    let [x, y, w, h] = picture;
    View {
        layer,
        picture: Rect { x, y, w, h },
        ..whole_view()
    }
}

#[test]
fn a_view_for_another_size_waits_for_the_layer() {
    let stage = Stage::new();
    stage.show(&main_film());
    assert_eq!(stage.number_at(20.0), 50);
    assert!(stage._surface.resize(SIZE).is_some());
    stage.player.last_picture();
    let drawn = stage.player.stats().drawn;
    let larger = view_of((1280, 720), [128.0, 72.0, 1024.0, 576.0]);
    stage.player.set_view(larger);
    stage.player.last_picture();
    assert_eq!(stage.player.stats().drawn, drawn, "for the size it has");
    stage.reel.withhold(1);
    assert!(stage._surface.resize(larger.layer).is_none());
    wait_until("the picture that had no drawable", || {
        stage.player.stats().drawn > drawn
    });
}

#[test]
fn a_canvas_of_another_shape_is_never_stretched() {
    let stage = Stage::new();
    stage.show(&main_film());
    assert_eq!(stage.number_at(20.0), 50);
    let tall = view_of(SIZE, [230.0, 20.0, 180.0, 320.0]);
    stage.player.set_view(tall);
    let picture = stage.player.last_picture().expect("a picture");
    let is_lit = |row: u32| {
        let start = (row * SIZE.0 * 4) as usize;
        let row = &picture.rgba[start..start + SIZE.0 as usize * 4];
        row.chunks(4).any(|pixel| pixel[..3] != [0, 0, 0])
    };
    let rows: Vec<_> = (0..SIZE.1).filter(|row| is_lit(*row)).collect();
    assert_eq!(rows.len(), 101);
}

#[test]
fn the_grabber_gives_single_pictures_and_says_what_is_wrong() {
    let shelf = Shelf::of_the_media_set();
    shelf.put_file("gone", "/nowhere/gone.mp4".into());
    let platform = Platform::portable(tools()).expect("a GPU");
    let mut grabber = Grabber::new(platform, shelf).expect("a grabber");
    let timeline = main_film();
    for (frame, number) in [(59.0, 89), (0.0, 30), (150.0, 60), (30.0, 60)] {
        let picture = grabber.grab(&timeline, frame, SIZE).expect("a picture");
        assert_eq!(number_of(&picture), number);
    }
    let small = grabber.grab(&timeline, 30.0, (320, 180)).expect("one");
    assert_eq!(small.size, (320, 180));
    let gone = film(30.0, &[clip("one", "gone", 0, 20, json!({}))]);
    let error = grabber.grab(&gone, 3.0, SIZE).expect_err("no file");
    let EngineError::Media { media, error } = error else {
        panic!("{error}");
    };
    assert_eq!(media.as_deref(), Some("gone"));
    assert!(matches!(error, MediaError::NotFound(_)), "{error}");
}

/// Decoders that never get to the frames between two moments of a file.
struct Stuck {
    decoders: Arc<dyn Decoders>,
    between: Range<f64>,
}

struct StuckLane {
    lane: Box<dyn FrameSource>,
    between: Range<f64>,
}

impl Decoders for Stuck {
    fn open(
        &self,
        file: &Arc<MediaFile>,
        options: LaneOptions,
    ) -> Result<Box<dyn FrameSource>, MediaError> {
        Ok(Box::new(StuckLane {
            lane: self.decoders.open(file, options)?,
            between: self.between.clone(),
        }))
    }

    fn picture(
        &self,
        file: &Arc<MediaFile>,
        at: MediaTime,
        size: Option<(u32, u32)>,
    ) -> Result<Arc<Frame>, MediaError> {
        self.decoders.picture(file, at, size)
    }
}

impl FrameSource for StuckLane {
    fn info(&self) -> &SourceInfo {
        self.lane.info()
    }

    fn seek(&self, at: MediaTime) {
        self.lane.seek(at);
    }

    fn take(&self, at: MediaTime) -> Taken {
        if self.between.contains(&at.seconds()) {
            return Taken::Nothing;
        }
        self.lane.take(at)
    }

    fn prefer_size(&self, size: Option<(u32, u32)>) {
        self.lane.prefer_size(size);
    }

    fn set_ahead(&self, frames: usize) {
        self.lane.set_ahead(frames);
    }

    fn park(&self) {
        self.lane.park();
    }

    fn state(&self) -> LaneState {
        self.lane.state()
    }

    fn wait(&self, at: MediaTime, limit: Duration) -> Result<Arc<Frame>, MediaError> {
        self.lane.wait(at, limit)
    }
}

#[test]
fn a_drag_leaves_a_picture_that_never_comes() {
    measured(drag_to_a_picture_that_never_comes);
}

fn drag_to_a_picture_that_never_comes() {
    let platform = Platform::portable(tools()).expect("a GPU");
    let stuck = Stuck {
        decoders: first_able(platform.decoders.clone()),
        between: 4.0..5.0,
    };
    let platform = Platform {
        decoders: vec![Arc::new(stuck)],
        ..platform
    };
    let shelf = Shelf::of_the_media_set();
    let player = Player::start(platform, shelf, News::default().teller()).expect("a player");
    let timeline = film(30.0, &[clip("one", "h264-bframes.mp4", 0, 240, json!({}))]);
    player.show(Program::Timeline(timeline));
    player.scrub(20.0);
    assert_eq!(shown_number(&player), 20);
    player.scrub(130.0);
    thread::sleep(Duration::from_millis(60));
    let asked = Instant::now();
    player.scrub(24.0);
    assert_eq!(shown_number(&player), 24);
    let took = asked.elapsed();
    assert!(took < Duration::from_millis(700), "{took:?}");
    player.end_scrub();
    player.seek(130.0);
    assert_eq!(shown_number(&player), 24, "the last picture stays");
}
