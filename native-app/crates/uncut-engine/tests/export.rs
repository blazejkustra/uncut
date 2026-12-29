//! Whole exports with the parts every system has, read back from the file.

use std::fs;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde_json::{Value, json};
use tempfile::TempDir;
use uncut_engine::finished::Finished;
use uncut_engine::test_support::{SIZE, Shelf, clip, film, make_click_film};
use uncut_engine::{
    EngineError, ExportProgress, ExportReport, ExportSettings, ExportStep, Platform, export,
};
use uncut_media::test_support::tools;
use uncut_media::{
    Cancel, Codec, EncodeSettings, Encoder, Encoders, Frame, FrameSink, MediaError, PixelLayout,
    Quality,
};

/// Of a click from its first sample.
const HALF_A_CLICK: f64 = 0.00025;

struct Stage {
    folder: TempDir,
    platform: Platform,
    shelf: Arc<Shelf>,
}

impl Stage {
    fn new() -> Self {
        let folder = tempfile::tempdir().unwrap();
        let shelf = Shelf::default();
        fs::create_dir(folder.path().join("footage")).unwrap();
        let clicks = folder.path().join("footage/clicks.mov");
        shelf.put_file("clicks", make_click_film(clicks, 30.0, 6.0));
        fs::create_dir(folder.path().join("out")).unwrap();
        Self {
            folder,
            platform: Platform::portable(tools()).expect("a GPU"),
            shelf: Arc::new(shelf),
        }
    }

    fn output(&self) -> PathBuf {
        self.folder.path().join("out/video.mp4")
    }

