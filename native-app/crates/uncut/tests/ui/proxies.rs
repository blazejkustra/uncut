//! Copies of footage that stand in for it in the viewer, on the real service.

use std::fs;
use std::path::{Path, PathBuf};

use image::{ImageFormat, RgbaImage};
use serde_json::json;

use crate::app::{App, At};
use crate::inspector::flip;
use crate::real::{Place, clips, import, make};
use crate::settings::at_page;

const PLAYS: &str = "Proxy. The preview plays a proxy of this file. Exports use the original.";
const RESTS: &str = "Proxy. The proxy is made. The preview plays the original (Settings).";

/// Goes from dark to light, in 4K.
fn sunrise(place: &Place) -> PathBuf {
    let path = place.path().join("sunrise.mp4");
    let picture = "gradients=s=3840x2160:r=30:d=2:c0=black:c1=0x202020:x0=0:x1=3840,\
                   eq=brightness='t*3/8':eval=frame";
    let arguments = ["-f", "lavfi", "-i", picture, "-c:v", "libx264"];
    let quick = ["-preset", "ultrafast", "-pix_fmt", "yuv420p"];
    make(&[&arguments[..], &quick[..]].concat(), &path);
    path
}

fn light(app: &mut App) -> u8 {
    let At(x, y) = app.place("Viewer");
    let width = app.number_in("/window/0");
    let pixels = app.pixels();
    let scale = f64::from(pixels.width()) / width;
    pixels.get_pixel((x * scale) as u32, (y * scale) as u32).0[1]
}

/// The green of the small picture on the clip at a frame.
fn film(app: &mut App, frame: f64) -> u8 {
    let At(x, y) = app.on_lane("V1", frame);
    let width = app.number_in("/window/0");
    let pixels = app.pixels();
    let scale = f64::from(pixels.width()) / width;
    pixels
        .get_pixel((x * scale) as u32, ((y + 8.0) * scale) as u32)
        .0[1]
}

/// How much of the backwards copy is there, while the viewer says so.
fn turned(app: &mut App) -> Option<f64> {
    let notes = app.state()["notes"].to_string();
    let (_, rest) = notes.split_once("backwards… ")?;
    rest.split_once(" %")?.0.parse().ok()
}

#[test]
fn large_footage_gets_a_proxy_and_a_backwards_clip_shows_when_its_copy_is_there() {
    let place = Place::new();
    let file = sunrise(&place);
    let mut app = place.open();
    import(&mut app, &[&file]);
    app.until("a proxy", |app| app.find(PLAYS).is_some());
    app.press("Add sunrise.mp4 to the end of the main track");
    app.until("on the timeline", |app| clips(app, "V1").len() == 1);
    app.until("the dark start", |app| light(app) < 60);
    if app.find("Backwards").is_none() {
        app.press("Inspector");
    }
    flip(&mut app, "Backwards");
    app.until("why there is no picture", |app| {
        app.state()["notes"].to_string().contains("backwards")
    });
    app.picture("turned-backwards");
    app.until("the second half of the copy", |app| {
        turned(app).is_none_or(|percent| percent >= 50.0)
    });
    app.until("the light end", |app| light(app) > 120);
    assert_eq!(app.state()["notes"], json!([]));
    let end = clips(&mut app, "V1")[0]["duration"].as_f64().unwrap();
    app.until("the film on the clip runs backwards", |app| {
        film(app, end * 0.02) > 120 && film(app, end * 0.98) < 60
    });
    app.picture("proxy-and-backwards");
    at_page(&mut app, "Editing");
    app.press("Use proxies");
    app.key("escape");
    app.until("the original", |app| app.find(RESTS).is_some());
}

type Bars = [[u8; 3]; 7];

/// Where the picture of a film in 16:9 is: left, top, width and height, as parts of the whole.
const WHOLE: [f64; 4] = [0.0, 0.0, 1.0, 1.0];

