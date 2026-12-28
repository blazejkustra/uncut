//! Whoever is in a shot stays in the picture when the film gets a tall shape.

use std::path::Path;
use std::process::Command;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::support::projects::video;
use crate::support::read_project;
use crate::support::talk::{Talk, call, edit, read};

/// Where the face of the drawn person is, as a share of the picture's width.
const FACE: f64 = 0.273;

/// Two seconds of a drawn person who sits at the left third.
fn sitting(file: &Path) {
    let person = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/support/person.png");
    let mut ffmpeg = Command::new("ffmpeg");
    ffmpeg.args(["-v", "error", "-y", "-threads", "2", "-filter_threads", "2"]);
    ffmpeg.args(["-f", "lavfi", "-i", "color=0xb8b0a0:s=1280x720:r=30:d=2"]);
    ffmpeg.args(["-i", person, "-filter_complex", "overlay=x=170:y=255"]);
    ffmpeg.args(["-c:v", "libx264", "-preset", "ultrafast"]);
    ffmpeg.args(["-pix_fmt", "yuv420p", "-threads", "2"]);
    assert!(ffmpeg.arg(file).status().unwrap().success());
}

/// An edited film of the same person: at the left for two seconds, then a picture without anybody,
/// which dissolves around the fourth second into the person at the right.
fn edited(file: &Path) {
    let person = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/support/person.png");
    let mut ffmpeg = Command::new("ffmpeg");
    ffmpeg.args(["-v", "error", "-y", "-threads", "2", "-filter_threads", "2"]);
    for picture in [
        "color=0xb8b0a0:s=1280x720:r=30:d=2",
        "testsrc2=s=1280x720:r=30:d=2.5",
        "color=0x506878:s=1280x720:r=30:d=2.5",
    ] {
        ffmpeg.args(["-f", "lavfi", "-i", picture]);
    }
    let mix = [
        "[3]split[a][b]",
        "[0][a]overlay=x=170:y=255[left]",
        "[2][b]overlay=x=750:y=255[right]",
        "[left][1]concat[cut]",
        "[cut]settb=1/30[cut];[right]settb=1/30[right]",
        "[cut][right]xfade=duration=1:offset=3.5,format=yuv420p",
    ];
    ffmpeg.args(["-i", person, "-filter_complex", &mix.join(";")]);
    ffmpeg.args(["-c:v", "libx264", "-preset", "ultrafast", "-threads", "2"]);
    assert!(ffmpeg.arg(file).status().unwrap().success());
}

fn film(plan: &Value) -> Talk {
    film_of(plan, 60, sitting)
}

fn film_of(plan: &Value, frames: u32, draw: fn(&Path)) -> Talk {
    let mut talk = Talk::new(plan, &[]);
    let file = talk.server.work().join("talk.mp4");
    draw(&file);
    let mut media = video("speaker", &file);
    media["probe"] = json!({ "frames": frames, "fps": 30, "width": 1280, "height": 720 });
    let clip =
        json!({ "id": "talk", "type": "clip", "media": "speaker", "in": 0, "duration": frames });
    talk.client.ok(
        "project.edit",
        json!({ "ops": [
            { "op": "add_media", "media": media },
            { "op": "insert_item", "track": "main", "item": clip },
        ] }),
    );
    talk
}

fn shots(film: &Path) -> Vec<Value> {
    let project = read_project(film);
    let mut tracks = project["tracks"].as_array().unwrap().iter();
    let main = tracks.find(|track| track["id"] == "main");
    main.unwrap()["items"].as_array().unwrap().clone()
}

fn shot(film: &Path) -> Value {
    shots(film).remove(0)
}

fn lengths(shots: &[Value]) -> Vec<f64> {
    let lengths = shots.iter().map(|shot| shot["duration"].as_f64().unwrap());
    lengths.collect()
}

/// The dissolve goes from frame 105 to 135.
fn assert_cut_at_changes(shots: &[Value]) {
    let lengths = lengths(shots);
    assert!(
        matches!(lengths[..], [60.0, middle, _] if (57.0..64.0).contains(&middle)),
        "{lengths:?}"
    );
}

/// How far the face is from the middle of a canvas 1080 wide. None when the middle of the picture
/// is shown.
fn face_beside_middle(shot: &Value) -> Option<f64> {
    let place = &shot["transform"];
    let (x, w) = (place["x"].as_f64()?, place["w"].as_f64()?);
    Some((x + w * FACE - 540.0).abs())
}

fn tall_shape() -> Value {
    let canvas = json!({ "width": 1080, "height": 1920, "fps": 30 });
    json!({
        "ops": [{ "op": "update_project", "set": { "canvas": canvas } }],
        "keepsPeople": true,
    })
}

fn tall(more: &Value) -> Value {
    let mut arguments = json!({ "format": "9:16", "where": "here" });
    let more = more.as_object().unwrap().clone();
    arguments.as_object_mut().unwrap().extend(more);
    call("format_change", arguments)
}

