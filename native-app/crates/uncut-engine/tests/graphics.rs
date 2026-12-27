//! Graphics written as scripts in single pictures and in exports.

mod common;

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

use common::{NUMBER, Studio, graphic, project, timeline};
use serde_json::{Value, json};
use uncut_engine::finished::Finished;
use uncut_engine::test_support::{SIZE, clip, number_of};
use uncut_engine::{EngineError, ExportReport, ExportSettings, Grabber, Platform, export};
use uncut_media::test_support::tools;
use uncut_media::{Cancel, Codec, Encoder, Quality};
use uncut_render::Picture;

/// A white box that crosses a black picture, 24 pixels a frame.
const MOVING: &str = "
    import { rect } from 'uncut';
    export default (t, { width, height }) => [rect({ w: width, h: height, fill: '#000' }), rect({ x: 20 + t * 720, y: 100, w: 60, h: 60, fill: '#fff' })];
";

fn platform() -> Platform {
    Platform::portable(tools()).expect("a GPU")
}

impl Studio {
    fn output(&self) -> PathBuf {
        self.graphics().with_file_name("video.mp4")
    }

    fn grabber(&self) -> Grabber {
        Grabber::new(platform(), Arc::clone(&self.shelf) as _).expect("a grabber")
    }

    fn settings(&self, clips: &[Value], over: &[Value]) -> ExportSettings {
        ExportSettings {
            project: project(clips, over),
            range: None,
            output: self.output(),
            overwrite: true,
            size: SIZE,
            fps: None,
            codec: Codec::H264,
            encoder: Encoder::Software,
            quality: Quality::High,
            bitrate: None,
            alpha: false,
            sound: true,
            target_lufs: None,
            motion_blur: None,
            burn_captions: true,
            soft_subtitles: None,
            page: None,
        }
    }

    fn export(&self, settings: &ExportSettings) -> Result<ExportReport, EngineError> {
        let library = Arc::clone(&self.shelf) as _;
        export(
            &platform(),
            library,
            settings,
            &mut |_| {},
            &Cancel::default(),
        )
    }
}

fn film(frames: u32) -> [Value; 1] {
    [clip("film", "h264-bframes.mp4", 0, frames, json!({}))]
}

/// How many pixels are neither white nor black around the moving box in its tenth frame.
fn half_lit(picture: &Picture) -> usize {
    let row = 130 * picture.size.0 as usize;
    let around = (row + 230..row + 380).map(|pixel| picture.rgba[pixel * 4]);
    around.filter(|level| (24..232).contains(level)).count()
}

#[test]
fn a_graphic_runs_on_its_own_time() {
    let studio = Studio::new();
    let item = graphic(
        "number",
        "number.js",
        10,
        20,
        json!({ "in": 5, "skips": [{ "at": 8, "frames": 100 }], "props": { "more": 1000 } }),
    );
    let mut expected: Vec<u32> = (0..10).collect();
    expected.extend(1005..1013);
    expected.extend(1113..1125);
    expected.extend(30..40);
    let settings = studio.settings(&film(40), std::slice::from_ref(&item));
    let report = studio.export(&settings).expect("a video");
    assert!(report.warnings.is_empty(), "{:?}", report.warnings);
    assert_eq!(Finished::new(studio.output()).numbers(), expected);
    let timeline = timeline(&film(40), &[item]);
    let mut grabber = studio.grabber();
    for frame in [35, 12, 17, 18, 29, 9] {
        let picture = grabber.grab(&timeline, f64::from(frame), SIZE);
        let number = number_of(&picture.expect("a picture"));
        assert_eq!(number, expected[frame as usize], "frame {frame}");
    }
}

#[test]
fn an_items_changes_to_the_elements_are_drawn() {
    let studio = Studio::new();
    let changed = json!({
        "props": { "more": 7 },
        "elements": { "cell-1": { "hidden": true }, "cell-0": { "color": "#000000" } },
    });
    let timeline = timeline(&film(30), &[graphic("number", "number.js", 0, 30, changed)]);
    let picture = studio.grabber().grab(&timeline, 0.0, SIZE);
    // The film's own number is under the hidden cell, and it is 0.
    assert_eq!(number_of(&picture.expect("a picture")), 4);
}

