//! VideoToolbox against ffmpeg on the synthetic set: the right frame at any time, the same
//! pixels, and an end for everything that is broken.
#![cfg(target_os = "macos")]

use std::fs::OpenOptions;
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use uncut_mac::decode::{NativePicture, mac_decoders};
use uncut_media::test_support::{
    Channel, ONLY_FFMPEG, Random, Truth, VIDEOS, channels, frame_number, media_set, open, ssim,
    tools,
};
use uncut_media::{
    Alpha, Frame, FrameSource, LaneOptions, LanePool, MediaAddress, MediaFile, MediaTime,
    PixelLayout, Pixels, first_able, pipe_decoders,
};

const LIMIT: Duration = Duration::from_secs(20);

fn indexed() -> impl Iterator<Item = &'static str> {
    VIDEOS
        .into_iter()
        .filter(|name| !ONLY_FFMPEG.contains(name))
}

fn options(ahead: usize) -> LaneOptions {
    LaneOptions {
        first: MediaTime::ZERO,
        ahead,
        size: None,
        wake: None,
    }
}

fn lane_of(file: &Arc<MediaFile>) -> Box<dyn FrameSource> {
    mac_decoders().open(file, options(6)).unwrap()
}

fn in_memory(frame: &Frame) -> Frame {
    NativePicture::to_memory(frame).unwrap()
}

fn number(frame: &Frame) -> u32 {
    frame_number(&in_memory(frame))
}

/// Runs a check on each file, four of them side by side.
fn on_each_file(check: impl Fn(&str) + Sync) {
    let names: Vec<_> = indexed().collect();
    let check = &check;
    std::thread::scope(|scope| {
        for names in names.chunks(names.len().div_ceil(4)) {
            scope.spawn(move || names.iter().for_each(|name| check(name)));
        }
    });
}

#[test]
fn every_frame_comes_once_in_order_with_its_time() {
    on_each_file(|name| {
        let truth = Truth::of(name);
        let lane = lane_of(&open(name));
        for (index, (start, expected)) in truth.frames.iter().enumerate() {
            let frame = lane.wait(*start, LIMIT).unwrap();
            assert_eq!(number(&frame), *expected, "{name} frame {index}");
            assert_eq!(frame.start, *start, "{name} frame {index}");
            if let Some((next, _)) = truth.frames.get(index + 1) {
                assert_eq!(frame.end, *next, "{name} frame {index}");
            }
        }
    });
}

fn seek_at_random(name: &str) {
    let mut random = Random::new(11);
    let truth = Truth::of(name);
    let lane = lane_of(&open(name));
    let started = Instant::now();
    for _ in 0..500 {
        let at = MediaTime::from_seconds(random.share() * (truth.end().seconds() + 0.3) - 0.1);
        lane.seek(at);
        let frame = lane.wait(at, LIMIT).unwrap();
        assert_eq!(number(&frame), truth.number_at(at), "{name} at {at:?}");
    }
    println!(
        "{name}: {:.1} ms a seek",
        started.elapsed().as_secs_f64() * 2.0
    );
}

#[test]
fn five_hundred_random_seeks_find_the_right_frame() {
    on_each_file(seek_at_random);
}

#[test]
fn a_jump_leaves_out_what_nothing_needs_and_the_frames_after_it_are_whole() {
    const FROM: usize = 150;
    let file = open("hevc-layers.mp4");
    let index = file.index().unwrap();
    let sample = index.sample_of(FROM);
    let needless = index.needless(file.bytes(), 0..sample);
    assert!(
        needless.len() > sample * 3 / 4,
        "{} of {sample}",
        needless.len()
    );

    let times: Vec<_> = (FROM..FROM + 40).map(|rank| index.start(rank)).collect();
    let pictures = |lane: &dyn FrameSource, times: &[MediaTime]| -> Vec<_> {
        let picture = |at: &MediaTime| channels(&in_memory(&lane.wait(*at, LIMIT).unwrap()));
        times
            .iter()
            .map(|at| picture(at).remove(0).values)
            .collect()
    };
    let played = lane_of(&file);
    for rank in 0..FROM {
        played.wait(index.start(rank), LIMIT).unwrap();
    }
    let jumped = lane_of(&file);
    jumped.seek(times[0]);
    assert!(pictures(&*jumped, &times) == pictures(&*played, &times));
}

