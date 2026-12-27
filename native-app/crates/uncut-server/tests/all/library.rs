//! The sound library over the connection. Openverse and Freesound are a server on this computer,
//! which also answers as a hostile one would.

use std::fs;
use std::io::Write;
use std::net::TcpStream;
use std::os::unix::fs::symlink;
use std::path::PathBuf;
use std::thread::sleep;
use std::time::{Duration, Instant};

use crate::support::sounds::{
    BOOM, DEEP, Seen, Source, first_page, listed, openverse, say, say_json, say_tone, tone,
};
use crate::support::{Connection, Server, authorised, http};
use serde_json::{Value, json};
use tempfile::TempDir;
use uncut_server::SoundPlaces;

const KEY: &str = "fs-test-key-0123456789abcdef";

struct Bench {
    source: Source,
    server: Server,
    client: Connection,
    tone: Vec<u8>,
    _made: TempDir,
}

impl Bench {
    fn new() -> Self {
        Self::with(|places| places)
    }

    fn with(change: impl FnOnce(SoundPlaces) -> SoundPlaces) -> Self {
        let made = tempfile::tempdir().unwrap();
        let tone = tone(made.path(), "tone.mp3");
        let source = Source::new(openverse(tone.clone()));
        let places = change(source.places());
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
            _made: made,
        }
    }

    fn with_film() -> Self {
        let mut bench = Self::new();
        bench.server.film(&mut bench.client);
        bench
    }

    fn search(&mut self, query: &str) -> Value {
        let asked = json!({ "kind": "sfx", "query": query });
        self.client.ok("library.search", asked)
    }

    fn add(&mut self, id: &str) -> Value {
        self.client.ok("library.add", json!({ "id": id }))
    }

    fn refusal(&mut self, method: &str, payload: Value) -> String {
        let error = self.client.error(method, payload);
        assert_eq!(error["_tag"], "LibraryError", "{error}");
        let message = error["message"].as_str().unwrap();
        format!("{}: {message}", error["reason"].as_str().unwrap())
    }

    fn media(&self) -> PathBuf {
        self.server.work().join("Film.uncut/media")
    }

    /// Everything in the project's media folder, hidden files too.
    fn files(&self) -> Vec<String> {
        let files = fs::read_dir(self.media()).into_iter().flatten().flatten();
        let names = files.map(|file| file.file_name().to_string_lossy().into_owned());
        let mut names: Vec<_> = names.collect();
        names.sort();
        names
    }

    fn preview(&self, id: &str, headers: &[(&str, &str)]) -> crate::support::Answer {
        let bearer = format!("Bearer {}", crate::support::TOKEN);
        let mut headers = headers.to_vec();
        headers.push(("Authorization", &bearer));
        let path = format!("/library/preview/{}", id.replace(':', "/"));
        http(self.server.listening.address(), &path, &headers)
    }
}

fn ids(result: &Value) -> Vec<&str> {
    let hits = result["hits"].as_array().unwrap().iter();
    hits.map(|hit| hit["id"].as_str().unwrap()).collect()
}

#[test]
fn a_search_offers_only_sounds_with_a_clear_free_licence_and_isnt_sent_twice() {
    let mut bench = Bench::new();
    assert!(
        bench.source.take_seen().is_empty(),
        "nothing goes out before a search"
    );
    let found = bench.search("whoosh");
    assert_eq!(
        ids(&found),
        [
            "eab8a6e2-0ac8-4615-9e0d-ebde30523783",
            "b0000000-0000-0000-0000-000000000001"
        ]
    );
    assert_eq!(
        (found["total"].as_f64(), found["pages"].as_f64()),
        (Some(240.0), Some(12.0))
    );
    let boom = &found["hits"][1];
    assert_eq!(boom["license"], "by");
    assert_eq!(
        boom["attribution"],
        "\"Boom\" by Kinoton is licensed under CC BY 4.0. To view the terms, visit \
         https://creativecommons.org/licenses/by/4.0/"
    );
    let seen = bench.source.take_seen();
    assert_eq!(seen.len(), 1);
    let sent = |name| seen[0].parameter(name).unwrap_or_default();
    assert_eq!(sent("license"), "cc0,by");
    assert_eq!(sent("license_type"), "commercial,modification");
    assert_eq!(sent("excluded_source"), "wikimedia_audio");

    let again = bench.search("  Whoosh ");
    assert_eq!(again["cached"], true);
    assert!(bench.source.take_seen().is_empty());
}

