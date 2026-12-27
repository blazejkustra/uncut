//! The player with real copies of footage in place of the originals: small ones, that come and go
//! without a trace in what is seen and heard, and backwards ones.
#![cfg(target_os = "macos")]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use serde_json::json;
use tempfile::TempDir;
use uncut_core::Timeline;
use uncut_core::source::reversed_range;
use uncut_engine::test_support::{
    Clicks, Entry, News, NumberScreen, Reel, SIZE, Shelf, Speaker, clip, film, make_click_film,
    offset_between, shown_number, wait_until, whole_view,
};
use uncut_engine::{Grabber, Platform, Player, Program, Surface, timer_pacer};
use uncut_mac::encode::{SMALL_COPY_QUALITY, SmallCopyQuality, draw_small_copy};
use uncut_media::test_support::{Truth, measured, media_set, tools};
use uncut_media::tools::{Hold, Reins};
use uncut_media::{
    BackwardsCopy, BackwardsSource, Cancel, Codec, Decoders, Frame, FrameSource, LaneOptions,
    LaneState, Makers, MediaAddress, MediaError, MediaFile, MediaTime, SmallCopy, SourceInfo,
    Taken, file_key, make_backwards_copy, make_small_copy, weigh,
};
use uncut_model::{JsonField, Project};
use uuid::Uuid;

mod looks;

use self::looks::{alike, colour_apart};

const SECONDS: f64 = 8.0;
const LAST_FRAME: u32 = 239;
const SPEAKER_DELAY: f64 = 0.05;

struct Stage {
    player: Player,
    shelf: Arc<Shelf>,
    news: News,
    reel: Reel,
    clicks: Clicks,
    /// Lanes of originals that are open.
    originals: Arc<AtomicUsize>,
    folder: TempDir,
    _surface: Surface<NumberScreen>,
    _alone: MutexGuard<'static, ()>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Originals {
    KeepUp,
    FallBehind,
}

/// The decoders of this Mac, with the lanes of files in one folder counted.
struct Counted {
    decoders: Vec<Arc<dyn Decoders>>,
    folder: PathBuf,
    open: Arc<AtomicUsize>,
    speed: Originals,
}

impl Decoders for Counted {
    fn open(
        &self,
        file: &Arc<MediaFile>,
        options: LaneOptions,
    ) -> Result<Box<dyn FrameSource>, MediaError> {
        let lane = uncut_media::first_able(self.decoders.clone()).open(file, options)?;
        let is_original = matches!(file.address(), MediaAddress::File(path) if path.parent() == Some(&self.folder));
        if !is_original {
            return Ok(lane);
        }
        self.open.fetch_add(1, Ordering::Relaxed);
        Ok(Box::new(CountedLane {
            lane,
            open: Arc::clone(&self.open),
            speed: self.speed,
        }))
    }

    fn picture(
        &self,
        file: &Arc<MediaFile>,
        at: MediaTime,
        size: Option<(u32, u32)>,
    ) -> Result<Arc<Frame>, MediaError> {
        uncut_media::first_able(self.decoders.clone()).picture(file, at, size)
    }
}

struct CountedLane {
    lane: Box<dyn FrameSource>,
    open: Arc<AtomicUsize>,
    speed: Originals,
}

impl Drop for CountedLane {
    fn drop(&mut self) {
        self.open.fetch_sub(1, Ordering::Relaxed);
    }
}

impl FrameSource for CountedLane {
    fn info(&self) -> &SourceInfo {
        self.lane.info()
    }

    fn seek(&self, at: MediaTime) {
        self.lane.seek(at);
    }

    fn take(&self, at: MediaTime) -> Taken {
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
        let state = self.lane.state();
        LaneState {
            ready: match self.speed {
                Originals::KeepUp => state.ready,
                Originals::FallBehind => 0,
            },
            ..state
        }
    }

    fn wait(&self, at: MediaTime, limit: Duration) -> Result<Arc<Frame>, MediaError> {
        self.lane.wait(at, limit)
    }
}