#[test]
fn a_graphic_that_fails_stops_the_export_and_says_where() {
    let studio = Studio::new();
    let broken = NUMBER.replace(
        "=> cells(",
        "=> frame >= 21 ? [rect({ x: 'left' })] : cells(",
    );
    studio.write("broken.js", &broken);
    let more = json!({ "name": "Counter" });
    let item = graphic("number", "broken.js", 6, 60, more);
    let refused = studio.export(&studio.settings(&film(70), &[item]));
    let Err(EngineError::Graphic { item, message }) = refused else {
        panic!("{refused:?}");
    };
    assert_eq!(item, "number");
    let expected = "The graphic \"Counter\" (graphics/broken.js) couldn't be drawn at 0.70 s (its \
                    frame 21): ";
    assert!(message.starts_with(expected), "{message}");
    assert!(message.contains(".x"), "{message}");
    assert!(!studio.output().exists());
}

#[test]
fn a_graphic_that_hangs_or_eats_memory_ends_the_export() {
    let studio = Studio::new();
    let hanging = "export default () => { while (true) {} };";
    let greedy = "export default () => { const all = []; while (true) all.push('x'.repeat(1e6) + all.length); };";
    let looped = "while (true) {}\nexport default () => [];";
    let cases = [
        ("hanging.js", hanging, "took longer than 5000 ms"),
        ("greedy.js", greedy, "out of memory"),
        ("looped.js", looped, "took longer than 5000 ms"),
    ];
    for (name, script, why) in cases {
        studio.write(name, script);
        let settings = studio.settings(&film(30), &[graphic("bad", name, 0, 30, json!({}))]);
        let begun = Instant::now();
        let refused = studio.export(&settings).expect_err("no video").to_string();
        assert!(refused.contains(why), "{refused}");
        let all_frames = 30 * 5;
        assert!(
            begun.elapsed().as_secs() < all_frames,
            "{:?}",
            begun.elapsed()
        );
    }
}

#[test]
fn a_graphic_without_its_file_is_left_out_with_a_warning() {
    let studio = Studio::new();
    let over = [
        graphic("gone", "gone.js", 0, 30, json!({ "name": "Title" })),
        graphic("old", "old.html", 0, 30, json!({})),
    ];
    let report = studio.export(&studio.settings(&film(30), &over));
    let report = report.expect("a video");
    let expected = [
        "\"Title\": graphics/gone.js isn't drawn: it can't be read: ",
        "old.html isn't in the video: HTML graphics are no longer supported.",
    ];
    assert_eq!(report.warnings.len(), 2, "{:?}", report.warnings);
    for words in expected {
        let mut told = report.warnings.iter();
        assert!(
            told.any(|told| told.starts_with(words)),
            "{:?}",
            report.warnings
        );
    }
    let numbers: Vec<u32> = (0..30).collect();
    assert_eq!(Finished::new(studio.output()).numbers(), numbers);
}

#[test]
fn a_single_picture_goes_on_without_a_graphic_that_cant_be_read() {
    let studio = Studio::new();
    let mut grabber = studio.grabber();
    let mut picture = |name: &str| {
        let over = graphic("title", name, 0, 30, json!({}));
        let timeline = timeline(&film(30), &[over]);
        grabber.grab(&timeline, 5.0, SIZE).expect("a picture")
    };
    let (gone, old) = (picture("gone.js"), picture("old.html"));
    assert_eq!((number_of(&gone), number_of(&old)), (5, 5));
    assert!(
        gone.rgba != old.rgba,
        "an old graphic is named in its place"
    );
}

#[test]
fn media_in_a_graphic_show_the_frame_that_was_asked_for() {
    let studio = Studio::new();
    studio.write(
        "screen.js",
        "import { footage, image } from 'uncut';
         export default (t, { width, height }) => [
             footage({ media: 'h264-one-gop.mp4', time: 1 + t * 2, x: 0, y: 0, w: width, h: height }),
             image({ src: 'photo.png', x: 500, y: 200, w: 100, h: 100 }),
             image({ src: 'still.png', x: 200, y: 200, w: 100, h: 100 }),
         ];",
    );
    let photo = uncut_media::test_support::media_set().join("still.png");
    std::fs::copy(photo, studio.graphics().join("photo.png")).expect("a copy");
    let item = graphic("screen", "screen.js", 0, 30, json!({}));
    let settings = studio.settings(&film(30), std::slice::from_ref(&item));
    studio.export(&settings).expect("a video");
    let expected: Vec<u32> = (0..30).map(|frame| 30 + 2 * frame).collect();
    assert_eq!(Finished::new(studio.output()).numbers(), expected);
    let timeline = timeline(&film(30), &[item]);
    let picture = studio.grabber().grab(&timeline, 20.0, SIZE).expect("one");
    assert_eq!(number_of(&picture), 70);
    let part = |left: usize| -> Vec<u8> {
        let rows = (210..290).flat_map(|y| (left + 10..left + 90).map(move |x| (x, y)));
        rows.flat_map(|(x, y)| picture.rgba[(y * SIZE.0 as usize + x) * 4..][..4].to_vec())
            .collect()
    };
    let (photo, still) = (part(500), part(200));
    let is_alike = |(one, other): (&u8, &u8)| one.abs_diff(*other) <= 1;
    assert!(photo.iter().zip(&still).all(is_alike));
}