#[test]
fn a_search_of_nothing_or_of_too_much_is_refused() {
    let mut bench = Bench::new();
    let empty = json!({ "kind": "sfx", "query": "   " });
    let refusal = bench.refusal("library.search", empty);
    assert_eq!(refusal, "bad-request: Type what to search for.");
    let long = json!({ "kind": "sfx", "query": "x".repeat(201) });
    assert!(
        bench
            .refusal("library.search", long)
            .contains("at most 200")
    );
    assert!(bench.source.take_seen().is_empty());
}

#[test]
fn uncut_stops_before_the_source_has_to_refuse() {
    let mut bench = Bench::new();
    for number in 0..20 {
        assert_eq!(bench.search(&format!("q{number}"))["limit"], Value::Null);
    }
    let stopped = bench.search("one more");
    assert_eq!(stopped["limit"]["scope"], "minute");
    assert_eq!(
        bench.source.take_seen().len(),
        20,
        "the 21st never went out"
    );
    let state = bench.client.ok("library.state", json!({}));
    assert_eq!(state["limit"]["scope"], "minute");
    let known = bench.search("q3");
    assert_eq!(
        (known["cached"].as_bool(), ids(&known).len()),
        (Some(true), 2)
    );
}

#[test]
fn a_source_that_says_stop_isnt_asked_again() {
    let mut bench = Bench::new();
    bench.source.answer_with(|_, stream| {
        let headers = [("retry-after", "42"), ("content-type", "application/json")];
        say(stream, 429, &headers, b"{}");
    });
    assert_eq!(bench.search("lofi")["limit"]["scope"], "minute");
    assert_eq!(bench.search("ambient")["limit"]["scope"], "minute");
    assert_eq!(bench.source.take_seen().len(), 1);
}

#[test]
fn a_famous_name_searches_for_what_sounds_like_it_and_held_letters_are_tried_once_more() {
    let mut bench = Bench::new();
    bench.source.answer_with(|asked, stream| {
        let here = asked.url.origin().ascii_serialization();
        let sounds = match asked.parameter("q").as_deref() {
            Some("whoosh") => vec![listed(&here, json!({}))],
            _ => vec![],
        };
        say_json(stream, 200, &json!({ "results": sounds }));
    });
    let famous = bench.search("Faaahh");
    assert_eq!(famous["alias"], "Fahh");
    assert_eq!(famous["searched"], "frustrated yell");
    assert!(
        famous["note"]
            .as_str()
            .unwrap()
            .contains("isn't free to use")
    );
    assert_eq!(bench.source.take_seen().len(), 1);

    let held = bench.search("whoooooosh");
    let words: Vec<_> = bench
        .source
        .take_seen()
        .iter()
        .map(|it| it.parameter("q"))
        .collect();
    assert_eq!(words, [Some("whoooooosh".into()), Some("whoosh".into())]);
    assert_eq!(
        (held["searched"].as_str(), ids(&held).len()),
        (Some("whoosh"), 1)
    );
}

#[test]
fn a_source_that_hangs_gets_one_longer_try() {
    let mut bench = Bench::with(|places| SoundPlaces {
        answer_within: Duration::from_millis(150),
        ..places
    });
    bench
        .source
        .answer_with(|_, _| sleep(Duration::from_secs(5)));
    let refusal = bench.refusal("library.search", json!({ "kind": "sfx", "query": "x" }));
    assert!(
        refusal.starts_with("network: Couldn't reach Openverse"),
        "{refusal}"
    );
    assert_eq!(bench.source.take_seen().len(), 2);
}

