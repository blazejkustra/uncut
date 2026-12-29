//! Exports with the Mac's own encoders, read back from the file.
#![cfg(target_os = "macos")]

use std::sync::Arc;

use serde_json::json;
use uncut_engine::finished::Finished;
use uncut_engine::test_support::{SIZE, Shelf, clip, film, make_click_film};
use uncut_engine::{ExportSettings, export};
use uncut_media::test_support::tools;
use uncut_media::{Cancel, Codec, Encoder, Quality};

fn settings(folder: &std::path::Path, codec: Codec) -> ExportSettings {
    let clips = [
        clip("a", "clicks", 0, 45, json!({})),
        clip("b", "clicks", 90, 30, json!({})),
    ];
    ExportSettings {
        project: Arc::clone(film(30.0, &clips).project()),
        range: None,
        output: folder.join("video.mp4"),
        overwrite: false,
        size: SIZE,
        fps: None,
        codec,
        encoder: Encoder::Hardware,
        quality: Quality::Standard,
        bitrate: None,
        alpha: false,
        sound: true,
        target_lufs: None,
        motion_blur: None,
        burn_captions: true,
        soft_subtitles: Vec::new(),
        page: None,
    }
}

#[test]
fn the_hardware_makes_videos_with_everything_in_its_place() {
    let folder = tempfile::tempdir().unwrap();
    let shelf = Arc::new(Shelf::default());
    let footage = make_click_film(folder.path().join("clicks.mov"), 30.0, 6.0);
    shelf.put_file("clicks", footage);
    let platform = uncut_mac::platform(tools()).unwrap();
    let numbers: Vec<u32> = (0..45).chain(90..120).collect();
    for (codec, name, fps) in [
        (Codec::H264, "h264", None),
        (Codec::Hevc, "hevc", None),
        (Codec::H264, "h264", Some(30_000.0 / 1001.0)),
    ] {
        let settings = ExportSettings {
            fps,
            overwrite: true,
            ..settings(folder.path(), codec)
        };
        let library = Arc::clone(&shelf) as _;
        let cancel = Cancel::default();
        let report = export(&platform, library, &settings, &mut |_| {}, &cancel).unwrap();
        assert_eq!(report.encoder, Encoder::Hardware);
        assert!(report.warnings.is_empty());
        let video = Finished::new(&settings.output);
        if fps.is_some() {
            video.assert_is_good(name, "30000/1001", &numbers);
        } else {
            video.assert_is_good(name, "30/1", &numbers);
        }
        video.assert_clicks_at(&[0.25, 0.75, 1.25, 1.75, 2.25].map(|at| at + 0.00025));
    }
    let left = std::fs::read_dir(folder.path()).unwrap().count();
    assert_eq!(left, 2);
}
