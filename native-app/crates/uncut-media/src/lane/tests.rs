use std::sync::atomic::AtomicUsize;

use super::*;
use crate::frame::{Alpha, PixelLayout, Pixels, Rotation};
use crate::pool::{PoolLimits, PoolUse};
use crate::{Colour, Rate};

const FRAMES: i64 = 300;
const SIZE: (u32, u32) = (64, 64);
const FRAME_BYTES: u64 = 64 * 64 * 3 / 2;
const LIMIT: Duration = Duration::from_secs(5);

/// Thirty frames a second that are their own number.
#[derive(Clone, Default)]
struct Film {
    damaged: Vec<i64>,
    /// Reading this frame fails, as in a file that was cut short.
    broken_from: Option<i64>,
    pause: Duration,
    open: Arc<AtomicUsize>,
    opened: Arc<AtomicUsize>,
    decoded: Arc<AtomicUsize>,
    jumps: Arc<AtomicUsize>,
}

struct FilmReader {
    film: Film,
    next: i64,
    size: Option<(u32, u32)>,
}

fn time(frame: i64) -> MediaTime {
    MediaTime::new(frame, 30)
}

impl FrameReader for FilmReader {
    fn start_at(&mut self, at: MediaTime) -> Result<(), MediaError> {
        self.film.jumps.fetch_add(1, Ordering::Relaxed);
        self.next = ((at.seconds() * 30.0).floor() as i64).clamp(0, FRAMES - 1);
        Ok(())
    }

    fn next(&mut self, stop: &dyn Fn() -> bool) -> Result<Read, MediaError> {
        std::thread::sleep(self.film.pause);
        if stop() {
            return Ok(Read::Stopped);
        }
        while self.film.damaged.contains(&self.next) {
            self.next += 1;
        }
        if self
            .film
            .broken_from
            .is_some_and(|broken| self.next >= broken)
        {
            return Err(MediaError::unreadable("the file ends too early"));
        }
        if self.next >= FRAMES {
            return Ok(Read::End);
        }
        self.film.decoded.fetch_add(1, Ordering::Relaxed);
        let number = self.next;
        self.next += 1;
        Ok(Read::Frame(Frame {
            start: time(number),
            end: time(number + 1),
            size: self.size.unwrap_or(SIZE),
            source_size: SIZE,
            rotation: Rotation::None,
            layout: PixelLayout::I420,
            colour: Colour::default(),
            mastering_peak: None,
            alpha: Alpha::Opaque,
            pixels: Pixels::Memory(Vec::new()),
        }))
    }

    fn set_size(&mut self, size: Option<(u32, u32)>) {
        self.size = size;
    }
}

impl Drop for FilmReader {
    fn drop(&mut self) {
        self.film.open.fetch_sub(1, Ordering::Relaxed);
    }
}

fn roomy() -> Arc<LanePool> {
    LanePool::new(PoolLimits::default())
}

fn lane_in(pool: &Arc<LanePool>, film: &Film, ahead: usize, wake: Option<Wake>) -> Lane {
    let info = SourceInfo {
        size: SIZE,
        rotation: Rotation::None,
        colour: Colour::default(),
        mastering_peak: None,
        rate: Rate { num: 30, den: 1 },
        first: MediaTime::ZERO,
        end: time(FRAMES),
        frames: FRAMES as u64,
    };
    let options = LaneOptions {
        first: MediaTime::ZERO,
        ahead,
        size: None,
        wake,
    };
    let film = film.clone();
    let open = move || {
        film.open.fetch_add(1, Ordering::Relaxed);
        film.opened.fetch_add(1, Ordering::Relaxed);
        Ok(Box::new(FilmReader {
            film: film.clone(),
            next: 0,
            size: None,
        }) as Box<dyn FrameReader>)
    };
    Lane::new(info, FRAME_BYTES, 1000, options, pool, Box::new(open)).unwrap()
}

fn lane(film: &Film) -> Lane {
    lane_in(&roomy(), film, 6, None)
}

fn number(frame: &Frame) -> i64 {
    (frame.start.seconds() * 30.0).round() as i64
}

fn shown(lane: &Lane, frame: i64) -> i64 {
    number(&lane.wait(time(frame), LIMIT).unwrap())
}

fn eventually(what: &str, is_true: impl Fn() -> bool) {
    let deadline = Instant::now() + LIMIT;
    while !is_true() {
        assert!(Instant::now() < deadline, "never: {what}");
        std::thread::sleep(Duration::from_millis(1));
    }
}

