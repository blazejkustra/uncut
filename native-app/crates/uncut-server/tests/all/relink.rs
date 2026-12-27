//! Media whose files were moved find them again.

use std::fs;

use serde_json::{Value, json};

use crate::support::Server;
use crate::support::projects::{clip, media_of, project, video};

fn names(list: &Value, field: &str) -> Vec<String> {
    let list = list.as_array().unwrap().iter();
    list.map(|it| it[field].as_str().unwrap().to_string())
        .collect()
}

#[test]
fn one_file_that_is_found_brings_those_that_moved_along() {
    let server = Server::start();
    let mut client = server.connect();
    let (old, new) = (server.work().join("old"), server.work().join("new"));
    for (file, colour) in [("a.mp4", "red"), ("day/b.mp4", "blue"), ("c.mp4", "green")] {
        clip(&old.join(file), colour);
    }
    let media = [("a", "a.mp4"), ("b", "day/b.mp4"), ("c", "c.mp4")];
    let media = media.map(|(id, file)| video(id, &old.join(file)));
    let film = project(&server, &mut client, "Film", &media);
    assert_eq!(client.ok("media.missing", json!({})), json!([]));

    fs::rename(&old, &new).unwrap();
    fs::remove_file(new.join("c.mp4")).unwrap();
    let missing = client.ok("media.missing", json!({}));
    assert_eq!(names(&missing, "id"), ["a", "b", "c"]);

    let asked = json!({ "mediaId": "a", "path": new.join("a.mp4") });
    let answer = client.ok("media.relink", asked);
    assert_eq!(answer["media"], json!(["a", "b"]));
    assert_eq!(names(&answer["missing"], "id"), ["c"]);
    let b = new.join("day/b.mp4").display().to_string();
    assert_eq!(media_of(&film)[1]["path"], json!(b));

    client.ok("project.undo", json!({}));
    let before = client.ok("media.missing", json!({}));
    assert_eq!(names(&before, "id"), ["a", "b", "c"]);
}

#[test]
fn a_folder_is_searched_for_all_and_the_wrong_kind_is_refused() {
    let server = Server::start();
    let mut client = server.connect();
    let work = server.work();
    let media = [
        video("a", &work.join("gone/day one/shot.mp4")),
        video("b", &work.join("gone/day two/shot.mp4")),
    ];
    let film = project(&server, &mut client, "Film", &media);
    clip(&work.join("disk/day one/shot.mp4"), "red");
    clip(&work.join("disk/day two/shot.mp4"), "blue");
    let picture = work.join("still.png");
    image::RgbaImage::new(8, 8).save(&picture).unwrap();

    let asked = json!({ "mediaId": "a", "path": picture });
    let answer = client.ok("media.relink", asked);
    assert_eq!(answer["media"], json!([]));
    let why = "still.png is a picture, and the project needs a video.";
    assert_eq!(answer["wrong"][0]["message"], json!(why));

    let answer = client.ok("media.relink", json!({ "path": work.join("disk") }));
    assert_eq!(answer["missing"], json!([]));
    let paths = names(&json!(media_of(&film)), "path");
    assert!(paths[0].ends_with("disk/day one/shot.mp4"), "{paths:?}");
    assert!(paths[1].ends_with("disk/day two/shot.mp4"), "{paths:?}");
}
