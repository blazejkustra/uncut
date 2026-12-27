//! Clips at other speeds among others, with their sounds.

use std::path::Path;
use std::process::Command;

use serde_json::Value;

use crate::app::App;
use crate::controls::choose;
use crate::export::wait_for;
use crate::inspector::{flip, typed, typed_length};
use crate::real::{Place, clips, import, make};

const SECONDS: [u32; 6] = [3, 5, 7, 4, 6, 2];

fn film(place: &Place) -> App {
    let mut app = place.open();
    let files = SECONDS.map(|seconds| place.clip(&format!("take-{seconds}.mp4"), seconds));
    let files = files.each_ref().map(|file| file.as_path() as &Path);
    import(&mut app, &files);
    for (index, seconds) in SECONDS.iter().enumerate() {
        app.press(&format!(
            "Add take-{seconds}.mp4 to the end of the main track"
        ));
        app.until("on the timeline", |app| clips(app, "V1").len() == index + 1);
    }
    app.press("Inspector");
    app.press("Fit the project");
    app
}

fn number(clip: &Value, field: &str) -> f64 {
    clip[field].as_f64().unwrap()
}

fn select(app: &mut App, index: usize) {
    app.press("Fit the project");
    let clip = clips(app, "V1")[index].clone();
    let middle = number(&clip, "start") + number(&clip, "duration") / 2.0;
    let at = app.on_lane("V1", middle);
    app.click(at);
    let selected = app.selected();
    assert_eq!(selected.first().map(String::as_str), clip["id"].as_str());
}

fn sounds(app: &mut App) -> Vec<Value> {
    ["A1", "A2", "A3"]
        .iter()
        .flat_map(|lane| clips(app, lane))
        .collect()
}

#[test]
fn every_clip_of_a_film_takes_any_speed() {
    let place = Place::new();
    let mut app = film(&place);
    let third = clips(&mut app, "V1")[2].clone();
    app.unlink("V1", number(&third, "start") + 60.0);
    for (index, speed) in [
        (1, "2"),
        (0, "0.7"),
        (4, "3.7"),
        (3, "0.35"),
        (5, "1.3"),
        (0, "7.1"),
    ] {
        select(&mut app, index);
        let revision = app.number_in("/project/revision");
        typed(&mut app, "Speed", speed);
        app.until("another speed", |app| {
            app.number_in("/project/revision") == revision + 1.0
        });
        assert!(app.state()["toast"].is_null(), "{}", app.state()["toast"]);
        let sounds = sounds(&mut app);
        assert_eq!(sounds.len(), 6);
        for (clip, seconds) in clips(&mut app, "V1").iter().zip(SECONDS) {
            let name = format!("take-{seconds}.mp4");
            let sound = sounds.iter().find(|sound| sound["name"] == *name).unwrap();
            if seconds != 7 {
                assert_eq!(number(clip, "start"), number(sound, "start"), "{name}");
                assert_eq!(
                    number(clip, "duration"),
                    number(sound, "duration"),
                    "{name}"
                );
            }
        }
    }
    app.picture("paces");
    let revision = app.number_in("/project/revision");
    app.key("cmd+z");
    app.until("one step back", |app| {
        app.number_in("/project/revision") == revision + 1.0
    });
    assert_eq!(number(&clips(&mut app, "V1")[0], "duration"), 128.0);
    assert_eq!(number(&sounds(&mut app)[0], "duration"), 128.0);
}

#[test]
fn sounds_that_move_up_after_a_delete_make_room_for_each_other() {
    let place = Place::new();
    let mut app = film(&place);
    app.unlink("V1", 45.0);
    select(&mut app, 0);
    app.key("shift+delete");
    app.until("one clip less", |app| clips(app, "V1").len() == 5);
    assert!(app.state()["toast"].is_null(), "{}", app.state()["toast"]);
    let all = sounds(&mut app);
    let start = |name: &str| {
        let sound = all.iter().find(|sound| sound["name"] == name).unwrap();
        number(sound, "start")
    };
    assert_eq!((all.len(), start("take-3.mp4")), (6, 0.0));
    for clip in clips(&mut app, "V1") {
        assert_eq!(
            start(clip["name"].as_str().unwrap()),
            number(&clip, "start")
        );
    }
    app.press("Fit the project");
    app.picture("follow-room");
    app.key("cmd+z");
    app.until("one step back", |app| clips(app, "V1").len() == 6);
    assert_eq!(clips(&mut app, "A1").len(), 6);
    assert!(clips(&mut app, "A2").is_empty());
}