#[test]
fn a_sound_is_added_with_its_credits_and_the_same_one_once() {
    let mut bench = Bench::with_film();
    bench.search("whoosh");
    let added = bench.add(BOOM);
    assert_eq!(added["path"], "media/boom-kinoton.mp3");
    let seconds = added["seconds"].as_f64().unwrap();
    assert!((1.4..1.7).contains(&seconds), "{seconds}");
    let mut source = added["source"].clone();
    let fields = source.as_object_mut().unwrap();
    let downloaded = fields.remove("downloaded").unwrap();
    assert!(downloaded.as_str().unwrap().ends_with('Z'));
    let hash = fields.remove("sha256").unwrap();
    assert_eq!(hash.as_str().unwrap().len(), 64);
    let file = format!("{}/files/whoosh.mp3", bench.source.address);
    assert_eq!(
        source,
        json!({
            "module": "library.openverse",
            "libraryId": BOOM,
            "title": "Boom",
            "creator": "Kinoton",
            "creatorUrl": "https://freesound.org/people/Kinoton",
            "landingUrl": "https://freesound.org/people/Kinoton/sounds/351256",
            "provider": "freesound",
            "fileUrl": file,
            "license": "by",
            "licenseVersion": "4.0",
            "licenseUrl": "https://creativecommons.org/licenses/by/4.0/",
            "attribution": "\"Boom\" by Kinoton is licensed under CC BY 4.0. To view the terms, \
                            visit https://creativecommons.org/licenses/by/4.0/",
        })
    );
    assert_eq!(
        fs::read(bench.media().join("boom-kinoton.mp3")).unwrap(),
        bench.tone
    );
    assert_eq!(bench.add(BOOM)["path"], "media/boom-kinoton.mp3");
    assert_eq!(bench.files(), ["boom-kinoton.mp3"]);

    bench.source.take_seen();
    let looked_up = bench.add("openverse:f0000000-0000-0000-0000-000000000005");
    assert_eq!(looked_up["path"], "media/deep-whoosh-1-kinoton.mp3");
    let seen = bench.source.take_seen();
    assert_eq!(
        seen[0].path(),
        "/v1/audio/f0000000-0000-0000-0000-000000000005/"
    );
    assert!(
        bench
            .refusal("library.add", json!({ "id": "nope:1" }))
            .contains("library id")
    );
}

#[test]
fn a_sound_that_comes_with_uncut_is_copied_with_its_credits() {
    let mut bench = Bench::with_film();
    let added = bench.add("sfx:impact-boom");
    assert_eq!(added["path"], "media/impact-boom.m4a");
    assert_eq!(added["source"]["module"], "library.bundled");
    assert_eq!(added["source"]["license"], "cc0");
    assert_eq!(
        added["source"]["landingUrl"],
        "https://freesound.org/people/XHALE303/sounds/535592/"
    );
    let ours = "../../../assets/sfx/impact-boom.m4a";
    let ours = fs::read(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(ours)).unwrap();
    assert_eq!(
        fs::read(bench.media().join("impact-boom.m4a")).unwrap(),
        ours
    );
    let played = authorised(
        bench.server.listening.address(),
        "/media/sfx/impact-boom.m4a",
    );
    assert_eq!((played.status, played.body), (200, ours));
    for id in ["sfx:nope", "sfx:../../Cargo.toml"] {
        assert!(
            bench
                .refusal("library.add", json!({ "id": id }))
                .contains("no bundled sound")
        );
    }
    assert!(bench.source.take_seen().is_empty());
}

#[test]
fn nothing_is_added_without_a_project() {
    let mut bench = Bench::new();
    let refusal = bench.refusal("library.add", json!({ "id": BOOM }));
    assert_eq!(refusal, "no-project: No project is open");
    assert!(bench.source.take_seen().is_empty());
}

#[test]
fn freesound_gets_the_key_in_its_header_and_nobody_else_does() {
    let mut bench = Bench::with_film();
    let bruh = json!({ "kind": "sfx", "query": "bruh", "source": "freesound" });
    let refusal = bench.refusal("library.search", bruh.clone());
    assert!(
        refusal.starts_with("no-key: Add your Freesound key"),
        "{refusal}"
    );
    assert!(bench.source.take_seen().is_empty());

    bench
        .client
        .ok("keys.set", json!({ "provider": "freesound", "key": KEY }));
    let tone = bench.tone.clone();
    bench.source.answer_with(move |asked, stream| {
        let here = asked.url.origin().ascii_serialization();
        if asked.path() != "/apiv2/search/text/" {
            return say_tone(asked, stream, &tone);
        }
        let sound = |id: u32, licence: &str| {
            json!({
                "id": id,
                "name": "Bruh Sound Effect #1",
                "username": "Autellaem",
                "license": licence,
                "duration": 0.72,
                "previews": { "preview-hq-mp3": format!("{here}/files/bruh.mp3") },
                "tags": ["bruh"],
                "url": "https://freesound.org/people/Autellaem/sounds/534387/",
            })
        };
        let sounds = [
            sound(534_387, "http://creativecommons.org/publicdomain/zero/1.0/"),
            sound(2, "https://creativecommons.org/licenses/by-nc/4.0/"),
            sound(3, "All rights reserved"),
        ];
        say_json(stream, 200, &json!({ "count": 3, "results": sounds }));
    });
    let state = bench.client.ok("library.state", json!({}));
    assert_eq!(state["sources"], json!(["openverse", "freesound"]));
    let found = bench.client.ok("library.search", bruh);
    assert_eq!(ids(&found), ["534387"]);
    let seen = bench.source.take_seen();
    assert_eq!(seen[0].headers["authorization"], format!("Token {KEY}"));
    assert!(!seen[0].url.as_str().contains(KEY));

    let added = bench.add("freesound:534387");
    assert_eq!(added["source"]["module"], "library.freesound");
    let file = &bench.source.take_seen()[0];
    assert_eq!(
        file.headers.get("authorization"),
        None,
        "the file needs no key"
    );

    bench.source.answer_with(|_, stream| {
        let body = json!({ "detail": format!("Invalid token {KEY}") });
        say_json(stream, 401, &body);
    });
    let boom = json!({ "kind": "sfx", "query": "boom", "source": "freesound" });
    let refusal = bench.refusal("library.search", boom);
    assert!(refusal.contains("didn't accept your key"), "{refusal}");
    assert!(!refusal.contains(KEY));

    bench.source.answer_with(openverse(bench.tone.clone()));
    bench.source.take_seen();
    let whoosh = json!({ "kind": "sfx", "query": "whoosh" });
    bench.client.ok("library.search", whoosh);
    let seen = bench.source.take_seen();
    assert_eq!(seen.len(), 1);
    assert_eq!(seen[0].headers.get("authorization"), None);
    assert!(!seen[0].url.as_str().contains(KEY));
}