fn alone() -> MutexGuard<'static, ()> {
    static STAGE: Mutex<()> = Mutex::new(());
    STAGE.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Stage {
    fn new(speed: Originals) -> Self {
        let alone = alone();
        let folder = tempfile::tempdir().unwrap();
        let (shelf, news) = (Arc::<Shelf>::default(), News::default());
        let (reel, clicks) = (Reel::default(), Clicks::default());
        let originals = Arc::<AtomicUsize>::default();
        let platform = uncut_mac::platform(tools()).expect("a GPU");
        let platform = Platform {
            sound: Some(Speaker::maker(SPEAKER_DELAY, &clicks)),
            decoders: vec![Arc::new(Counted {
                decoders: platform.decoders.clone(),
                folder: folder.path().to_path_buf(),
                open: Arc::clone(&originals),
                speed,
            })],
            ..platform
        };
        let player = Player::start(platform, Arc::clone(&shelf) as _, news.teller()).unwrap();
        let (pacer, screen) = reel.watch(timer_pacer(60.0), SIZE);
        let surface = player.attach(screen, Box::new(pacer));
        player.set_view(whole_view());
        Self {
            player,
            shelf,
            news,
            reel,
            clicks,
            originals,
            folder,
            _surface: surface,
            _alone: alone,
        }
    }

    fn click_film(&self) -> PathBuf {
        make_click_film(self.folder.path().join("film.mov"), 30.0, SECONDS)
    }

    fn put(&self, original: &Path, proxy: Option<PathBuf>, reversed: Option<PathBuf>) {
        let entry = Entry {
            original: Some(original.to_path_buf()),
            proxy,
            reversed,
        };
        self.shelf.put("film", entry);
    }

    fn show(&self, timeline: &Arc<Timeline>) {
        self.player.show(Program::Timeline(Arc::clone(timeline)));
    }

    fn wait_for_frame(&self, frame: f64) {
        wait_until("there", || self.player.position().frame >= frame);
    }

    fn open_originals(&self) -> usize {
        self.originals.load(Ordering::Relaxed)
    }

    /// Every picture came once and in its place, with the sound.
    fn assert_seamless(&self, from: f64) {
        let numbers = self.reel.numbers();
        let is_next = |pair: &[u32]| pair[1] == pair[0] + 1;
        assert!(numbers.windows(2).all(is_next), "{numbers:?}");
        let offset = offset_between(&self.reel.shown(), &self.clicks.times(), 30.0, from);
        assert!(offset.changes > 40, "{offset:?}");
        assert!(offset.least < 0.02 && offset.most > -0.02, "{offset:?}");
        assert_eq!(self.news.troubles(), [""; 0]);
    }
}

fn reins() -> Reins {
    Reins {
        cancel: Cancel::default(),
        hold: Hold::default(),
        limit: Duration::from_secs(120),
    }
}

fn small_copy(project: &Path, path: &Path) -> PathBuf {
    small_copy_with(project, path, &SMALL_COPY_QUALITY)
}

fn small_copy_with(project: &Path, path: &Path, quality: &SmallCopyQuality) -> PathBuf {
    let folder = SmallCopy::folder(project);
    fs::create_dir_all(&folder).unwrap();
    let to = folder.join(format!("{}.mp4", Uuid::new_v4()));
    draw_small_copy(&tools(), path, &to, quality, &mut |_| {}).unwrap();
    to
}

fn small_copy_by_ffmpeg(project: &Path, path: &Path) -> PathBuf {
    let tools = tools();
    let weight = weigh(&tools, path).unwrap();
    let copy = SmallCopy {
        project,
        media_id: "film",
        path,
        key: &weight.key(path).unwrap(),
    };
    let makers = Makers {
        tools: &tools,
        drawer: None,
    };
    make_small_copy(&makers, &copy, &weight, &reins(), &mut |_| {}).unwrap()
}

/// Of the part that a clip of the timeline reads.
fn backwards_copy(project: &Path, path: &Path, timeline: &Timeline, index: usize) -> PathBuf {
    let whole = timeline.project();
    let part = reversed_range(whole, &whole.tracks[0], index).unwrap();
    let file = MediaFile::open(&MediaAddress::File(path.to_path_buf()), &tools()).unwrap();
    let copy = BackwardsCopy {
        project: project.to_path_buf(),
        media_id: "film".into(),
        key: file_key(path).unwrap(),
        path: path.to_path_buf(),
        from: part.from as u64,
        to: part.to as u64,
        fps: 30.0,
        source: BackwardsSource {
            size: file.info().map(|info| info.size),
            fps: file.probe().fps_value,
            has_sound: file.probe().has_audio,
        },
    };
    make_backwards_copy(&tools(), &copy, &reins(), &mut |_, _| {}).unwrap()
}

/// Two shots of the film that go on from each other.
fn two_shots() -> Arc<Timeline> {
    let clips = [
        clip("one", "film", 0, 120, json!({})),
        clip("two", "film", 120, 120, json!({})),
    ];
    film(30.0, &clips)
}

