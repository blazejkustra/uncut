//! A process that has to end takes its tools with it. One test, alone in its file: it stops all of
//! them, and lets none start after.

use std::time::{Duration, Instant};

use uncut_media::test_support::tools;
use uncut_media::tools::{end_all_tools, stop_all_tools};
use uncut_media::{Codec, EncodeSettings, Encoder, Quality, Rate, pipe_encoders};

#[test]
fn an_encoder_that_waits_for_its_end_is_stopped_and_none_starts_after_the_end() {
    let folder = tempfile::tempdir().unwrap();
    let settings = EncodeSettings {
        path: folder.path().join("video.mp4"),
        size: (640, 360),
        rate: Rate { num: 30, den: 1 },
        codec: Codec::H264,
        encoder: Encoder::Software,
        quality: Quality::High,
        bitrate: None,
        alpha: false,
        sound: true,
    };
    let mut sink = pipe_encoders(&tools()).open(&settings).unwrap();
    stop_all_tools();
    let started = Instant::now();
    let samples = [[0.0; 2]; 480];
    while sink.sound(&samples).is_ok() {
        assert!(started.elapsed() < Duration::from_secs(5));
    }
    drop(sink);
    assert_eq!(std::fs::read_dir(folder.path()).unwrap().count(), 0);
    let mut sink = pipe_encoders(&tools()).open(&settings).unwrap();
    end_all_tools();
    while sink.sound(&samples).is_ok() {
        assert!(started.elapsed() < Duration::from_secs(10));
    }
    drop(sink);
    assert!(pipe_encoders(&tools()).open(&settings).is_err());
}
