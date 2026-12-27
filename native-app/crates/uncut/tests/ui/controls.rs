//! Every control of the Inspector is seen in the picture, and gone from it after an undo.

use std::fs;

use image::{RgbaImage, imageops};
use serde_json::{Value, json};

use crate::app::{App, middle};
use crate::formats::add_title;
use crate::inspector::{at, flip, press, slider, typed};
use crate::properties::{open_at, seek, select};
use crate::real::{Place, footage, import};

/// Soft colours on the left and sharp shapes on the right, with bars above and below.
pub const STILL: &str = "color=black:s=320x480:r=30,format=rgb24,\
    geq=r='40+X*0.55':g='60+Y*0.33':b='200-X*0.5',trim=end_frame=1[soft];\
    testsrc2=s=320x480:r=30,format=rgb24,trim=end_frame=1[sharp];\
    [soft][sharp]hstack,loop=-1:1:0,setpts=N/30/TB,trim=duration=4";
/// The share of the picture that a change is seen in, and that an undo may leave.
const SEEN: f64 = 0.004;
pub const GONE: f64 = 0.0005;

/// The outlines and handles of what is selected.
fn is_outline(pixel: &image::Rgba<u8>) -> bool {
    let [red, green, blue, _] = pixel.0.map(i32::from);
    blue > 200 && blue - red > 100 && (110..200).contains(&green)
}

pub fn difference(a: &RgbaImage, b: &RgbaImage) -> f64 {
    if a.dimensions() != b.dimensions() {
        return 1.0;
    }
    let differs = |(a, b): &(&image::Rgba<u8>, &image::Rgba<u8>)| {
        let is_other = a.0.iter().zip(b.0).any(|(a, b)| a.abs_diff(b) > 8);
        is_other && !is_outline(a) && !is_outline(b)
    };
    let count = a.pixels().zip(b.pixels()).filter(differs).count();
    count as f64 / f64::from(a.width() * a.height())
}

pub struct Table {
    pub app: App,
    /// What the picture shows, unless something else was done since.
    now: Option<RgbaImage>,
    shots: Vec<RgbaImage>,
}

impl Table {
    pub fn new(app: App) -> Self {
        Self {
            app,
            now: None,
            shots: Vec::new(),
        }
    }

    /// Something that isn't looked at.
    pub fn quiet(&mut self, change: impl FnOnce(&mut App)) {
        change(&mut self.app);
        self.now = None;
    }

    pub fn view(&mut self) -> RgbaImage {
        let state = self.app.state();
        let place = [0, 1, 2, 3].map(|index| state["onPicture"]["picture"][index].as_f64());
        let window = state["window"][0].as_f64().unwrap();
        let shot = self.app.pixels();
        let density = f64::from(shot.width()) / window;
        let [x, y, w, h] = place.map(|it| (it.unwrap() * density).max(0.0) as u32);
        imageops::crop_imm(&shot, x, y, w, h).to_image()
    }