#[test]
fn a_copy_that_comes_while_it_plays_waits_for_the_next_shot() {
    measured(copy_comes_while_it_plays);
}

fn copy_comes_while_it_plays() {
    let stage = Stage::new(Originals::KeepUp);
    let original = stage.click_film();
    stage.put(&original, None, None);
    stage.show(&two_shots());
    assert_eq!(shown_number(&stage.player), 0);
    stage.player.play(1.0);
    stage.wait_for_frame(20.0);
    let copy = small_copy(stage.folder.path(), &original);
    stage.put(&original, Some(copy), None);
    stage.player.footage_changed();
    stage.wait_for_frame(200.0);
    stage.player.pause();
    stage.assert_seamless(0.0);
}

#[test]
fn a_lane_that_cant_keep_up_goes_on_with_its_copy_in_the_middle_of_a_shot() {
    measured(lane_falls_behind);
}

fn lane_falls_behind() {
    let stage = Stage::new(Originals::FallBehind);
    let original = stage.click_film();
    let copy = small_copy(stage.folder.path(), &original);
    stage.put(&original, None, None);
    stage.show(&film(30.0, &[clip("one", "film", 0, 230, json!({}))]));
    assert_eq!(shown_number(&stage.player), 0);
    stage.player.play(1.0);
    stage.wait_for_frame(40.0);
    assert_eq!(stage.open_originals(), 1);
    stage.put(&original, Some(copy), None);
    stage.player.footage_changed();
    wait_until("on its copy", || stage.open_originals() == 0);
    assert!(stage.player.position().frame < 100.0);
    stage.wait_for_frame(150.0);
    stage.player.pause();
    let place = stage.player.position().frame;
    assert_eq!(shown_number(&stage.player), place as u32);
    wait_until("back at the original", || stage.open_originals() == 1);
    stage.assert_seamless(0.0);
}

/// The clips begin to count backwards at the end of the media.
fn of_known_length(timeline: &Timeline, frames: u32) -> Arc<Timeline> {
    let mut project = timeline.project().to_value();
    project["media"][0]["probe"]["frames"] = json!(frames);
    let project = Project::from_value(project).unwrap();
    Arc::new(Timeline::new(&Arc::new(project)))
}

#[test]
fn a_backwards_copy_that_comes_late_is_seen_and_heard() {
    measured(backwards_copy_comes_late);
}

fn backwards_copy_comes_late() {
    let stage = Stage::new(Originals::KeepUp);
    let original = stage.click_film();
    stage.put(&original, None, None);
    let backwards = json!({ "reverse": true });
    let clips = [
        clip("before", "film", 200, 60, json!({})),
        clip("one", "film", 0, 180, backwards),
    ];
    let timeline = of_known_length(&film(30.0, &clips), LAST_FRAME + 1);
    stage.show(&timeline);
    assert_eq!(shown_number(&stage.player), 200);
    stage.player.seek(70.0);
    assert_eq!(shown_number(&stage.player), 0);
    let copy = backwards_copy(stage.folder.path(), &original, &timeline, 1);
    stage.put(&original, None, Some(copy));
    stage.player.footage_changed();
    wait_until("seen", || shown_number(&stage.player) == LAST_FRAME - 10);
    stage.clicks.clear();
    stage.reel.clear();
    stage.player.play(1.0);
    stage.wait_for_frame(200.0);
    stage.player.pause();
    let numbers = stage.reel.numbers();
    let is_before = |pair: &[u32]| pair[1] + 1 == pair[0];
    assert!(numbers.windows(2).all(is_before), "{numbers:?}");
    assert!(numbers.len() > 100, "{numbers:?}");
    assert!(LAST_FRAME - 10 - numbers[0] < 2, "{numbers:?}");
    let clicks = stage.clicks.times().len();
    assert!((7..=10).contains(&clicks), "{clicks}");
}

fn draw(to: &Path, source: &str, options: &str) {
    let drawn = Command::new(tools().ffmpeg().unwrap())
        .args("-v error -nostdin -y -threads 2 -filter_threads 2 -f lavfi -i".split(' '))
        .arg(source)
        .args(options.split(' '))
        .args(["-threads", "2"])
        .arg(to)
        .status();
    assert!(drawn.unwrap().success());
}

const HEVC: &str = "-c:v libx265 -preset ultrafast -crf 12 -pix_fmt yuv420p10le -tag:v hvc1 \
                    -x265-params log-level=none:pools=2";