#[test]
fn playing_reads_every_frame_once() {
    let film = Film::default();
    let lane = lane(&film);
    for frame in 0..FRAMES {
        assert_eq!(shown(&lane, frame), frame);
    }
    assert_eq!(film.decoded.load(Ordering::Relaxed), FRAMES as usize);
    assert_eq!(film.opened.load(Ordering::Relaxed), 1);
    assert_eq!(shown(&lane, FRAMES + 500), FRAMES - 1);
    assert_eq!(number(&lane.wait(time(-30), LIMIT).unwrap()), 0);
}

#[test]
fn a_time_just_short_of_a_frame_shows_it() {
    let lane = lane(&Film::default());
    let at = |seconds: f64| {
        let at = MediaTime::from_seconds(seconds);
        number(&lane.wait(at, LIMIT).unwrap())
    };
    assert_eq!(at(1.0 / 3.0 - 0.00009), 10);
    assert_eq!(at(1.0 / 3.0 - 0.0002), 9);
}

#[test]
fn six_frames_are_ready_and_no_more() {
    let film = Film::default();
    let lane = lane(&film);
    eventually("six frames", || lane.state().ready == 6);
    std::thread::sleep(Duration::from_millis(20));
    assert_eq!(film.decoded.load(Ordering::Relaxed), 6);
    lane.set_ahead(2);
    assert_eq!(lane.state().ready, 2);
    for frame in 0..2 {
        assert!(matches!(lane.take(time(frame)), Taken::Exact(_)));
    }
}

#[test]
fn going_back_decodes_in_batches() {
    let film = Film::default();
    let lane = lane(&film);
    for frame in (0..200).rev() {
        assert_eq!(shown(&lane, frame), frame);
    }
    let decoded = film.decoded.load(Ordering::Relaxed);
    assert!(decoded < 400, "{decoded} frames for 200 steps");
    let jumps = film.jumps.load(Ordering::Relaxed);
    assert!(jumps < 30, "{jumps} jumps for 200 steps");
}

#[test]
fn damaged_frames_are_covered_by_the_one_before() {
    let film = Film {
        damaged: vec![0, 10, 11, 12, 298, 299],
        ..Film::default()
    };
    let lane = lane(&film);
    for (asked, expected) in [(0, 1), (9, 9), (10, 9), (12, 9), (13, 13), (299, 297)] {
        assert_eq!(shown(&lane, asked), expected, "at {asked}");
    }
    lane.seek(time(11));
    let after_a_jump = shown(&lane, 11);
    assert!([9, 13].contains(&after_a_jump), "{after_a_jump}");
}

#[test]
fn a_film_without_a_single_good_frame_is_an_error() {
    let film = Film {
        damaged: (0..FRAMES).collect(),
        ..Film::default()
    };
    let error = lane(&film).wait(time(5), LIMIT).err().unwrap();
    assert_eq!(error.code(), "unreadable");
}

#[test]
fn a_file_cut_short_plays_up_to_the_cut_and_says_why_it_stops() {
    let film = Film {
        broken_from: Some(50),
        ..Film::default()
    };
    let calls = Arc::new(AtomicUsize::new(0));
    let counted = Arc::clone(&calls);
    let wake: Wake = Arc::new(move || {
        counted.fetch_add(1, Ordering::Relaxed);
    });
    let lane = lane_in(&roomy(), &film, 6, Some(wake));
    for frame in 0..50 {
        assert_eq!(shown(&lane, frame), frame);
    }
    lane.take(time(50));
    eventually("the lane fails", || lane.state().error.is_some());
    assert!(matches!(lane.take(time(50)), Taken::Earlier(_)));
    assert!(lane.wait(time(60), LIMIT).is_err());
    eventually("the decoder is closed", || {
        film.open.load(Ordering::Relaxed) == 0
    });
    assert!(calls.load(Ordering::Relaxed) > 0);
    lane.seek(time(3));
    assert_eq!(shown(&lane, 3), 3);
}

#[test]
fn the_newest_seek_wins() {
    let film = Film {
        pause: Duration::from_millis(3),
        ..Film::default()
    };
    let lane = lane(&film);
    for frame in 0..200 {
        lane.seek(time(frame));
    }
    lane.seek(time(250));
    assert_eq!(shown(&lane, 250), 250);
    let decoded = film.decoded.load(Ordering::Relaxed);
    assert!(decoded < 40, "{decoded} frames for one that counts");
}