#[test]
fn a_preview_is_passed_on_with_its_range_and_only_for_sounds_that_were_found() {
    let mut bench = Bench::new();
    let unknown = bench.preview(DEEP, &[]);
    assert_eq!(unknown.status, 404, "no search found it");
    bench.search("whoosh");
    bench.source.take_seen();
    let whole = bench.preview(DEEP, &[]);
    assert_eq!((whole.status, &whole.body), (200, &bench.tone));
    assert!(
        whole.headers.contains("content-type: audio/mpeg"),
        "{}",
        whole.headers
    );
    let part = bench.preview(DEEP, &[("Range", "bytes=10-19")]);
    assert_eq!(
        (part.status, part.body.as_slice()),
        (206, &bench.tone[10..20])
    );
    assert!(part.headers.contains("content-range: bytes 10-19/"));
    let seen = bench.source.take_seen();
    assert_eq!(seen[1].headers["range"], "bytes=10-19");

    let address = bench.server.listening.address();
    for path in [
        "/library/preview/openverse/..%2f..%2fx",
        "/library/preview/openverse/00000000-0000-0000-0000-000000000000",
        "/library/preview/https:%2f%2fexample.com",
        "/library/preview/folder/a",
    ] {
        assert_eq!(authorised(address, path).status, 404, "{path}");
    }
    assert_eq!(
        http(address, "/library/preview/openverse/x", &[]).status,
        401
    );
    assert!(bench.source.take_seen().is_empty());

    bench
        .source
        .answer_with(|_, stream| say(stream, 200, &[("content-type", "text/html")], b"<html>"));
    let page = bench.preview(DEEP, &[]);
    assert_eq!(page.status, 502);
    assert!(!String::from_utf8_lossy(&page.body).contains("<html>"));
}

/// What the server answers for a file, and what Uncut says to it.
type Attack = (&'static str, fn(&Seen, &mut TcpStream), &'static str);

const MP3: (&str, &str) = ("content-type", "audio/mpeg");

const ATTACKS: [Attack; 9] = [
    (
        "a page",
        |_, stream| {
            say(
                stream,
                200,
                &[("content-type", "text/html")],
                b"<html>login",
            )
        },
        "not a sound",
    ),
    (
        "bytes that aren't a sound",
        |_, stream| {
            say(
                stream,
                200,
                &[MP3],
                b"this is not an mp3 at all, just bytes",
            )
        },
        "isn't a sound Uncut can read",
    ),
    (
        "nothing",
        |_, stream| say(stream, 200, &[MP3], b""),
        "refused",
    ),
    (
        "less than it said",
        |_, stream| say(stream, 200, &[MP3, ("content-length", "5000")], b"short"),
        "network",
    ),
    (
        "a length past what a sound may have",
        |_, stream| say(stream, 200, &[MP3, ("content-length", "99999999999")], b"x"),
        "refused",
    ),
    (
        "a way to a server of this network",
        |_, stream| {
            let to = [("location", "http://169.254.169.254/latest/meta-data")];
            say(stream, 302, &to, b"");
        },
        "network",
    ),
    (
        "a way to a file",
        |_, stream| say(stream, 302, &[("location", "file:///etc/passwd")], b""),
        "network",
    ),
    (
        "a way round in circles",
        |asked, stream| say(stream, 302, &[("location", asked.path())], b""),
        "too many redirects",
    ),
    (
        "that there is no such file",
        |_, stream| say(stream, 404, &[MP3], b"gone"),
        "doesn't have it any more",
    ),
];