/// Fine detail and saturated edges in 4K, as HDR of both kinds, as SDR and without colour tags.
fn patterns(folder: &Path) -> [PathBuf; 4] {
    const HLG: &str = "setparams=color_primaries=bt2020:color_trc=arib-std-b67:colorspace=bt2020nc";
    const PQ: &str = "setparams=color_primaries=bt2020:color_trc=smpte2084:colorspace=bt2020nc";
    const H264: &str = "-c:v libx264 -preset ultrafast -crf 12";
    let large = "testsrc2=s=3840x2160:r=30:d=0.4,format=yuv420p10le";
    let wide = "testsrc2=s=3840x1600:r=30:d=0.4,format=yuv420p";
    let films =
        ["hlg-4k.mp4", "pq-4k.mp4", "sdr-4k.mp4", "untagged.mp4"].map(|name| folder.join(name));
    draw(&films[0], &format!("{large},{HLG}"), HEVC);
    draw(&films[1], &format!("{large},{PQ}"), HEVC);
    draw(&films[2], large, HEVC);
    draw(&films[3], wide, H264);
    films
}

/// Fine detail everywhere that moves slowly, like a landscape from a drone.
fn landscape(folder: &Path) -> PathBuf {
    let film = folder.join("landscape-4k.mp4");
    let grain = |size: &str, strength: u32| {
        format!(
            "color=gray:s={size}:r=30:d=2,noise=alls={strength}:allf=u:all_seed=7,\
             scale=4000:2400:flags=bicubic,format=yuv420p10le"
        )
    };
    let (hills, trees, leaves) = (
        grain("100x60", 100),
        grain("400x240", 100),
        grain("800x480", 40),
    );
    let source = format!(
        "{hills}[hills];{trees}[trees];{leaves}[leaves];\
         [hills][trees]blend=all_mode=average[both];[both][leaves]blend=all_mode=overlay,\
         crop=3840:2160:n:n/2"
    );
    draw(&film, &source, HEVC);
    film
}

/// The sizes in which a preview shows a copy.
const VIEWS: [(u32, u32); 3] = [(1280, 720), (960, 540), (640, 360)];

/// How alike an export of some footage and the preview through a copy of it are, at the worst size
/// of one frame.
/// Exports draw the originals with the same compositor.
fn least_alike(footage: &Path, copy: &Path, frame: u32) -> f64 {
    let shelf = Arc::<Shelf>::default();
    shelf.put_file("original", footage.to_path_buf());
    shelf.put_file("copy", copy.to_path_buf());
    let platform = uncut_mac::platform(tools()).expect("a GPU");
    let mut grabber = Grabber::new(platform, shelf).unwrap();
    let of_view = VIEWS.map(|view| {
        let mut picture = |media: &str| {
            let timeline = film(30.0, &[clip("one", media, 0, frame + 5, json!({}))]);
            grabber.grab(&timeline, frame.into(), view).unwrap()
        };
        let (original, copy) = (picture("original"), picture("copy"));
        let same = alike(&original, &copy);
        let apart = colour_apart(&original, &copy);
        println!(
            "{} at {view:?}: SSIM {same:.4}, colours {apart:.1}",
            footage.display()
        );
        same
    });
    of_view.into_iter().fold(1.0, f64::min)
}

/// Colour bars in HD, in every way that a file of them is decoded.
#[test]
fn hd_without_colour_tags_looks_as_with_them() {
    let folder = tempfile::tempdir().unwrap();
    let bars = |tag: &str, format: &str, size: &str| {
        format!(
            "smptehdbars=s={size}:r=30:d=0.4,scale=out_color_matrix=bt709:out_range=tv,\
             format={format},setparams=color_primaries={tag}:color_trc={tag}:colorspace={tag}"
        )
    };
    let h264 = "-c:v libx264 -preset ultrafast -crf 8";
    let prores = "-c:v prores_ks -profile:v 4444";
    let films = [
        ("index.mp4", "yuv420p", "1280x720", h264),
        ("pipe.mkv", "yuv420p", "1280x720", h264),
        ("wide.mp4", "yuv420p", "1280x534", h264),
        ("alpha.mov", "yuva444p10le", "1280x720", prores),
        ("alpha.mkv", "yuva444p10le", "1280x720", prores),
    ];
    let seen = |path: &Path| {
        let shelf = Arc::<Shelf>::default();
        shelf.put_file("film", path.to_path_buf());
        let platform = uncut_mac::platform(tools()).expect("a GPU");
        let timeline = film(30.0, &[clip("one", "film", 0, 10, json!({}))]);
        let mut grabber = Grabber::new(platform, shelf).unwrap();
        grabber.grab(&timeline, 5.0, (1280, 720)).unwrap()
    };
    for (name, format, size, coded) in films {
        let [tagged, untagged] = ["bt709", "unknown"].map(|tag| {
            let path = folder.path().join(format!("{tag}-{name}"));
            draw(&path, &bars(tag, format, size), coded);
            seen(&path)
        });
        let apart = colour_apart(&tagged, &untagged);
        assert!(apart <= 1.0, "{name}: {apart}");
    }
}

