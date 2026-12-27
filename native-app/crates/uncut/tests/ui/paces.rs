//! Clips at other speeds among others, with their sounds.

use std::path::Path;

use serde_json::Value;

use crate::app::App;
use crate::inspector::typed;
use crate::real::{Place, clips, import};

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