#[test]
fn an_agent_gives_a_film_a_tall_shape_with_its_speaker_in_the_picture() {
    let mut talk = film(&json!([
        [tall(&json!({}))],
        [tall(&json!({ "keepPeople": false }))],
        [tall(&json!({ "where": "copy" }))],
    ]));
    let wide = read_project(&talk.film);
    let is_mac = cfg!(target_os = "macos");
    let check = |shot: &Value, people: &Value| {
        let people = people.as_str().unwrap();
        if is_mac {
            assert!(face_beside_middle(shot).unwrap() < 40.0, "{shot}");
            assert!(shot["keys"].is_null(), "{shot}");
            assert!(people.starts_with("Whoever is in the shots"), "{people}");
        } else {
            assert!(face_beside_middle(shot).is_none(), "{shot}");
            assert!(people.contains("needs a Mac"), "{people}");
        }
    };

    talk.turn(&json!({ "prompt": "Vertical", "access": "auto" }), true);
    let answer = talk.answers()[0].expect_ok().json();
    check(&shot(&talk.film), &answer["people"]);
    let undone = talk.client.ok("project.undo", json!({}));
    assert_eq!(undone["project"]["canvas"], wide["canvas"]);
    assert_eq!(undone["project"]["tracks"], wide["tracks"]);

    talk.turn(&json!({ "prompt": "The middle", "access": "auto" }), true);
    let answer = talk.answers()[1].expect_ok().json();
    assert!(answer["people"].is_null(), "{answer}");
    assert_eq!(face_beside_middle(&shot(&talk.film)), None);
    talk.client.ok("project.undo", json!({}));

    talk.turn(&json!({ "prompt": "A copy", "access": "auto" }), true);
    let answer = talk.answers()[2].expect_ok().json();
    let copy = talk.film.with_file_name("Film 9x16.uncut");
    check(&shot(&copy), &answer["people"]);
    assert_eq!(read_project(&talk.film)["tracks"], wide["tracks"]);
}

#[test]
#[cfg(target_os = "macos")]
fn the_shape_and_the_people_are_one_step_of_undo_and_the_search_can_be_stopped() {
    let mut talk = film(&json!([]));
    let wide = read_project(&talk.film);
    let edit = tall_shape();
    talk.client.ok("project.edit", edit.clone());
    talk.client.ok("vision.peopleCancel", json!({}));
    std::thread::sleep(Duration::from_secs(2));
    assert_eq!(face_beside_middle(&shot(&talk.film)), None);
    talk.client.ok("project.undo", json!({}));

    talk.client.ok("project.edit", edit);
    let start = Instant::now();
    while face_beside_middle(&shot(&talk.film)).is_none() {
        assert!(start.elapsed() < Duration::from_secs(60), "nobody is kept");
        std::thread::sleep(Duration::from_millis(50));
    }
    let undone = talk.client.ok("project.undo", json!({}));
    assert_eq!(undone["project"]["canvas"], wide["canvas"]);
    assert_eq!(undone["project"]["tracks"], wide["tracks"]);
}

#[test]
#[cfg(target_os = "macos")]
fn each_shot_of_an_edited_file_is_framed_by_itself() {
    let mut talk = film_of(&json!([]), 195, edited);
    let wide = read_project(&talk.film);
    talk.client.ok("project.edit", tall_shape());
    let start = Instant::now();
    while shots(&talk.film).len() == 1 {
        assert!(start.elapsed() < Duration::from_secs(60), "it stays whole");
        std::thread::sleep(Duration::from_millis(50));
    }
    let framed = shots(&talk.film);
    assert_cut_at_changes(&framed);
    let middle_of_window = |shot: &Value| {
        let place = &shot["transform"];
        let x = place["x"].as_f64()?;
        Some((540.0 - x) / place["w"].as_f64()?)
    };
    let middles: Vec<_> = framed.iter().map(middle_of_window).collect();
    assert!((middles[0].unwrap() - FACE).abs() < 0.02, "{middles:?}");
    assert_eq!(middles[1], None);
    assert!((middles[2].unwrap() - 0.726).abs() < 0.02, "{middles:?}");
    let undone = talk.client.ok("project.undo", json!({}));
    assert_eq!(undone["project"]["tracks"], wide["tracks"]);
}

#[test]
fn a_clip_is_split_at_its_shot_changes_by_the_user_and_by_an_agent() {
    let split = json!({ "op": "split_at_shots", "items": ["talk"] });
    let steps = [
        read(),
        edit(std::slice::from_ref(&split), "Shots"),
        edit(&[split], "Again"),
    ];
    let mut talk = film_of(&json!([steps]), 195, edited);
    let whole = read_project(&talk.film);
    let asked = json!({ "itemIds": ["talk"] });
    let answer = talk.client.ok("vision.splitAtShots", asked.clone());
    assert_eq!(answer["summary"], "Split speaker at 2 shot changes");
    assert_cut_at_changes(&shots(&talk.film));
    let refused = talk.client.error("vision.splitAtShots", asked);
    let words = refused["message"].as_str().unwrap();
    assert!(
        words.starts_with("There are no shot changes in this clip"),
        "{words}"
    );
    let undone = talk.client.ok("project.undo", json!({}));
    assert_eq!(undone["project"]["tracks"], whole["tracks"]);

    talk.turn(&json!({ "prompt": "Split it", "access": "auto" }), true);
    let answers = talk.answers();
    answers[1].expect_ok();
    answers[2].expect_refused("There are no shot changes in this clip");
    assert_cut_at_changes(&shots(&talk.film));
}
