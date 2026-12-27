//! Copies of footage that stand in for it in the viewer, on the real service.

use std::path::PathBuf;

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
    let picture = "gradients=s=3840x2160:r=30:d=3:c0=black:c1=0x202020:x0=0:x1=3840,\
                   eq=brightness='t/4':eval=frame";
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
    pixels.get_pixel((x * scale) as u32, ((y + 8.0) * scale) as u32).0[1]
}

#[test]
fn large_footage_gets_a_proxy_and_a_backwards_clip_shows_when_its_copy_is_there() {
    let place = Place::new();
    let file = sunrise(&place);
    let mut app = place.open();
    import(&mut app, &[&file]);
    app.until("a proxy", |app| app.find(PLAYS).is_some());
    app.press("Add sunrise.mp4 at the playhead");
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