/// The colours of the upper row of the bars.
fn bars_of(picture: &RgbaImage, area: [f64; 4]) -> Bars {
    let size = [picture.width(), picture.height()].map(f64::from);
    std::array::from_fn(|bar| {
        let across = 0.125 + 0.75 * (bar as f64 + 0.5) / 7.0;
        let x = (area[0] + area[2] * across) * size[0];
        let y = (area[1] + area[3] * 0.3) * size[1];
        let [r, g, b, _] = picture.get_pixel(x as u32, y as u32).0;
        [r, g, b]
    })
}

fn bars_in(film: &Path, filters: &str) -> Bars {
    let shot = film.with_extension("shot.png");
    let filters =
        format!("{filters}scale=in_color_matrix=bt709:in_range=tv:out_range=pc,format=rgb24");
    let input = film.to_str().unwrap();
    make(&["-i", input, "-vf", &filters, "-frames:v", "1"], &shot);
    let picture = image::load_from_memory_with_format(&fs::read(shot).unwrap(), ImageFormat::Png);
    bars_of(&picture.unwrap().into_rgba8(), WHOLE)
}

/// Of the viewer, also while it plays.
fn bars_seen(app: &mut App) -> Bars {
    let path = app.home().join("seen.png");
    app.tell(json!({ "do": "screenshot", "path": path, "now": true }));
    let picture = image::load_from_memory_with_format(&fs::read(path).unwrap(), ImageFormat::Png);
    let viewer = app
        .tree_now()
        .into_iter()
        .find(|it| it["name"] == "Preview");
    let viewer = viewer.expect("a viewer");
    let part = |name: &str| viewer[name].as_f64().unwrap();
    let state = app.state_now();
    let [width, height] = [0, 1].map(|side| state["window"][side].as_f64().unwrap());
    let wide = (part("width") - 28.0).min((part("height") - 28.0) * 16.0 / 9.0);
    let high = wide * 9.0 / 16.0;
    let left = part("x") + (part("width") - wide) / 2.0;
    let top = part("y") + (part("height") - high) / 2.0;
    let area = [left / width, top / height, wide / width, high / height];
    bars_of(&picture.unwrap().into_rgba8(), area)
}

fn apart(a: &Bars, b: &Bars) -> u8 {
    let pairs = a.iter().flatten().zip(b.iter().flatten());
    pairs.map(|(a, b)| a.abs_diff(*b)).max().unwrap()
}

/// The files that were made in a folder of the project's cache.
fn made_in(project: &Path, folder: &str, extension: &str) -> Vec<PathBuf> {
    let entries = fs::read_dir(project.join(".cache").join(folder));
    let paths = entries.into_iter().flatten().flatten().map(|it| it.path());
    paths
        .filter(|path| path.extension().is_some_and(|it| it == extension))
        .collect()
}

fn bars_of_jpeg(project: &Path, folder: &str, area: [f64; 4]) -> Bars {
    let path = made_in(project, folder, "jpg").remove(0);
    let bytes = fs::read(path).unwrap();
    let picture = image::load_from_memory_with_format(&bytes, ImageFormat::Jpeg);
    bars_of(&picture.unwrap().into_rgba8(), area)
}

/// Three seconds of colour bars in HEVC, which gets a small copy.
fn bars_film(place: &Place, name: &str, pixels: &str, tags: &str) -> PathBuf {
    let film = place.path().join(format!("{name}.mp4"));
    let bars = format!("smptehdbars=s=1280x720:r=30:d=3,{pixels},setparams={tags}");
    let source = ["-f", "lavfi", "-i", &bars];
    let coded = "-c:v libx265 -preset ultrafast -crf 8 -tag:v hvc1 \
                 -x265-params log-level=none:pools=2";
    let coded: Vec<&str> = coded.split_whitespace().collect();
    make(&[&source[..], &coded].concat(), &film);
    film
}