#[test]
fn the_pictures_of_a_small_copy_are_those_of_an_export() {
    let _alone = alone();
    let folder = tempfile::tempdir().unwrap();
    let nothing_lost = SmallCopyQuality {
        codec: Codec::H264,
        share: 1.0,
        most_bits: None,
    };
    for footage in patterns(folder.path()) {
        let copy = small_copy_with(folder.path(), &footage, &nothing_lost);
        let same = least_alike(&footage, &copy, 7);
        assert!(same >= 0.99, "{}: {same}", footage.display());
    }
}

/// Copies of footage as small as that of the set show it larger than it is.
fn footage_of_the_set() -> [PathBuf; 5] {
    let names = [
        "hlg.mp4",
        "pq.mp4",
        "hevc-10bit.mov",
        "h264-full-range.mp4",
        "rotated-90.mp4",
    ];
    names.map(|name| media_set().join(name))
}

#[test]
fn a_small_copy_keeps_enough_of_the_pictures() {
    let _alone = alone();
    let folder = tempfile::tempdir().unwrap();
    let short = patterns(folder.path()).into_iter();
    let short = short.chain(footage_of_the_set()).map(|path| (path, 7));
    let short = short.map(|(path, frame)| (path, frame, 0.98));
    // Between 0.929 and 0.968, by how late the encoder hands its pictures back to the pace.
    let hardest = (landscape(folder.path()), 45, 0.92);
    for (footage, frame, enough) in short.chain([hardest]) {
        for make in [small_copy, small_copy_by_ffmpeg] {
            let copy = make(folder.path(), &footage);
            let same = least_alike(&footage, &copy, frame);
            assert!(same >= enough, "{}: {same}", footage.display());
        }
    }
}

#[test]
fn a_small_copy_of_noise_stays_small() {
    const SECONDS: f64 = 20.0;
    let folder = tempfile::tempdir().unwrap();
    let noise = folder.path().join("noise.mp4");
    let source =
        format!("color=gray:s=1280x720:r=30:d={SECONDS},noise=alls=40:allf=t,format=yuv420p");
    draw(&noise, &source, "-c:v libx264 -preset ultrafast -crf 20");
    let size = fs::metadata(small_copy(folder.path(), &noise))
        .unwrap()
        .len();
    let bits = size as f64 * 8.0 / SECONDS;
    assert!(bits < 4.2e6 * 2.5, "{bits} bits a second");
}

#[test]
fn a_reversed_clip_looks_like_the_same_frame_forwards() {
    let _alone = alone();
    let folder = tempfile::tempdir().unwrap();
    for name in [
        "hlg.mp4",
        "pq.mp4",
        "hevc-10bit.mov",
        "h264-full-range.mp4",
        "h264-bframes.mp4",
        "rotated-90.mp4",
    ] {
        let path = media_set().join(name);
        let frames = Truth::of(name).frames.len() as u32;
        let turned = [clip("one", "film", 0, 100, json!({ "reverse": true }))];
        let turned = of_known_length(&film(30.0, &turned), frames);
        let forwards = film(30.0, &[clip("one", "film", 0, frames, json!({}))]);
        let shelf = Arc::<Shelf>::default();
        let entry = Entry {
            reversed: Some(backwards_copy(folder.path(), &path, &turned, 0)),
            original: Some(path),
            proxy: None,
        };
        shelf.put("film", entry);
        let platform = uncut_mac::platform(tools()).expect("a GPU");
        let mut grabber = Grabber::new(platform, shelf).unwrap();
        for local in [0, 41, 99] {
            let backwards = grabber.grab(&turned, f64::from(local), SIZE).unwrap();
            let there = f64::from(frames - 1 - local);
            let original = grabber.grab(&forwards, there, SIZE).unwrap();
            let same = alike(&original, &backwards);
            assert!(same >= 0.99, "{name} frame {local}: {same}");
        }
    }
}