#[test]
fn backwards_every_frame_comes_too() {
    for name in [
        "h264-bframes.mp4",
        "h264-one-gop.mp4",
        "hevc-8bit.mp4",
        "vfr.mp4",
    ] {
        let truth = Truth::of(name);
        let lane = lane_of(&open(name));
        for (start, expected) in truth.frames.iter().rev() {
            assert_eq!(
                number(&lane.wait(*start, LIMIT).unwrap()),
                *expected,
                "{name}"
            );
        }
    }
}

fn similarity(ours: &Frame, theirs: &Frame) -> f64 {
    let (mut ours_all, mut theirs_all) = (channels(&in_memory(ours)), channels(theirs));
    ours_all.iter_mut().for_each(clamp);
    if ours.alpha == Alpha::Premultiplied {
        premultiply(&mut theirs_all);
    }
    assert_eq!(ours_all.len(), theirs_all.len());
    let pairs = ours_all.iter().zip(&theirs_all);
    pairs.map(|(a, b)| ssim(a, b)).fold(1.0, f64::min)
}

fn premultiply(channels: &mut [Channel]) {
    let alpha = channels[3].values.clone();
    for channel in &mut channels[..3] {
        for (value, alpha) in channel.values.iter_mut().zip(&alpha) {
            *value *= alpha / 255.0;
        }
    }
}

/// VideoToolbox keeps what lies outside of 0 to 1 in its floats.
fn clamp(channel: &mut Channel) {
    for value in &mut channel.values {
        *value = value.clamp(0.0, 255.0);
    }
}

#[test]
fn the_pixels_are_those_of_ffmpeg() {
    let pipes = pipe_decoders(&tools());
    on_each_file(|name| {
        let file = open(name);
        let truth = Truth::of(name);
        let lane = lane_of(&file);
        let theirs = pipes.open(&file, options(6)).unwrap();
        for step in 0..8 {
            let (at, _) = truth.frames[step * (truth.frames.len() - 1) / 7];
            let ours = lane.wait(at, LIMIT).unwrap();
            let theirs = theirs.wait(at, LIMIT).unwrap();
            assert_eq!(
                (ours.start, ours.size),
                (theirs.start, theirs.size),
                "{name}"
            );
            let similarity = similarity(&ours, &theirs);
            assert!(similarity >= 0.985, "{name} at {at:?}: {similarity}");
        }
    });
}

#[test]
fn the_layout_follows_the_file() {
    let layout = |name: &str| {
        let frame = mac_decoders().picture(&open(name), MediaTime::ZERO, None);
        let frame = frame.unwrap();
        assert!(matches!(frame.pixels, Pixels::Native(_)), "{name}");
        (frame.layout, frame.alpha)
    };
    assert_eq!(
        layout("h264-bframes.mp4"),
        (PixelLayout::Nv12, Alpha::Opaque)
    );
    assert_eq!(layout("hlg.mp4"), (PixelLayout::P010, Alpha::Opaque));
    assert_eq!(layout("prores-hq.mov"), (PixelLayout::P010, Alpha::Opaque));
    let with_alpha = (PixelLayout::Rgba16Float, Alpha::Straight);
    assert_eq!(layout("prores-4444.mov"), with_alpha);
}

#[test]
fn a_new_size_comes_at_a_sync_sample_without_losing_a_frame() {
    for name in ["h264-bframes.mp4", "hevc-10bit.mov"] {
        let truth = Truth::of(name);
        let lane = lane_of(&open(name));
        let mut sizes = Vec::new();
        for (index, (start, expected)) in truth.frames.iter().enumerate() {
            if index == 20 {
                lane.prefer_size(Some((320, 180)));
            }
            let frame = lane.wait(*start, LIMIT).unwrap();
            assert_eq!(number(&frame), *expected, "{name}");
            sizes.push(frame.size);
        }
        assert_eq!(sizes[20], (640, 360), "{name}");
        assert_eq!(sizes[truth.frames.len() - 1], (320, 180), "{name}");
        let at = truth.frames[100].0;
        lane.prefer_size(None);
        lane.seek(at);
        assert_eq!(lane.wait(at, LIMIT).unwrap().size, (640, 360), "{name}");
    }
}

#[test]
fn what_has_no_index_is_left_to_ffmpeg() {
    for name in ONLY_FFMPEG.into_iter().chain(["drawing.svg", "mono.mp3"]) {
        let opened = mac_decoders().open(&open(name), options(6));
        assert_eq!(opened.err().unwrap().code(), "unsupported", "{name}");
    }
}