#[test]
fn a_missed_frame_calls_and_the_one_before_stands_in() {
    let film = Film {
        pause: Duration::from_millis(30),
        ..Film::default()
    };
    let woken = Arc::new(AtomicUsize::new(0));
    let counted = Arc::clone(&woken);
    let wake: Wake = Arc::new(move || {
        counted.fetch_add(1, Ordering::Relaxed);
    });
    let lane = lane_in(&roomy(), &film, 2, Some(wake));
    assert!(matches!(lane.take(time(0)), Taken::Nothing));
    eventually("the first frame", || woken.load(Ordering::Relaxed) == 1);
    assert!(matches!(lane.take(time(0)), Taken::Exact(_)));
    let Taken::Earlier(frame) = lane.take(time(9)) else {
        panic!("frame 9 can't be there yet");
    };
    assert!(number(&frame) < 9);
    eventually("frame 9", || woken.load(Ordering::Relaxed) == 2);
}

#[test]
fn parking_and_dropping_free_the_decoder_and_the_frames() {
    let (film, pool) = (Film::default(), roomy());
    let lane = lane_in(&pool, &film, 6, None);
    assert_eq!(shown(&lane, 20), 20);
    assert_eq!(pool.used().reference_bytes, 1000);
    lane.park();
    eventually("nothing is held", || pool.used() == PoolUse::default());
    assert_eq!(film.open.load(Ordering::Relaxed), 0);
    assert!(lane.state().parked);
    assert!(matches!(lane.take(time(20)), Taken::Nothing));
    lane.seek(time(21));
    assert_eq!(shown(&lane, 21), 21);
    drop(lane);
    eventually("nothing is held", || pool.used() == PoolUse::default());
    assert_eq!(film.open.load(Ordering::Relaxed), 0);
}

#[test]
fn a_new_size_holds_at_once_after_a_seek() {
    let lane = lane(&Film::default());
    assert_eq!(lane.wait(time(5), LIMIT).unwrap().size, SIZE);
    lane.prefer_size(Some((33, 17)));
    lane.seek(time(5));
    assert!(matches!(
        lane.take(time(5)),
        Taken::Exact(_) | Taken::Earlier(_)
    ));
    assert_eq!(lane.wait(time(5), LIMIT).unwrap().size, (32, 16));
    lane.prefer_size(Some((640, 640)));
    lane.seek(time(5));
    assert_eq!(lane.wait(time(5), LIMIT).unwrap().size, SIZE);
}

#[test]
fn sixteen_lanes_share_the_memory_and_all_play() {
    let film = Film::default();
    let limits = PoolLimits {
        decoders: 16,
        frame_bytes: 40 * FRAME_BYTES,
        reference_bytes: 16_000,
    };
    let pool = LanePool::new(limits);
    let lanes: Vec<_> = (0..16)
        .map(|index| lane_in(&pool, &film, if index < 4 { 6 } else { 2 }, None))
        .collect();
    let most = AtomicUsize::new(0);
    std::thread::scope(|scope| {
        for (index, lane) in lanes.iter().enumerate() {
            let (pool, most) = (&pool, &most);
            scope.spawn(move || {
                let first = index as i64;
                for step in 0..100 {
                    let frame = if index % 4 == 1 {
                        200 - step
                    } else {
                        first + step
                    };
                    assert_eq!(shown(lane, frame), frame);
                    most.fetch_max(pool.used().frame_bytes as usize, Ordering::Relaxed);
                }
            });
        }
    });
    let most = most.into_inner() as u64;
    assert!(most <= limits.frame_bytes + 16 * FRAME_BYTES, "{most}");
    assert_eq!(pool.used().decoders, 16);
    drop(lanes);
    eventually("nothing is held", || pool.used() == PoolUse::default());
}

#[test]
fn a_coming_lane_waits_for_its_place_and_gets_it() {
    let film = Film::default();
    let limits = PoolLimits {
        reference_bytes: 1500,
        ..PoolLimits::default()
    };
    let pool = LanePool::new(limits);
    let on_screen = lane_in(&pool, &film, 6, None);
    assert_eq!(shown(&on_screen, 0), 0);
    let coming = lane_in(&pool, &film, 2, None);
    std::thread::sleep(Duration::from_millis(30));
    assert!(matches!(coming.take(time(0)), Taken::Nothing));
    on_screen.park();
    assert_eq!(shown(&coming, 0), 0);
    on_screen.seek(time(1));
    assert_eq!(shown(&on_screen, 1), 1);
}