#[test]
fn a_file_that_isnt_a_good_sound_leaves_nothing() {
    let mut bench = Bench::with_film();
    bench.search("whoosh");
    for (what, answer, problem) in ATTACKS {
        bench.source.answer_with(answer);
        let refusal = bench.refusal("library.add", json!({ "id": BOOM }));
        assert!(refusal.contains(problem), "{what}: {refusal}");
        assert_eq!(bench.files(), Vec::<String>::new(), "{what}");
    }
}

#[test]
fn a_file_that_trickles_is_given_up_and_the_next_one_comes_through() {
    let mut bench = Bench::with(|places| SoundPlaces {
        download_within: Duration::from_millis(600),
        ..places
    });
    bench.server.film(&mut bench.client);
    bench.search("whoosh");
    bench.source.answer_with(|_, stream| {
        let head = b"HTTP/1.1 200 -\r\ncontent-type: audio/mpeg\r\n\r\n";
        let mut is_open = stream.write_all(head).is_ok();
        while is_open {
            sleep(Duration::from_millis(50));
            is_open = stream.write_all(&[0]).is_ok();
        }
    });
    let start = Instant::now();
    let refusal = bench.refusal("library.add", json!({ "id": BOOM }));
    assert!(refusal.contains("took too long"), "{refusal}");
    assert!(start.elapsed() < Duration::from_secs(4));
    assert_eq!(bench.files(), Vec::<String>::new());
    bench.source.answer_with(openverse(bench.tone.clone()));
    assert_eq!(bench.add(BOOM)["path"], "media/boom-kinoton.mp3");
}

#[test]
fn a_file_without_an_end_is_cut_off() {
    let mut bench = Bench::with(|places| SoundPlaces {
        download_within: Duration::from_secs(60),
        ..places
    });
    bench.server.film(&mut bench.client);
    bench.search("whoosh");
    bench.source.answer_with(|_, stream| {
        let head = b"HTTP/1.1 200 -\r\ncontent-type: audio/mpeg\r\n\r\n";
        let piece = vec![0; 1 << 20];
        let mut is_open = stream.write_all(head).is_ok();
        while is_open {
            is_open = stream.write_all(&piece).is_ok();
        }
    });
    let refusal = bench.refusal("library.add", json!({ "id": BOOM }));
    assert!(refusal.contains("over 200 MB"), "{refusal}");
    assert_eq!(bench.files(), Vec::<String>::new());
    let preview = bench.preview(DEEP, &[]);
    let megabytes = preview.body.len() >> 20;
    assert!(
        (49..=50).contains(&megabytes),
        "{megabytes} MB with the sizes of its pieces"
    );
}

type Says = fn(&Seen, &mut TcpStream);

#[test]
fn an_answer_that_isnt_a_page_of_sounds_is_refused() {
    let mut bench = Bench::new();
    let answers: [(Says, &str); 5] = [
        (|_, stream| say(stream, 200, &[], b"<html>"), "isn't JSON"),
        (
            |_, stream| say(stream, 500, &[], b"{}"),
            "has trouble of its own",
        ),
        (
            |_, stream| say(stream, 403, &[], b"{}"),
            "refused the search",
        ),
        (
            |_, stream| say(stream, 200, &[], &vec![b' '; 5 << 20]),
            "too large",
        ),
        (
            |_, stream| say(stream, 302, &[("location", "https://example.com/")], b""),
            "redirected",
        ),
    ];
    for (number, (answer, problem)) in answers.into_iter().enumerate() {
        bench.source.answer_with(answer);
        let asked = json!({ "kind": "sfx", "query": format!("a{number}") });
        let refusal = bench.refusal("library.search", asked);
        assert!(refusal.contains(problem), "{problem}: {refusal}");
    }
    for (number, odd) in [json!([]), json!({}), json!({ "results": 7 }), json!(null)]
        .into_iter()
        .enumerate()
    {
        bench
            .source
            .answer_with(move |_, stream| say_json(stream, 200, &odd));
        let found = bench.search(&format!("odd {number}"));
        assert_eq!(found["hits"], json!([]));
    }
}

