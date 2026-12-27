//! Frames from ffmpeg pipes: the right one at any time, in any order.

use std::process::Command;
use std::time::Duration;

use uncut_media::test_support::{
    ONLY_FFMPEG, Random, Truth, VIDEOS, channels, frame_number, is_missing, open, ssim, tools,
};
use uncut_media::{
    Alpha, FrameSource, LaneOptions, MediaAddress, MediaFile, MediaTime, PixelLayout, Rotation,
    Taken, pipe_decoders,
};

const LIMIT: Duration = Duration::from_secs(20);

fn options(first: f64, ahead: usize) -> LaneOptions {
    LaneOptions {
        first: MediaTime::from_seconds(first),
        ahead,
        size: None,
        wake: None,
    }
}

fn lane(name: &str, first: f64) -> Box<dyn FrameSource> {
    pipe_decoders(&tools())
        .open(&open(name), options(first, 6))
        .unwrap()
}

/// Runs a check on each file, four of them side by side.
fn on_each(names: &[&str], check: impl Fn(&str) + Sync) {
    let check = &check;
    std::thread::scope(|scope| {
        for names in names.chunks(names.len().div_ceil(4)) {
            scope.spawn(move || names.iter().for_each(|name| check(name)));
        }
    });
}

#[test]
fn every_frame_comes_in_order_with_its_time() {
    let names = VIDEOS.into_iter().chain(ONLY_FFMPEG);
    let plain: Vec<_> = names.filter(|name| *name != "mirrored.mp4").collect();
    on_each(&plain, |name| {
        let truth = Truth::of(name);
        let lane = lane(name, 0.0);
        for (index, (start, number)) in truth.frames.iter().enumerate() {
            let frame = lane.wait(*start, LIMIT).unwrap();
            assert_eq!(frame_number(&frame), *number, "{name} frame {index}");
            assert_eq!(frame.start, *start, "{name} frame {index}");
            if let Some((next, _)) = truth.frames.get(index + 1) {
                assert_eq!(frame.end, *next, "{name} frame {index}");
            }
        }
    });
}

#[test]
fn random_seeks_find_the_right_frame() {
    let names = [
        "h264-bframes.mp4",
        "hevc-8bit.mp4",
        "vfr.mp4",
        "h264-23.976.mp4",
        "transport.ts",
        "vp9.webm",
        "trimmed.mp4",
    ];
    on_each(&names, |name| {
        let mut random = Random::new(7);
        let truth = Truth::of(name);
        let lane = lane(name, 0.0);
        for _ in 0..25 {
            let at = MediaTime::from_seconds(random.share() * (truth.end().seconds() + 0.2));
            lane.seek(at);
            let frame = lane.wait(at, LIMIT).unwrap();
            assert_eq!(frame_number(&frame), truth.number_at(at), "{name} {at:?}");
        }
    });
}

#[test]
fn a_picture_at_a_time_fits_its_bound() {
    let decoders = pipe_decoders(&tools());
    let file = open("h264-bframes.mp4");
    let at = MediaTime::from_seconds(3.0);
    let frame = decoders.picture(&file, at, Some((320, 320))).unwrap();
    assert_eq!((frame.size, frame.source_size), ((320, 180), (640, 360)));
    assert_eq!(frame_number(&frame), 90);
    let end = decoders.picture(&file, MediaTime::from_seconds(99.0), None);
    assert_eq!(frame_number(&end.unwrap()), 239);
}

#[test]
fn stills_last_for_ever_and_keep_their_turn() {
    let decoders = pipe_decoders(&tools());
    for (name, size) in [
        ("still.png", (640, 360)),
        ("still.jpg", (800, 600)),
        ("still.bmp", (320, 240)),
        ("still.tiff", (320, 240)),
        ("moving.gif", (160, 120)),
        ("shot%d.png", (640, 360)),
        ("clear.png", (200, 100)),
        ("turned.jpg", (800, 600)),
        ("still.heic", (800, 600)),
    ] {
        if is_missing(name) {
            continue;
        }
        let file = open(name);
        let lane = decoders.open(&file, options(0.0, 6)).unwrap();
        let frame = lane.wait(MediaTime::from_seconds(5000.0), LIMIT).unwrap();
        assert_eq!(
            (frame.size, frame.layout),
            (size, PixelLayout::Rgba8),
            "{name}"
        );
        assert_eq!(frame.alpha, Alpha::Straight);
        let is_turned = name == "turned.jpg";
        assert_eq!(frame.rotation == Rotation::Clockwise90, is_turned, "{name}");
    }
    let clear = decoders.picture(&open("clear.png"), MediaTime::ZERO, None);
    assert!((channels(&clear.unwrap())[3].values[0] - 127.5).abs() < 2.0);
    let drawing = decoders.open(&open("drawing.svg"), options(0.0, 6));
    assert_eq!(drawing.err().unwrap().code(), "unsupported");
}