/// In the viewer at rest and while it plays, in the library, on the timeline, in the small copy
/// and in an export.
fn looks_alike_everywhere(place: &Place, film: &Path, wanted: &Bars) {
    let name = film.file_stem().unwrap().to_str().unwrap();
    let mut app = place.open();
    import(&mut app, &[film]);
    app.until("a proxy", |app| app.find(PLAYS).is_some());
    app.press(&format!("Add {name}.mp4 to the end of the main track"));
    app.until("on the timeline", |app| clips(app, "V1").len() == 1);
    app.until("the still picture", |app| {
        apart(&bars_seen(app), wanted) <= 8
    });
    let still = bars_seen(&mut app);
    let project = place.film();
    app.until("the film strip", |_| {
        !made_in(&project, "filmstrips", "jpg").is_empty()
    });
    app.picture(&format!("colours-{name}"));
    let hlg = "HDR (HLG): tone-mapped to SDR in the preview and the export";
    assert_eq!(app.says(hlg), name == "hlg");
    app.press("Play");
    app.until("playing", |app| {
        app.state_now()["frame"].as_f64().unwrap() > 20.0
    });
    let playing = bars_seen(&mut app);
    app.key("space");
    let copies = made_in(&project, "proxies", "mp4");

    app.press("Export");
    app.key("cmd+return");
    app.until("exported", |app| {
        app.state()["exports"][0]["phase"] == "done"
    });
    let output = app.state()["exports"][0]["output"].clone();
    let first_of_strip = [0.0, 0.0, 0.1, 1.0];
    for (what, seen) in [
        ("still", still),
        ("playing", playing),
        ("poster", bars_of_jpeg(&project, "thumbs", WHOLE)),
        (
            "film strip",
            bars_of_jpeg(&project, "filmstrips", first_of_strip),
        ),
        ("copy", bars_in(&copies[0], "")),
        ("export", bars_in(Path::new(output.as_str().unwrap()), "")),
    ] {
        let far = apart(&seen, wanted);
        println!("{name}, {what}: {far} of 255 from ffmpeg, {seen:?}");
        assert!(far <= 8, "{name}, {what}: {seen:?} for {wanted:?}");
    }
}

#[test]
fn hdr_looks_the_same_in_the_viewer_in_a_proxy_and_in_an_export() {
    for (name, transfer) in [("hlg", "arib-std-b67"), ("pq", "smpte2084")] {
        let place = Place::new();
        let film = bars_film(
            &place,
            name,
            "scale=out_color_matrix=bt2020,format=yuv420p10le",
            &format!("color_primaries=bt2020:color_trc={transfer}:colorspace=bt2020nc"),
        );
        let mapped = format!(
            "scale=in_transfer={transfer}:in_primaries=bt2020:out_transfer=bt709:\
             out_primaries=bt709:out_color_matrix=bt709:out_range=tv:intent=perceptual,"
        );
        let wanted = bars_in(&film, &mapped);
        let raw = bars_in(&film, "");
        assert!(
            apart(&wanted, &raw) > 16,
            "{name} says little: {wanted:?} {raw:?}"
        );
        looks_alike_everywhere(&place, &film, &wanted);
    }
}

#[test]
fn hd_without_colour_tags_looks_like_the_same_film_with_them() {
    let pixels = "scale=out_color_matrix=bt709:out_range=tv,format=yuv420p";
    let named = |tag: &str| format!("color_primaries={tag}:color_trc={tag}:colorspace={tag}");
    let place = Place::new();
    let tagged = bars_film(&place, "tagged", pixels, &named("bt709"));
    let wanted = bars_in(&tagged, "");
    looks_alike_everywhere(&place, &tagged, &wanted);

    let place = Place::new();
    let untagged = bars_film(&place, "untagged", pixels, &named("unknown"));
    let as_sd = bars_in(
        &untagged,
        "scale=in_color_matrix=bt601:out_color_matrix=bt709,",
    );
    assert!(apart(&wanted, &as_sd) > 16, "{wanted:?} {as_sd:?}");
    looks_alike_everywhere(&place, &untagged, &wanted);
}