/// Four seconds that are white and beep a tenth of a second at 0.8 and at 3.6 seconds.
fn flashes(path: &Path) {
    let is_on = "between(t,0.8,0.899)+between(t,3.6,3.699)";
    let picture = format!(
        "color=black:s=640x360:r=30:d=4,drawbox=c=white:t=fill:enable='{is_on}',format=yuv420p"
    );
    let sound = format!("aevalsrc='({is_on})*0.5*sin(2*PI*1000*t)':s=48000:d=4");
    let inputs = ["-f", "lavfi", "-i", &picture, "-f", "lavfi", "-i", &sound];
    let codecs = ["-c:v", "libx264", "-preset", "ultrafast", "-c:a", "aac"];
    make(&[&inputs[..], &codecs[..]].concat(), path);
}

fn decoded(file: &str, arguments: &[&str]) -> Vec<u8> {
    let mut ffmpeg = Command::new("ffmpeg");
    ffmpeg.args(["-v", "error", "-threads", "2", "-i", file]);
    let output = ffmpeg.args(arguments).arg("-").output().unwrap();
    assert!(output.status.success());
    output.stdout
}

/// The flash can have come at any time since the last picture.
const FRAME: f64 = 1.0 / 30.0;

/// The seconds at which something begins after a pause.
fn beginnings(is_on: impl Iterator<Item = bool>, rate: f64) -> Vec<f64> {
    let pause = rate / 5.0;
    let mut last = f64::NEG_INFINITY;
    let mut found = Vec::new();
    for (at, _) in is_on.enumerate().filter(|(_, is_on)| *is_on) {
        let at = at as f64;
        if at - last > pause {
            found.push(at / rate);
        }
        last = at;
    }
    found
}

/// When the picture of the film flashes and when it beeps.
fn exported(app: &mut App, index: usize, name: &str) -> (Vec<f64>, Vec<f64>) {
    app.press("Export");
    let field = app.place("File name");
    app.click(field);
    app.key("cmd+a");
    app.write(name);
    app.key("return");
    let job = wait_for(app, index, "done");
    app.key("escape");
    let file = job["output"].as_str().unwrap();
    let light = ["-vf", "scale=1:1,format=gray", "-f", "rawvideo"];
    let light = decoded(file, &light);
    let sound = decoded(file, &["-ac", "1", "-ar", "48000", "-f", "u8"]);
    let flashes = beginnings(light.iter().map(|light| *light > 120), 30.0);
    let beeps = beginnings(sound.iter().map(|level| level.abs_diff(128) > 20), 48_000.0);
    (flashes, beeps)
}

#[test]
fn a_linked_sound_beeps_when_the_picture_flashes_at_any_pace() {
    let place = Place::new();
    let shot = place.path().join("shot.mp4");
    flashes(&shot);
    let mut app = place.open();
    import(&mut app, &[&shot]);
    app.press("Add shot.mp4 to the end of the main track");
    app.until("on the timeline", |app| clips(app, "A1").len() == 1);
    app.press("Inspector");
    select(&mut app, 0);
    type Change = fn(&mut App);
    let changes: [(&str, usize, f64, Change); 7] = [
        ("backwards", 2, 0.002, |app| flip(app, "Backwards")),
        ("backwards-flash-out", 2, 0.015, |app| {
            choose(app, "Ramp", "Flash out")
        }),
        ("flash-out", 2, 0.015, |app| flip(app, "Backwards")),
        ("hero", 2, 0.015, |app| choose(app, "Ramp", "Hero")),
        ("bullet", 2, 0.015, |app| choose(app, "Ramp", "Bullet")),
        ("held", 2, 0.002, |app| {
            choose(app, "Ramp", "None");
            flip(app, "Hold the last frame");
            typed_length(app, "6s");
        }),
        ("looped", 3, 0.002, |app| {
            typed_length(app, "4s");
            flip(app, "Hold the last frame");
            flip(app, "Loop");
            typed_length(app, "6s");
        }),
    ];
    for (index, (name, count, apart, change)) in changes.into_iter().enumerate() {
        change(&mut app);
        app.wait();
        app.press("Fit the project");
        app.picture(&format!("pace-{name}"));
        let (picture, sound) = (clips(&mut app, "V1"), clips(&mut app, "A1"));
        assert_eq!(picture[0]["duration"], sound[0]["duration"], "{name}");
        let (flashes, beeps) = exported(&mut app, index, name);
        println!("{name}: {flashes:?} {beeps:?}");
        assert_eq!((flashes.len(), beeps.len()), (count, count), "{name}");
        for (flash, beep) in flashes.iter().zip(&beeps) {
            let moment = flash - FRAME..=*flash;
            let is_near = *beep > moment.start() - apart && *beep < moment.end() + apart;
            assert!(is_near, "{name}: {flash} and {beep}");
        }
    }
}