#[test]
fn stills_come_through_image_io() {
    let pipes = pipe_decoders(&tools());
    for name in [
        "still.png",
        "still.jpg",
        "still.bmp",
        "still.tiff",
        "turned.jpg",
        "still.heic",
        "moving.gif",
        "clear.png",
    ] {
        let file = open(name);
        let ours = mac_decoders()
            .picture(&file, MediaTime::ZERO, None)
            .unwrap();
        let theirs = pipes.picture(&file, MediaTime::ZERO, None).unwrap();
        assert_eq!(
            (ours.size, ours.rotation),
            (theirs.size, theirs.rotation),
            "{name}"
        );
        let similarity = similarity(&ours, &theirs);
        assert!(similarity > 0.95, "{name}: {similarity}");
        let small = mac_decoders().picture(&file, MediaTime::ZERO, Some((64, 64)));
        assert_eq!(small.unwrap().size.0, 64, "{name}");
    }
}

#[test]
fn a_mirrored_still_goes_on_to_ffmpeg() {
    let path = "../../judge/pictures/still-mirrored.uncut/media/mirrored.jpg";
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(path);
    let file = MediaFile::open(&MediaAddress::File(path), &tools()).unwrap();
    let mac = mac_decoders();
    let refusal = mac.picture(&file, MediaTime::ZERO, None).err().unwrap();
    assert_eq!(refusal.code(), "unsupported");
    let all = first_able(vec![mac, pipe_decoders(&tools())]);
    let picture = all.picture(&file, MediaTime::ZERO, None).unwrap();
    assert_eq!(picture.size, file.info().unwrap().size);
    let lane = all.open(&file, options(1)).unwrap();
    assert_eq!(
        lane.wait(MediaTime::ZERO, LIMIT).unwrap().size,
        picture.size
    );
}

#[test]
fn a_file_cut_short_while_it_plays_ends_in_an_error() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("cut.mov");
    std::fs::copy(media_set().join("prores-hq.mov"), &path).unwrap();
    let file = MediaFile::open(&MediaAddress::File(path.clone()), &tools()).unwrap();
    let lane = lane_of(&file);
    let at = |frame| MediaTime::new(frame, 30);
    assert_eq!(number(&lane.wait(at(10), LIMIT).unwrap()), 10);
    let bytes = OpenOptions::new().write(true).open(&path).unwrap();
    bytes.set_len(path.metadata().unwrap().len() / 2).unwrap();
    let mut last = 10;
    let error = loop {
        match lane.wait(at(last + 1), LIMIT) {
            Ok(frame) => last = i64::from(number(&frame)),
            Err(error) => break error,
        }
        assert!(last < 59, "the cut was never noticed");
    };
    assert_eq!(error.code(), "unreadable");
    assert!(last >= 16, "{last}");
    lane.seek(at(5));
    assert_eq!(number(&lane.wait(at(5), LIMIT).unwrap()), 5);
}

#[test]
fn damaged_files_give_frames_or_an_error_and_never_hang() {
    for name in ["truncated.mp4", "corrupted.mp4"] {
        let lane = lane_of(&open(name));
        let started = Instant::now();
        let mut shown = 0;
        for frame in (0..240).step_by(3) {
            let at = MediaTime::new(frame, 30);
            lane.seek(at);
            shown += usize::from(lane.wait(at, LIMIT).is_ok());
        }
        assert!(shown > 20, "{name}: {shown} of 80");
        assert!(started.elapsed() < LIMIT, "{name}");
    }
    for name in ["no-header.mp4", "empty.mp4", "text.mp4", "playlist.mp4"] {
        let address = MediaAddress::File(media_set().join(name));
        assert!(MediaFile::open(&address, &tools()).is_err(), "{name}");
    }
}

#[test]
fn closing_gives_everything_back() {
    let pool = LanePool::shared();
    let lanes: Vec<_> = (0..4).map(|_| lane_of(&open("hlg.mp4"))).collect();
    for lane in &lanes {
        lane.wait(MediaTime::from_seconds(1.0), LIMIT).unwrap();
        assert!(lane.state().reference_bytes > 0);
    }
    assert!(pool.used().decoders >= 4);
    lanes[0].park();
    let deadline = Instant::now() + LIMIT;
    while lanes[0].state().reference_bytes > 0 {
        assert!(Instant::now() < deadline, "the parked decoder stays open");
        std::thread::sleep(Duration::from_millis(5));
    }
}