    fn settings(&self, clips: &[Value]) -> ExportSettings {
        ExportSettings {
            project: Arc::clone(film(30.0, clips).project()),
            range: None,
            output: self.output(),
            overwrite: false,
            size: SIZE,
            fps: None,
            codec: Codec::H264,
            encoder: Encoder::Software,
            quality: Quality::Draft,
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

    fn export(&self, settings: &ExportSettings) -> Result<ExportReport, EngineError> {
        self.export_with(settings, &Cancel::default(), &mut |_| {})
    }

    fn export_with(
        &self,
        settings: &ExportSettings,
        cancel: &Cancel,
        progress: &mut dyn FnMut(ExportProgress),
    ) -> Result<ExportReport, EngineError> {
        let library = Arc::clone(&self.shelf) as _;
        export(&self.platform, library, settings, progress, cancel)
    }

    fn files_beside(&self, output: &Path) -> Vec<String> {
        let entries = fs::read_dir(output.parent().unwrap()).unwrap();
        let mut names: Vec<_> = entries
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }
}

fn numbers(ranges: impl IntoIterator<Item = Range<u32>>) -> Vec<u32> {
    ranges.into_iter().flatten().collect()
}

#[test]
fn every_picture_and_every_click_is_in_its_place() {
    let stage = Stage::new();
    let clips = [
        clip("a", "clicks", 0, 45, json!({})),
        clip("b", "clicks", 90, 30, json!({})),
    ];
    let mut told = Vec::new();
    let settings = stage.settings(&clips);
    let report = stage
        .export_with(&settings, &Cancel::default(), &mut |now| told.push(now))
        .unwrap();
    assert_eq!((report.encoder, report.frames), (Encoder::Software, 75));
    assert!(report.warnings.is_empty());
    let video = Finished::new(stage.output());
    video.assert_is_good("h264", "30/1", &numbers([0..45, 90..120]));
    let clicks = [0.25, 0.75, 1.25, 1.75, 2.25].map(|at| at + HALF_A_CLICK);
    video.assert_clicks_at(&clicks);
    assert_eq!(stage.files_beside(&stage.output()), ["video.mp4"]);
    let last = told.last().unwrap();
    assert_eq!(
        (last.step, last.done, last.total),
        (ExportStep::Rendering, 75, 75)
    );
    assert!(told.is_sorted_by_key(|now| now.done));
}

#[test]
fn a_part_at_another_rate_and_size() {
    let stage = Stage::new();
    let settings = ExportSettings {
        range: Some(30.0..90.0),
        fps: Some(24_000.0 / 1001.0),
        size: (320, 180),
        codec: Codec::Hevc,
        ..stage.settings(&[clip("a", "clicks", 0, 150, json!({}))])
    };
    let report = stage.export(&settings).unwrap();
    assert_eq!(report.frames, 48);
    let video = Finished::new(stage.output());
    let facts = video.facts();
    assert_eq!(facts["streams"][0]["width"], 320);
    let shown: Vec<_> = video.numbers();
    assert_eq!((shown[0], shown[47], shown.len()), (30, 89, 48));
    video.assert_is_good("hevc", "24000/1001", &shown);
    assert!(shown.is_sorted());
    video.assert_clicks_at(&[0.25, 0.75, 1.25, 1.75].map(|at| at + HALF_A_CLICK));
}

#[test]
fn a_transparent_master_keeps_its_alpha() {
    let stage = Stage::new();
    let half = json!({ "transform": { "x": 0, "y": 0, "w": 320, "h": 360, "fit": "cover" } });
    let settings = ExportSettings {
        output: stage.folder.path().join("out/video.mov"),
        codec: Codec::ProRes4444,
        alpha: true,
        ..stage.settings(&[clip("a", "clicks", 0, 5, half)])
    };
    stage.export(&settings).unwrap();
    let facts = Finished::new(&settings.output).facts();
    let video = &facts["streams"][0];
    assert_eq!(
        (&video["codec_name"], &video["profile"]),
        (&"prores".into(), &"4444".into())
    );
    assert!(video["pix_fmt"].as_str().unwrap().starts_with("yuva444p"));
    Finished::new(&settings.output).assert_names_its_colours();
    assert_eq!(facts["streams"][1]["codec_name"], "pcm_s24le");
    let alpha = Finished::new(&settings.output).alpha();
    assert!(alpha.0 > 250 && alpha.1 < 5, "{alpha:?}");
}

#[test]
fn nothing_is_left_of_a_cancelled_export() {
    let stage = Stage::new();
    let settings = stage.settings(&[clip("a", "clicks", 0, 150, json!({}))]);
    for picture in [0, 1, 70, 149, 150] {
        let cancel = Cancel::default();
        let mut stop = |now: ExportProgress| {
            if now.done == picture {
                cancel.cancel();
            }
        };
        let ended = stage.export_with(&settings, &cancel, &mut stop);
        assert!(matches!(ended, Err(EngineError::Cancelled)), "{ended:?}");
        assert!(stage.files_beside(&stage.output()).is_empty());
    }
}

#[test]
fn nothing_is_overwritten_without_leave() {
    let stage = Stage::new();
    let settings = stage.settings(&[clip("a", "clicks", 0, 10, json!({}))]);
    let mut appear = |now: ExportProgress| {
        if now.done == 5 {
            fs::write(stage.output(), "mine").unwrap();
        }
    };
    let ended = stage.export_with(&settings, &Cancel::default(), &mut appear);
    assert!(matches!(ended, Err(EngineError::Exists(_))), "{ended:?}");
    assert_eq!(fs::read_to_string(stage.output()).unwrap(), "mine");
    let overwrite = ExportSettings {
        overwrite: true,
        ..settings.clone()
    };
    stage.export(&overwrite).unwrap();
    assert_eq!(Finished::new(stage.output()).numbers().len(), 10);
    let onto_footage = ExportSettings {
        output: stage.folder.path().join("out/../footage/clicks.mov"),
        ..overwrite
    };
    let refused = stage.export(&onto_footage).unwrap_err().to_string();
    assert!(refused.contains("would replace footage this project uses"));
    assert_eq!(stage.files_beside(&stage.output()), ["video.mp4"]);
}

#[test]
fn a_missing_file_ends_the_export_with_its_name() {
    let stage = Stage::new();
    stage
        .shelf
        .put_file("gone", stage.folder.path().join("gone.mov"));
    let clips = [
        clip("a", "clicks", 0, 40, json!({})),
        clip("b", "gone", 0, 10, json!({})),
    ];
    let ended = stage.export(&stage.settings(&clips));
    let Err(EngineError::Media { media, error }) = ended else {
        panic!("{ended:?}");
    };
    assert_eq!(
        (media.as_deref(), error.code()),
        (Some("gone"), "not-found")
    );
    assert!(stage.files_beside(&stage.output()).is_empty());
}

#[test]
fn an_empty_timeline_is_refused() {
    let stage = Stage::new();
    let ended = stage.export(&stage.settings(&[])).unwrap_err();
    assert_eq!(
        ended.to_string(),
        "The timeline is empty: there's nothing to export yet."
    );
}

/// A hardware encoder that stops at its fifth picture.
struct Broken;

impl Encoders for Broken {
    fn available(&self) -> Vec<(Codec, Encoder)> {
        vec![(Codec::H264, Encoder::Hardware)]
    }

    fn open(&self, settings: &EncodeSettings) -> Result<Box<dyn FrameSink>, MediaError> {
        fs::write(&settings.path, "half a video")?;
        Ok(Box::new(Self))
    }
}

impl FrameSink for Broken {
    fn layout(&self) -> PixelLayout {
        PixelLayout::I420
    }

    fn frame(&mut self, index: u64, _: Arc<Frame>) -> Result<(), MediaError> {
        if index < 5 {
            return Ok(());
        }
        Err(MediaError::Encoder("no session".into()))
    }

    fn sound(&mut self, _: &[[f32; 2]]) -> Result<(), MediaError> {
        Ok(())
    }

    fn finish(self: Box<Self>) -> Result<(), MediaError> {
        panic!("it can't get here")
    }
}

#[test]
fn the_software_encoder_takes_over_from_one_that_fails() {
    let mut stage = Stage::new();
    stage.platform.encoders.insert(0, Arc::new(Broken));
    let settings = ExportSettings {
        encoder: Encoder::Hardware,
        ..stage.settings(&[clip("a", "clicks", 0, 20, json!({}))])
    };
    let report = stage.export(&settings).unwrap();
    assert_eq!(report.encoder, Encoder::Software);
    assert_eq!(
        report.warnings,
        ["The hardware encoder failed on this Mac, so the software one made the video."]
    );
    assert_eq!(
        Finished::new(stage.output()).numbers(),
        (0..20).collect::<Vec<_>>()
    );
    stage.platform.encoders.truncate(1);
    fs::remove_file(stage.output()).unwrap();
    let ended = stage.export(&settings).unwrap_err().to_string();
    assert!(ended.contains("no session"), "{ended}");
    assert!(stage.files_beside(&stage.output()).is_empty());
}