#[test]
fn a_picture_that_is_missing_in_a_graphic_is_named() {
    let studio = Studio::new();
    let script = "import { image } from 'uncut';
        export default () => [image({ src: 'photo.png', x: 0, y: 0, w: 10, h: 10 })];";
    studio.write("photo.js", script);
    std::fs::write(studio.graphics().join("photo.png"), "no picture").expect("a file");
    let timeline = timeline(&film(30), &[graphic("photo", "photo.js", 0, 30, json!({}))]);
    let refused = studio.grabber().grab(&timeline, 3.0, SIZE);
    let message = refused.expect_err("no picture").to_string();
    assert!(message.contains("\"photo.png\""), "{message}");
}

#[test]
fn a_shader_that_cant_be_compiled_is_the_graphics_trouble() {
    let studio = Studio::new();
    let script = "import { shader } from 'uncut';
        export default () => [shader({ wgsl: 'fn effect(', x: 0, y: 0, w: 10, h: 10 })];";
    studio.write("shader.js", script);
    let timeline = timeline(
        &film(30),
        &[graphic("light", "shader.js", 0, 30, json!({}))],
    );
    let refused = studio.grabber().grab(&timeline, 3.0, SIZE);
    assert!(
        matches!(&refused, Err(EngineError::Graphic { item, .. }) if item == "light"),
        "{:?}",
        refused.err()
    );
}

#[test]
fn motion_blur_smears_what_moves_and_keeps_what_doesnt() {
    let studio = Studio::new();
    studio.write("moving.js", MOVING);
    let at_ten = |blur: Option<(u16, f64)>, item: Value| {
        let settings = ExportSettings {
            motion_blur: blur,
            range: Some(10.0..11.0),
            ..studio.settings(&film(30), &[item])
        };
        studio.export(&settings).expect("a video");
        let picture = Finished::new(&settings.output).picture();
        half_lit(&picture)
    };
    let moving = |more: Value| graphic("moving", "moving.js", 0, 30, more);
    let sharp = at_ten(None, moving(json!({})));
    let short = at_ten(Some((4, 90.0)), moving(json!({})));
    let long = at_ten(Some((4, 180.0)), moving(json!({})));
    let own = at_ten(Some((4, 90.0)), moving(json!({ "motionBlur": false })));
    assert!(sharp <= 4 && own <= 4, "{sharp} {own}");
    assert!((7..=12).contains(&short), "{short}");
    assert!((14..=22).contains(&long), "{long}");
}

#[test]
fn a_component_brings_its_picture() {
    let studio = Studio::new();
    let mut grabber = studio.grabber();
    let mut framed = |media: &str| {
        let frame = json!({
            "id": "frame", "type": "component", "component": "component.image-frame",
            "start": 0, "duration": 30, "props": { "image": { "media": media } },
            "transform": { "x": 100, "y": 60, "w": 440, "h": 240 },
        });
        let picture = grabber.grab(&timeline(&film(30), &[frame]), 20.0, SIZE);
        picture.expect("a picture").rgba
    };
    let (one, other) = (framed("still.png"), framed("clear.png"));
    let differs = one.iter().zip(&other).filter(|(a, b)| a != b);
    assert!(differs.count() > 20_000);
}