    pub fn until(&mut self, what: &str, from: &RgbaImage, fits: impl Fn(f64) -> bool) -> RgbaImage {
        let mut last = 0.0;
        for _ in 0..40 {
            let now = self.view();
            last = difference(from, &now);
            if fits(last) {
                self.now = Some(now.clone());
                return now;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        self.app.picture(&format!("controls-failed-{what}"));
        panic!("{what}: {last:.4} of the picture differs");
    }

    /// A change that stays for the ones after it.
    pub fn keep(&mut self, name: &str, change: impl FnOnce(&mut App)) -> RgbaImage {
        let before = match self.now.take() {
            Some(now) => now,
            None => self.view(),
        };
        change(&mut self.app);
        let after = self.until(name, &before, |share| share > SEEN);
        self.shots.push(imageops::thumbnail(&after, 240, 135));
        before
    }

    pub fn see(&mut self, name: &str, change: impl FnOnce(&mut App)) {
        let before = self.keep(name, change);
        self.app.key("cmd+z");
        self.until(&format!("{name}, undone"), &before, |share| share < GONE);
    }

    pub fn see_number(&mut self, name: &str, words: &str) {
        self.see(name, |app| typed(app, name, words));
    }

    pub fn see_choice(&mut self, name: &str, choice: &str) {
        self.see(&format!("{name}, {choice}"), |app| {
            choose(app, name, choice)
        });
    }

    pub fn see_colour(&mut self, name: &str) {
        self.see(name, |app| paint(app, name));
    }

    /// All shots in rows of six, in the order of the table.
    pub fn sheet(self, name: &str) {
        let Some(folder) = std::env::var_os("UNCUT_PICTURES") else {
            return;
        };
        let rows = self.shots.len().div_ceil(6) as u32;
        let mut sheet = RgbaImage::new(6 * 244, rows * 139);
        for (index, shot) in self.shots.iter().enumerate() {
            let (column, row) = ((index % 6) as i64, (index / 6) as i64);
            imageops::replace(&mut sheet, shot, column * 244, row * 139);
        }
        let path = std::path::Path::new(&folder).join(format!("controls-{name}.png"));
        sheet.save(path).unwrap();
    }
}

/// The name of the button that starts like this and goes on with what is chosen.
fn chooser(app: &mut App, name: &str) -> String {
    let start = format!("{name}, ");
    let nodes = app.tree();
    let mut buttons = nodes.iter().filter(|node| node["role"] == "AXButton");
    let found = buttons.find_map(|node| node["name"].as_str().filter(|it| it.starts_with(&start)));
    let names = || nodes.iter().filter_map(|node| node["name"].as_str());
    found
        .unwrap_or_else(|| panic!("no {name} among {:?}", names().collect::<Vec<_>>()))
        .to_string()
}

pub fn choose(app: &mut App, name: &str, choice: &str) {
    let button = chooser(app, name);
    press(app, &button);
    pick_entry(app, choice);
}

pub fn pick_entry(app: &mut App, choice: &str) {
    let entry = app.find_role("AXMenuItem", choice);
    app.click(middle(&entry));
}

/// Another colour from the field of the picker.
pub fn paint(app: &mut App, name: &str) {
    let button = chooser(app, name);
    press(app, &button);
    let field = app.find_role("AXSlider", "Saturation and brightness");
    let part = |start: &str, length: &str, part: f64| {
        field[start].as_f64().unwrap() + field[length].as_f64().unwrap() * part
    };
    app.click(crate::app::At(
        part("x", "width", 0.9),
        part("y", "height", 0.15),
    ));
    app.key("escape");
}

pub fn write_tracks(place: &Place, change: impl FnOnce(&mut Vec<Value>)) {
    let mut project = place.saved();
    change(project["tracks"].as_array_mut().unwrap());
    fs::write(place.film().join("project.json"), project.to_string()).unwrap();
}

#[test]
fn every_value_of_a_clip_is_seen_and_undone() {
    let place = Place::new();
    let mut app = place.with_footage(STILL);
    open_at(&mut app, "V1");
    let mut table = Table::new(app);
    for choice in ["Fill", "Stretch"] {
        table.see_choice("Framing", choice);
    }
    let numbers = [
        ("X", "300"),
        ("Y", "200"),
        ("Width", "900"),
        ("Height", "500"),
        ("Scale", "50"),
        ("Rotation", "20"),
        ("Opacity", "40"),
        ("Corner radius", "540"),
    ];
    for (name, words) in numbers {
        table.see_number(name, words);
    }

    table.keep("Crop to half", |app| {
        flip(app, "Crop");
        app.press("Done");
        let width = slider(app, "Crop, w");
        assert_eq!(width["value"], "1920 px", "{width}");
        app.drag(at(&width, 1.0), at(&width, 0.5), "");
        let half = app.state()["item"]["effects"][0]["params"]["w"].clone();
        assert!((940.0..980.0).contains(&half.as_f64().unwrap()), "{half}");
    });
    for (name, words) in [
        ("Crop, x", "300"),
        ("Crop, y", "300"),
        ("Crop, h", "400"),
        ("Crop, corner radius", "300"),
        ("Crop, feather", "300"),
    ] {
        table.see_number(name, words);
    }
    table.see_choice("Shape", "Ellipse");
    table.quiet(|app| flip(app, "Crop"));

    table.quiet(|app| press(app, "Adjust"));
    let sliders = [
        ("Exposure", "1"),
        ("Contrast", "80"),
        ("Saturation", "-80"),
        ("Temperature", "80"),
        ("Tint", "80"),
        ("Highlights", "-90"),
        ("Shadows", "90"),
        ("Vibrance", "100"),
    ];
    for (name, words) in sliders {
        let before = table.keep(name, |app| typed(app, name, words));
        let knob = slider(&mut table.app, name);
        table.app.double_click(at(&knob, 0.5));
        table.until(&format!("{name}, reset"), &before, |share| share < GONE);
    }
    table.see_choice("Look", "Noir");
    table.quiet(|app| choose(app, "Look", "Noir"));
    table.see_number("Strength", "20");
    table.quiet(|app| choose(app, "Look", "None"));

    for name in [
        "Blur",
        "Sharpen",
        "Vignette",
        "Film grain",
        "Glow",
        "RGB split",
        "Pixelate",
        "Mirror",
        "Posterize",
        "Invert",
        "Letterbox",
        "Chroma key",
    ] {
        let before = table.keep(name, |app| {
            press(app, "Add an effect");
            app.press(name);
        });
        flip(&mut table.app, name);
        table.until(&format!("{name}, off"), &before, |share| share < GONE);
        table.quiet(|app| press(app, &format!("Remove {}", name.to_lowercase())));
    }
    table.app.key("escape");
    table.app.key("escape");
    table.see_colour("Background");
    table.sheet("clip");
}

#[test]
fn the_keys_row_goes_from_key_to_key_and_eases_the_move() {
    let place = Place::new();
    let mut app = place.with_footage("color=0x909090:s=640x360:r=30:d=4");
    open_at(&mut app, "V1");
    seek(&mut app, "0");
    flip(&mut app, "Add a key for opacity");
    seek(&mut app, "2");
    typed(&mut app, "Opacity", "0");
    let mut table = Table::new(app);
    table.keep("Previous key", |app| press(app, "Previous key"));
    assert_eq!(table.app.number("frame"), 0.0);
    table.keep("Next key", |app| press(app, "Next key"));
    assert_eq!(table.app.number("frame"), 60.0);
    table.quiet(|app| seek(app, "1"));
    for ease in ["Ease in", "Ease out", "Spring, snap"] {
        table.see(ease, |app| {
            press(app, "Previous key");
            press(app, "Ease to the next key");
            pick_entry(app, ease);
            seek(app, "1");
        });
    }
    table.sheet("keys");
}

#[test]
fn every_value_of_a_text_is_seen_and_undone() {
    let place = Place::new();
    add_title(&place);
    write_tracks(&place, |tracks| {
        let text = tracks.iter_mut().find(|it| it["kind"] == "text").unwrap();
        text["items"][0]["text"] = json!("Day four\nof the Trip");
        text["items"][0]["style"] = json!({ "size": 200 });
        text["items"][0]["transform"] = json!({ "x": 200, "y": 300 });
    });
    let mut app = place.with_footage("color=0x707070:s=640x360:r=30:d=4");
    open_at(&mut app, "V2");
    seek(&mut app, "1");
    let mut table = Table::new(app);
    for (name, choice) in [
        ("Look", "Highlight"),
        ("Weight", "Black"),
        ("Letters", "Capitals"),
    ] {
        table.see_choice(name, choice);
    }
    table.see("Italic", |app| flip(app, "Italic"));
    table.see("Accent", |app| press(app, "Accent the selected words"));
    for (name, words) in [
        ("Size", "300"),
        ("Letter spacing", "0.2"),
        ("Line height", "2"),
        ("X", "500"),
        ("Y", "100"),
        ("Rotation", "15"),
        ("Opacity", "40"),
    ] {
        table.see_number(name, words);
    }
    for name in ["Align centre", "Align right"] {
        table.see(name, |app| flip(app, name));
    }
    table.see_number("Width", "600");
    table.see_colour("Colour");
    table.see("Font", |app| {
        let button = chooser(app, "Font");
        press(app, &button);
        app.write("georgia");
        app.wait();
        app.key("return");
    });

    table.keep("Outline", |app| flip(app, "Outline"));
    table.see_number("Outline width", "20");
    table.see_colour("Outline colour");
    table.quiet(|app| flip(app, "Outline"));
    table.keep("Shadow", |app| {
        flip(app, "Shadow");
        typed(app, "Shadow X", "30");
        typed(app, "Shadow opacity", "100");
    });
    table.see_number("Shadow X", "90");
    table.see_number("Shadow Y", "90");
    table.see_number("Shadow blur", "60");
    table.see_number("Shadow opacity", "20");
    table.see_colour("Shadow colour");
    table.quiet(|app| flip(app, "Shadow"));
    table.keep("Background", |app| {
        flip(app, "Background");
        typed(app, "Padding", "60");
    });
    table.see_number("Box opacity", "20");
    table.see_number("Padding", "120");
    table.see_number("Box radius", "240");
    table.see_choice("Around", "Each line");
    table.see_colour("Background colour");
    table.quiet(|app| flip(app, "Background"));

    table.quiet(|app| press(app, "Animation"));
    table.quiet(|app| seek(app, "0.1"));
    for name in [
        "Fade",
        "Rise",
        "Slide",
        "Wipe",
        "Word by word",
        "Typewriter",
        "Zoom",
        "Bounce",
        "Blur",
        "Scale",
        "Pop",
    ] {
        table.see_choice("In", name);
    }
    table.quiet(|app| choose(app, "In", "Word by word"));
    table.quiet(|app| typed(app, "In length", "1"));
    table.see_choice("Words", "Rise");
    table.see_choice("Words", "Fade");
    table.sheet("text");
}

#[test]
fn every_transition_is_seen_in_its_middle_and_undone() {
    let place = Place::new();
    let mut app = place.with_footage(STILL);
    let other = footage(
        &place.path().join("other.mp4"),
        "gradients=s=640x480:r=30:d=4:c0=0x802010:c1=0xE0C040:x0=0:x1=640:speed=0.00001",
    );
    import(&mut app, &[&other]);
    assert!(app.quit());
    let media = place.saved()["media"].clone();
    write_tracks(&place, |tracks| {
        for track in tracks {
            let is_main = track["role"] == "main";
            track["items"] = json!([]);
            if is_main {
                track["items"] = json!([
                    { "id": "one", "type": "clip", "media": media[0]["id"], "in": 30, "duration": 60 },
                    { "id": "two", "type": "clip", "media": media[1]["id"], "in": 30, "duration": 60 },
                ]);
            }
        }
    });
    let mut app = place.open();
    app.press("Inspector");
    app.resize(1440, 900);
    let two = app.on_lane("V1", 90.0);
    app.click(two);
    seek(&mut app, "2");
    let mut table = Table::new(app);
    table.keep("Crossfade", |app| choose(app, "Type", "Crossfade"));
    for kind in [
        "Dip", "Flash", "Blur", "Zoom", "Wipe", "Push", "Slide", "Iris", "Circle", "Clock",
        "Split", "Box", "Diamond", "Diagonal", "Blinds",
    ] {
        table.see_choice("Type", kind);
    }
    table.quiet(|app| choose(app, "Type", "Dip"));
    table.see_choice("Colour", "White");
    table.quiet(|app| choose(app, "Type", "Wipe"));
    for way in ["Left", "Up", "Down"] {
        table.see_choice("Direction", way);
    }
    table.quiet(|app| seek(app, "00:00:01:20"));
    table.see_number("Transition length", "1.5");
    table.sheet("transition");
}

#[test]
fn a_background_and_its_layer_are_seen_and_undone() {
    let place = Place::new();
    write_tracks(&place, |tracks| {
        let solid = |id: &str, colour: &str| {
            json!([{
                "id": id, "type": "component", "component": "component.solid", "start": 0,
                "duration": 90, "props": { "color": colour },
            }])
        };
        let track = |id: &str, items: Value| json!({ "id": id, "kind": "video", "name": id, "items": items });
        tracks.insert(0, track("under", solid("low", "#803020")));
        tracks.insert(0, track("over", solid("high", "#208040")));
    });
    let mut app = place.open();
    app.press("Inspector");
    app.resize(1440, 900);
    let lanes = app.state()["lanes"].as_array().unwrap().clone();
    let number = |id: &str| {
        let is_it = |lane: &&Value| lane["clips"].to_string().contains(id);
        lanes.iter().find(is_it).unwrap()["number"]
            .as_str()
            .unwrap()
            .to_string()
    };
    select(&mut app, &number("high"));
    let mut table = Table::new(app);
    table.see("Send backward", |app| press(app, "Send backward"));
    table.see_colour("Colour");
    table.keep("Linear", |app| choose(app, "Fill", "Linear gradient"));
    table.see_number("Angle", "20");
    for name in ["Start", "End"] {
        table.see_colour(name);
    }
    table.keep("Middle colour", |app| flip(app, "Middle colour"));
    table.see_colour("Middle");
    table.see_choice("Fill", "Radial gradient");
    table.see_number("Grain", "80");
    table.quiet(|app| select(app, &number("low")));
    table.see("Bring forward", |app| press(app, "Bring forward"));
    table.sheet("background");
}
