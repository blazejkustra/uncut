//! What the viewer shows against what the export has at the same frame.
#![cfg(target_os = "macos")]

use std::sync::Arc;

use serde_json::{Value, json};
use uncut_core::Timeline;
use uncut_core::clip_box::Rect;
use uncut_engine::finished::Finished;
use uncut_engine::test_support::{News, Reel, Shelf};
use uncut_engine::{ExportSettings, Player, Program, View, export, timer_pacer};
use uncut_media::test_support::tools;
use uncut_media::{Cancel, Codec, Encoder, Quality};
use uncut_model::{JsonField, Project};

const CANVAS: (u32, u32) = (1280, 720);
const LEAST_SIMILARITY: f64 = 0.97;

fn clip(media: &str, more: &Value) -> Value {
    let mut clip = json!({ "id": media, "type": "clip", "media": media, "in": 30, "duration": 30 });
    let fields = clip.as_object_mut().unwrap();
    fields.extend(more.as_object().unwrap().clone());
    clip
}

fn film() -> Arc<Timeline> {
    let clips = [
        clip("h264-bframes.mp4", &json!({})),
        clip("hevc-10bit.mov", &json!({ "speed": 1.5 })),
        clip("hlg.mp4", &json!({})),
        clip("pq.mp4", &json!({ "opacity": 0.6 })),
        clip("rotated-90.mp4", &json!({})),
        clip(
            "h264-59.94.mp4",
            &json!({ "transform": { "x": 200, "y": 90, "w": 700, "h": 500, "radius": 60 } }),
        ),
    ];
    let names = clips.iter().map(|clip| clip["media"].as_str().unwrap());
    let media = names.map(|name| {
        json!({
            "id": name, "kind": "video", "name": name, "path": name,
            "probe": { "frames": 300, "width": 640, "height": 360 },
        })
    });
    let title = json!({
        "id": "title", "type": "text", "start": 0, "duration": 180, "text": "Same [[everywhere]]",
        "style": { "preset": "text.highlight", "size": 90 },
    });
    let project = json!({
        "format": "uncut/0",
        "name": "Parity",
        "canvas": { "width": CANVAS.0, "height": CANVAS.1, "fps": 30, "background": "#304050" },
        "media": media.collect::<Vec<_>>(),
        "tracks": [
            { "id": "text", "kind": "text", "name": "Text", "items": [title] },
            { "id": "main", "kind": "video", "role": "main", "name": "Main", "items": clips },
        ],
    });
    Arc::new(Timeline::new(&Arc::new(
        Project::from_value(project).unwrap(),
    )))
}

fn whole_canvas() -> View {
    View {
        layer: CANVAS,
        picture: Rect {
            x: 0.0,
            y: 0.0,
            w: CANVAS.0.into(),
            h: CANVAS.1.into(),
        },
        letterbox: [0.0, 0.0, 0.0, 1.0],
    }
}

#[test]
fn the_viewer_shows_what_the_export_has() {
    let film = film();
    let shelf = Shelf::of_the_media_set();
    let folder = tempfile::tempdir().unwrap();
    let settings = ExportSettings {
        project: Arc::clone(film.project()),
        range: None,
        output: folder.path().join("video.mp4"),
        overwrite: false,
        size: CANVAS,
        fps: None,
        codec: Codec::H264,
        encoder: Encoder::Hardware,
        quality: Quality::High,
        bitrate: None,
        alpha: false,
        sound: true,
        target_lufs: None,
        motion_blur: None,
        burn_captions: true,
        soft_subtitles: Vec::new(),
        page: None,
    };
    let platform = uncut_mac::platform(tools()).unwrap();
    let library = Arc::clone(&shelf) as _;
    let report = export(
        &platform,
        library,
        &settings,
        &mut |_| {},
        &Cancel::default(),
    );
    assert_eq!(report.unwrap().warnings, Vec::<String>::new());

    let news = News::default();
    let player = Player::start(platform, shelf, news.teller()).unwrap();
    let (pacer, screen) = Reel::default().watch(timer_pacer(60.0), CANVAS);
    let _surface = player.attach(screen, Box::new(pacer));
    player.set_view(whole_canvas());
    player.show(Program::Timeline(film));
    let video = Finished::new(&settings.output);
    for frame in (5..180).step_by(13) {
        player.seek(frame.into());
        let shown = player.last_picture().unwrap();
        assert_eq!(shown.size, CANVAS);
        let similarity = video.similarity(frame as usize, &shown);
        println!("frame {frame}: {similarity:.4}");
        assert!(
            similarity >= LEAST_SIMILARITY,
            "frame {frame}: {similarity}"
        );
    }
    assert_eq!(news.troubles(), Vec::<String>::new());
}
