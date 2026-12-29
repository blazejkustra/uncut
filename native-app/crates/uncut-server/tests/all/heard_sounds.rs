//! Sounds of the library that are heard before they are used, as the window of this process asks
//! for them.

use std::fs;

use crate::support::sounds::{BOOM, Source, openverse, say, tone};
use crate::support::{Connection, Server};
use serde_json::json;
use tempfile::TempDir;

struct Bench {
    source: Source,
    server: Server,
    client: Connection,
    tone: Vec<u8>,
    made: TempDir,
}

impl Bench {
    fn new() -> Self {
        let made = tempfile::tempdir().unwrap();
        let tone = tone(made.path(), "tone.mp3");
        let source = Source::new(openverse(tone.clone()));
        let places = source.places();
        let server = Server::start_with(|_, mut options| {
            options.sound_places = places;
            options
        });
        let client = server.connect();
        Self {
            source,
            server,
            client,
            tone,
            made,
        }
    }
}

#[test]
fn a_sound_of_the_pack_is_a_file_with_sound() {
    let bench = Bench::new();
    let heard = bench.server.service.heard_sounds();
    let file = heard.file("sfx:impact-boom").unwrap();
    assert!(fs::metadata(&file).unwrap().len() > 1000);
    assert_eq!(heard.file("sfx:impact-boom").unwrap(), file, "it is kept");
    assert!(heard.file("sfx:no-such-sound").is_err());
    drop((heard, bench));
    assert!(!file.exists(), "nothing stays when the service ends");
}

#[test]
fn a_sound_from_the_internet_is_fetched_once() {
    let mut bench = Bench::new();
    let search = json!({ "query": "boom", "kind": "sfx" });
    bench.client.ok("library.search", search);
    let heard = bench.server.service.heard_sounds();
    bench.source.take_seen();
    let file = heard.file(BOOM).unwrap();
    assert_eq!(fs::read(&file).unwrap(), bench.tone);
    assert_eq!(heard.file(BOOM).unwrap(), file);
    let files = bench.source.take_seen();
    let files = files.iter().filter(|it| it.path().starts_with("/files/"));
    assert_eq!(files.count(), 1);
}

#[test]
fn a_sound_that_does_not_come_says_why() {
    let mut bench = Bench::new();
    let search = json!({ "query": "boom", "kind": "sfx" });
    bench.client.ok("library.search", search);
    bench
        .source
        .answer_with(|_, stream| say(stream, 503, &[], b"busy"));
    let heard = bench.server.service.heard_sounds();
    let why = heard.file(BOOM).unwrap_err();
    assert!(why.contains("has trouble of its own"), "{why}");
}

#[test]
fn a_sound_of_a_folder_is_its_own_file_and_nothing_beside_it() {
    let mut bench = Bench::new();
    let folder = bench.made.path().canonicalize().unwrap();
    fs::write(folder.join("private.txt"), "secret").unwrap();
    let folders = bench
        .client
        .ok("library.folderAdd", json!({ "path": folder }));
    let id = folders[0]["sounds"][0]["id"].as_str().unwrap().to_string();
    let heard = bench.server.service.heard_sounds();
    let file = heard.file(&format!("folder:{id}")).unwrap();
    assert_eq!(file, folder.join("tone.mp3"));
    assert!(heard.file("folder:../private.txt").is_err());
    assert!(heard.file("folder:nothing").is_err());
}