#[test]
fn names_from_outside_never_leave_the_media_folder() {
    let mut bench = Bench::with_film();
    let tone = bench.tone.clone();
    bench.source.answer_with(move |asked, stream| {
        let here = asked.url.origin().ascii_serialization();
        if asked.path() != "/v1/audio/" {
            return say_tone(asked, stream, &tone);
        }
        let mut page = first_page(&here);
        page["results"][0]["title"] = "../../../../tmp/evil\0.sh".into();
        page["results"][0]["creator"] = "/etc/passwd".into();
        page["results"][0]["filetype"] = "../sh".into();
        page["results"][1]["title"] = "x".repeat(100_000).into();
        say_json(stream, 200, &page);
    });
    bench.search("whoosh");
    let evil = bench.add(DEEP)["path"].as_str().unwrap().to_owned();
    assert_eq!(evil, "media/tmp-evil-sh-etc-passwd.mp3");
    let long = bench.add(BOOM)["path"].as_str().unwrap().to_owned();
    assert!(long.len() < 100, "{long}");
    assert_eq!(bench.files().len(), 2);
    assert_eq!(
        fs::read_dir(bench.server.work().join("Film.uncut"))
            .unwrap()
            .flatten()
            .filter(|file| file.file_name().to_string_lossy().contains("evil"))
            .count(),
        0
    );
}

#[test]
fn a_media_folder_that_leads_out_of_the_project_gets_nothing() {
    let mut bench = Bench::with_film();
    let away = tempfile::tempdir().unwrap();
    let _ = fs::remove_dir_all(bench.media());
    symlink(away.path(), bench.media()).unwrap();
    bench.search("whoosh");
    for id in [BOOM, "sfx:impact-boom"] {
        let refusal = bench.refusal("library.add", json!({ "id": id }));
        assert!(refusal.contains("points outside the project"), "{refusal}");
    }
    assert_eq!(fs::read_dir(away.path()).unwrap().count(), 0);
}

#[test]
fn a_folder_of_the_user_is_listed_and_its_sounds_are_copied_and_played() {
    let mut bench = Bench::with_film();
    let made = tempfile::tempdir().unwrap();
    let sounds = made.path().canonicalize().unwrap().join("My Sounds");
    fs::create_dir_all(sounds.join("memes")).unwrap();
    let wave = crate::support::sounds::tone(&sounds, "memes/FAHHH meme.wav");
    fs::write(sounds.join("notes.txt"), "text").unwrap();
    fs::write(sounds.join("broken_sound.mp3"), "no sound").unwrap();
    let folders = bench
        .client
        .ok("library.folderAdd", json!({ "path": sounds }));
    let folder = &folders[0];
    assert_eq!(folder["name"], "My Sounds");
    let listed = folder["sounds"].as_array().unwrap();
    assert_eq!(listed.len(), 2);
    let id_of = |ending: &str| {
        let sound = listed.iter().find(|sound| sound["ext"] == ending).unwrap();
        sound["id"].as_str().unwrap().to_owned()
    };
    let (good, broken) = (id_of("wav"), id_of("mp3"));
    let added = bench.add(&format!("folder:{good}"));
    assert_eq!(added["path"], "media/fahhh-meme.wav");
    assert_eq!(added["source"]["module"], "library.folder");
    assert_eq!(added["source"].get("license"), None);
    let refusal = bench.refusal("library.add", json!({ "id": format!("folder:{broken}") }));
    assert!(refusal.contains("isn't a sound"), "{refusal}");
    assert_eq!(bench.files(), ["fahhh-meme.wav"]);

    let address = bench.server.listening.address();
    let played = authorised(address, &format!("/library/folder/{good}"));
    assert_eq!((played.status, played.body), (200, wave));
    for id in ["ffffffffffffffff", "..%2f..%2fetc%2fpasswd"] {
        assert_eq!(
            authorised(address, &format!("/library/folder/{id}")).status,
            404
        );
    }
    let relative = bench.refusal("library.folderAdd", json!({ "path": "relative" }));
    assert!(relative.contains("full path"), "{relative}");
    let folder = json!({ "id": folder["id"] });
    assert_eq!(bench.client.ok("library.folderRemove", folder), json!([]));
    assert!(sounds.join("memes/FAHHH meme.wav").exists());
    assert_eq!(
        authorised(address, &format!("/library/folder/{good}")).status,
        404
    );
}