#[test]
fn a_component_is_never_cut_at_its_box() {
    let studio = Studio::new();
    let frame = |radius: u32, scale: f64| {
        json!({
            "id": "frame", "type": "component", "component": "component.image-frame",
            "start": 0, "duration": 30,
            "props": { "image": { "media": "still.png" }, "shadow": true },
            "transform": {
                "x": 200, "y": 120, "w": 240, "h": 120, "radius": radius, "scale": scale,
            },
        })
    };
    let mut grabber = studio.grabber();
    let mut grab = |radius, scale| {
        let picture = grabber.grab(&timeline(&film(30), &[frame(radius, scale)]), 20.0, SIZE);
        picture.expect("a picture").rgba
    };
    assert!(grab(40, 1.0) == grab(0, 1.0));
    assert!(grab(40, 1.5) == grab(0, 1.5));
}

/// The edges of what shows on black: left, top, right, bottom.
fn edges(picture: &Picture) -> [f64; 4] {
    let width = picture.size.0 as usize;
    let lit = picture.rgba.as_chunks::<4>().0.iter().enumerate();
    let lit = lit.filter(|(_, pixel)| pixel[..3].iter().any(|level| *level > 12));
    let nothing = [f64::MAX, f64::MAX, 0.0, 0.0];
    lit.fold(nothing, |[left, top, right, bottom], (place, _)| {
        let (x, y) = ((place % width) as f64, (place / width) as f64);
        [left.min(x), top.min(y), right.max(x), bottom.max(y)]
    })
}

#[test]
fn graphics_and_components_move_as_their_animation_is_called() {
    let studio = Studio::new();
    let white = "
        import { rect } from 'uncut';
        export default () => [rect({ x: 200, y: 120, w: 240, h: 120, fill: '#fff' })];
    ";
    studio.write("white.js", white);
    let transform = json!({ "x": 200, "y": 120, "w": 240, "h": 120 });
    let component = json!({
        "id": "frame", "type": "component", "component": "component.image-frame",
        "start": 0, "duration": 40, "transform": transform,
        "props": { "image": { "media": "still.png" } },
    });
    let mut grabber = studio.grabber();
    for item in [graphic("white", "white.js", 0, 40, json!({})), component] {
        let kind = item["type"].clone();
        let mut at = |slot: &str, module: &str, frame: f64| {
            let mut item = item.clone();
            item["animation"] = json!({ slot: { "module": module, "duration": 20 } });
            let picture = grabber.grab(&timeline(&[], &[item]), frame, SIZE);
            edges(&picture.expect("a picture"))
        };
        let [left, top, right, bottom] = at("in", "move.fade", 30.0);
        let (wide, high) = (right - left, bottom - top);
        let mut is_so = |slot: &str, module: &str, frame: f64, test: &dyn Fn([f64; 4]) -> bool| {
            let seen = at(slot, module, frame);
            println!("{kind} {slot} {module} at {frame}: {seen:?}");
            assert!(test(seen), "{kind} {slot} {module}: {seen:?} at {frame}");
        };
        let is_small = |[l, t, r, b]: [f64; 4]| {
            let middle = ((l + r - left - right) / 2.0, (t + b - top - bottom) / 2.0);
            r - l < wide - 6.0 && b - t < high - 3.0 && middle.0.abs() < 2.0 && middle.1.abs() < 2.0
        };
        let is_large = |[l, t, r, b]: [f64; 4]| r - l > wide + 6.0 && b - t > high + 3.0;
        for (slot, frame) in [("in", 3.0), ("out", 36.0)] {
            for module in ["move.zoom", "move.scale", "move.pop"] {
                is_so(slot, module, frame, &is_small);
            }
            is_so(slot, "move.rise", frame, &|[.., b]| {
                (b - bottom).abs() > 3.0
            });
            is_so(slot, "move.slide-left", frame, &|[l, ..]| {
                (l - left).abs() > 6.0
            });
            is_so(slot, "move.wipe", frame, &|[l, _, r, _]| {
                r < right - 20.0 || l > r
            });
            is_so(slot, "move.bounce", frame, &|[_, t, ..]| t < top - 6.0);
            is_so(slot, "move.blur", frame, &|[l, _, r, _]| r - l > wide + 2.0);
        }
        is_so("loop", "move.pulse", 10.0, &is_large);
        is_so("loop", "move.wiggle", 5.0, &|[_, t, _, b]| {
            b - t > high + 6.0
        });
        is_so("loop", "move.wiggle", 20.0, &|seen| {
            seen == [left, top, right, bottom]
        });
    }
}