#[test]
fn the_range_of_full_range_video_is_kept() {
    let decoders = pipe_decoders(&tools());
    let at = MediaTime::from_seconds(1.0);
    let picture = |name| decoders.picture(&open(name), at, None).unwrap();
    let (full, limited) = (picture("h264-full-range.mp4"), picture("h264-bframes.mp4"));
    assert!(full.colour.is_full_range && !limited.colour.is_full_range);
    let darkest = |frame| {
        let luma = &channels(frame)[0].values;
        luma.iter().copied().fold(255.0, f64::min)
    };
    assert!(darkest(&full) < 6.0, "{}", darkest(&full));
    assert!(darkest(&limited) > 10.0, "{}", darkest(&limited));
}

#[test]
fn a_mirrored_video_comes_already_flipped() {
    let decoders = pipe_decoders(&tools());
    let at = MediaTime::from_seconds(1.0);
    let picture = |name| decoders.picture(&open(name), at, None).unwrap();
    let mut flipped = channels(&picture("mirrored.mp4")).swap_remove(0);
    let plain = channels(&picture("h264-bframes.mp4")).swap_remove(0);
    for row in flipped.values.chunks_exact_mut(flipped.width) {
        row.reverse();
    }
    assert!(ssim(&flipped, &plain) > 0.99);
}

#[test]
fn broken_files_end_in_an_error() {
    let decoders = pipe_decoders(&tools());
    let lane = decoders
        .open(&open("truncated.mp4"), options(0.0, 6))
        .unwrap();
    assert!(lane.wait(MediaTime::ZERO, LIMIT).is_ok());
    let truth = Truth::of("truncated.mp4");
    let last = lane.wait(MediaTime::from_seconds(7.9), LIMIT);
    match last {
        Ok(frame) => assert_eq!(frame_number(&frame), truth.frames.last().unwrap().1),
        Err(error) => assert_eq!(error.code(), "decoder"),
    }
    let lane = decoders
        .open(&open("corrupted.mp4"), options(0.0, 6))
        .unwrap();
    for frame in (0..240).step_by(20) {
        let at = MediaTime::new(frame, 30);
        assert!(lane.wait(at, LIMIT).is_ok());
    }
}

#[test]
fn a_smaller_size_comes_with_the_next_seek_and_goes_again() {
    let lane = lane("h264-bframes.mp4", 0.0);
    let at = MediaTime::from_seconds(1.0);
    assert_eq!(lane.wait(at, LIMIT).unwrap().size, (640, 360));
    lane.prefer_size(Some((320, 180)));
    lane.seek(at);
    let small = lane.wait(at, LIMIT).unwrap();
    assert_eq!((small.size, frame_number(&small)), ((320, 180), 30));
    lane.prefer_size(None);
    lane.seek(at);
    assert!(matches!(lane.take(at), Taken::Earlier(_)));
    assert_eq!(lane.wait(at, LIMIT).unwrap().size, (640, 360));
}

#[test]
fn a_pq_film_tells_the_display_it_was_made_on() {
    let folder = tempfile::tempdir().unwrap();
    let display = "log-level=error:pools=2:\
                   master-display=G(13250,34500)B(7500,3000)R(34000,16000)WP(15635,16450)L(10000000,50)";
    let tags = "format=yuv420p10le,\
                setparams=color_primaries=bt2020:color_trc=smpte2084:colorspace=bt2020nc";
    for (name, has_index) in [("film.mp4", true), ("film.mkv", false)] {
        let path = folder.path().join(name);
        let made = Command::new("ffmpeg")
            .args(["-v", "error", "-f", "lavfi", "-i", "testsrc2=size=320x180"])
            .args(["-frames:v", "2", "-vf", tags, "-threads", "2"])
            .args(["-c:v", "libx265", "-tag:v", "hvc1", "-x265-params", display])
            .arg(&path)
            .status()
            .unwrap();
        assert!(made.success());
        let file = MediaFile::open(&MediaAddress::File(path), &tools()).unwrap();
        assert_eq!(file.index().is_some(), has_index, "{name}");
        assert_eq!(file.info().unwrap().mastering_peak, Some(1000.0), "{name}");
        let frame = pipe_decoders(&tools()).picture(&file, MediaTime::ZERO, None);
        assert_eq!(frame.unwrap().mastering_peak, Some(1000.0), "{name}");
    }
}
